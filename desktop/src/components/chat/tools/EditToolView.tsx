// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useMemo, useState, type ReactNode } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { DiffViewer, type DiffStatus } from '../DiffViewer'
import { CodeViewer } from '../CodeViewer'
import { useTranslation } from '../../../i18n'
import {
  extractPath,
  extractTextContent,
  inputArray,
  inputBool,
  inputNumber,
  inputRawString,
  inputString,
  isWorkspaceRootPath,
  uniquePaths,
} from '../../../utils/toolFormatters'
import {
  computeHunks,
  countTextLines,
  diffFilesStats,
  hunkStats,
  insertionHunk,
  normalizePathKey,
  parseEditReport,
  parsePatchText,
  parseUnifiedDiff,
  patchTextFromInput,
  pathsMatch,
  type DiffFile,
  type DiffHunk,
  type EditPreviewKind,
  type EditReport,
  type EditReportFile,
} from '../../../lib/diffParse'
import { inferLanguageFromPath } from '../../../lib/extLanguage'
import {
  CappedText,
  DiffCountChips,
  ErrorBanner,
  FilePathLink,
  IconCopyButton,
  MetaRows,
  NoteList,
  PathText,
  RunningLine,
  SectionLabel,
  ToolChip,
  type MetaRow,
} from './ToolPrimitives'
import { DiagnosticRows } from './DiagnosticsToolView'
import { parseDiagnosticsText } from './diagnosticsParse'
import { prismLanguageForPath, tokenizeLines, tokenStyle } from './syntaxTokens'
import { withToolLinkScope } from './ToolLinkScope'

type EditMode = 'replace' | 'append' | 'insert_after' | 'insert_before'

type EditEntry = {
  path: string
  oldString: string
  newString: string
  replaceAll: boolean
  mode: EditMode
  nearLine?: number
}

type FsOp = 'copy' | 'move' | 'delete' | 'mkdir'

type EditModel =
  | { kind: 'edits'; entries: EditEntry[]; paths: string[] }
  | { kind: 'write'; path: string; content: string }
  | { kind: 'patch'; files: DiffFile[]; raw: string; dryRun: boolean; action: string; paths: string[] }
  | { kind: 'diffApply'; files: DiffFile[]; raw: Array<{ path: string; diff: string }>; paths: string[] }
  | { kind: 'applyEdit'; path: string; instructions: string; codeEdit: string }
  | {
      kind: 'glob'
      pattern: string
      oldString: string
      newString: string
      regex: boolean
      wordBoundary: boolean
      maxFiles?: number
      confirmToken: string
    }
  | { kind: 'notebook'; path: string; cell: string; editMode: string; cellType: string; newSource: string }
  | { kind: 'fs'; op: FsOp; source: string; destination: string; recursive: boolean; overwrite: boolean }
  | { kind: 'refactor'; path: string; pattern: string; summary: string; preview?: EditPreviewKind }
  | { kind: 'generic'; path: string }

const EDIT_TOOLS = new Set(['file_edit', 'Edit', 'multi_edit', 'MultiEdit'])
const WRITE_TOOLS = new Set(['file_write', 'Write', 'file_create'])
const NOTEBOOK_TOOLS = new Set(['notebook_edit', 'NotebookEdit'])
const HEADER_DIFF_MAX_CHARS = 32_768
const FILE_PATH_KEYS = ['path', 'file_path'] as const
const NOTEBOOK_PATH_KEYS = ['path', 'notebook_path', 'target_notebook', 'file_path'] as const
const DRY_RUN_HEAD_RE = /^\s*Preview \(dry run; no files were written\)/i
const DRY_RUN_NOTE_RE = /^Note: dry run; no files were written/im
const PREVIEW_HEAD_RE = /^\s*Preview:/i

function toMode(raw: unknown): EditMode {
  return raw === 'append' || raw === 'insert_after' || raw === 'insert_before' ? raw : 'replace'
}

function readEntry(raw: unknown, fallbackPath: string): EditEntry | null {
  if (!raw || typeof raw !== 'object') return null
  const obj = raw as Record<string, unknown>
  const oldString = typeof obj.old_string === 'string' ? obj.old_string : typeof obj.oldText === 'string' ? obj.oldText : ''
  const newString = typeof obj.new_string === 'string' ? obj.new_string : typeof obj.newText === 'string' ? obj.newText : ''
  const pathRaw = obj.path ?? obj.file_path
  const near = typeof obj.near_line === 'number' ? obj.near_line : typeof obj.near_line === 'string' ? Number(obj.near_line) : NaN
  return {
    path: typeof pathRaw === 'string' && pathRaw.trim() ? pathRaw : fallbackPath,
    oldString,
    newString,
    replaceAll: obj.replace_all === true,
    mode: toMode(obj.mode),
    nearLine: Number.isFinite(near) && near > 0 ? near : undefined,
  }
}

function buildModel(toolName: string, input: unknown): EditModel {
  const path = extractPath(input)
  if (EDIT_TOOLS.has(toolName)) {
    const edits = inputArray(input, 'edits')
    const entries: EditEntry[] = []
    if (edits.length > 0) {
      for (const raw of edits) {
        const entry = readEntry(raw, path)
        if (entry) entries.push(entry)
      }
    } else {
      const single = readEntry(input, path)
      if (single) entries.push(single)
    }
    return { kind: 'edits', entries, paths: uniquePaths(entries.map((e) => e.path)) }
  }
  if (WRITE_TOOLS.has(toolName)) {
    return {
      kind: 'write',
      path,
      content: inputRawString(input, 'content') || inputRawString(input, 'contents') || inputRawString(input, 'text'),
    }
  }
  if (toolName === 'patch_apply') {
    const raw = patchTextFromInput(input)
    const files = parsePatchText(raw)
    return {
      kind: 'patch',
      files,
      raw,
      dryRun: inputBool(input, 'dry_run') === true,
      action: inputString(input, ['action']),
      paths: uniquePaths(files.map((f) => f.path)),
    }
  }
  if (toolName === 'diff_apply') {
    const list = inputArray(input, 'files')
    const raw: Array<{ path: string; diff: string }> = []
    if (list.length === 0 && path) raw.push({ path, diff: inputRawString(input, 'diff') })
    for (const item of list) {
      if (!item || typeof item !== 'object') continue
      const obj = item as Record<string, unknown>
      const p = typeof obj.path === 'string' ? obj.path : typeof obj.file_path === 'string' ? obj.file_path : ''
      const d = typeof obj.diff === 'string' ? obj.diff : typeof obj.patch === 'string' ? obj.patch : ''
      raw.push({ path: p, diff: d })
    }
    const files: DiffFile[] = []
    for (const entry of raw) {
      const parsed = parseUnifiedDiff(entry.diff)
      for (const f of parsed) {
        if (!f.path) {
          f.path = entry.path
          f.newPath = entry.path
          f.oldPath = f.oldPath || entry.path
        }
        files.push(f)
      }
    }
    return { kind: 'diffApply', files, raw, paths: uniquePaths(raw.map((r) => r.path).concat(files.map((f) => f.path))) }
  }
  if (toolName === 'apply_edit') {
    return {
      kind: 'applyEdit',
      path: inputString(input, ['path', 'file_path', 'target_file']),
      instructions: inputString(input, ['instructions', 'instruction', 'description']),
      codeEdit: inputRawString(input, 'code_edit') || inputRawString(input, 'code'),
    }
  }
  if (toolName === 'glob_edit') {
    return {
      kind: 'glob',
      pattern: inputString(input, ['pattern', 'glob', 'glob_pattern', 'path']),
      oldString: inputRawString(input, 'old_string'),
      newString: inputRawString(input, 'new_string'),
      regex: inputBool(input, 'regex') === true,
      wordBoundary: inputBool(input, 'word_boundary') === true,
      maxFiles: inputNumber(input, ['max_files']),
      confirmToken: inputString(input, ['confirm_token']),
    }
  }
  if (NOTEBOOK_TOOLS.has(toolName)) {
    const cellId = inputString(input, ['cell_id'])
    const cellIndex = inputNumber(input, ['cell_index', 'cell_number'])
    return {
      kind: 'notebook',
      path: inputString(input, NOTEBOOK_PATH_KEYS),
      cell: cellId ? `#${cellId}` : cellIndex !== undefined ? `[${cellIndex}]` : '',
      editMode: inputString(input, ['edit_mode', 'mode']) || 'replace',
      cellType: inputString(input, ['cell_type']),
      newSource: inputRawString(input, 'new_source') || inputRawString(input, 'source'),
    }
  }
  if (toolName === 'copy_path' || toolName === 'move_path') {
    return {
      kind: 'fs',
      op: toolName === 'copy_path' ? 'copy' : 'move',
      source: inputString(input, ['source', 'src', 'from', 'source_path', 'path']),
      destination: inputString(input, ['destination', 'dest', 'to', 'target', 'destination_path']),
      recursive: inputBool(input, 'recursive') === true,
      overwrite: inputBool(input, 'overwrite') === true,
    }
  }
  if (toolName === 'delete_path' || toolName === 'create_directory') {
    return {
      kind: 'fs',
      op: toolName === 'delete_path' ? 'delete' : 'mkdir',
      source: path,
      destination: '',
      recursive: inputBool(input, 'recursive') === true,
      overwrite: false,
    }
  }
  if (toolName === 'lsp_rename') {
    const from = inputString(input, ['symbol_name', 'symbol', 'old_name', 'name'])
    const to = inputString(input, ['new_name', 'newName', 'to'])
    const line = inputNumber(input, ['line'])
    const column = inputNumber(input, ['column', 'character'])
    const pos = line !== undefined ? `:${line}${column !== undefined ? `:${column}` : ''}` : ''
    return {
      kind: 'refactor',
      path: inputString(input, FILE_PATH_KEYS),
      pattern: inputString(input, ['glob_pattern']),
      summary: [from, to ? `→ ${to}` : '', pos].filter(Boolean).join(' '),
      preview: inputBool(input, 'dry_run') === true ? 'dryRun' : undefined,
    }
  }
  if (toolName === 'code_xfile_refactor') {
    const mode = inputString(input, ['mode']).toLowerCase()
    const from = inputString(input, ['symbol', 'symbol_name', 'old_name', 'from', 'name'])
    const to = inputString(input, ['new_name', 'to', 'target'])
    return {
      kind: 'refactor',
      path: inputString(input, ['workspace']),
      pattern: '',
      summary: [from, to ? `→ ${to}` : ''].filter(Boolean).join(' '),
      preview: mode === 'apply' ? undefined : 'preview',
    }
  }
  if (toolName === 'lsp_format' || toolName === 'restore_file') {
    return {
      kind: 'refactor',
      path: inputString(input, FILE_PATH_KEYS),
      pattern: '',
      summary: inputString(input, ['revision', 'snapshot', 'range', 'version']),
    }
  }
  return { kind: 'generic', path }
}

function useEditModel(toolName: string, input: unknown): EditModel {
  return useMemo(() => buildModel(toolName, input), [toolName, input])
}

function useResultText(result: ToolViewProps['result']): string {
  return useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
}

function useReport(result: ToolViewProps['result'], text: string): EditReport | null {
  return useMemo(() => (result && !result.isError && text ? parseEditReport(text) : null), [result, text])
}

function modelPaths(model: EditModel): string[] {
  switch (model.kind) {
    case 'edits':
    case 'patch':
    case 'diffApply':
      return model.paths
    case 'write':
    case 'applyEdit':
    case 'notebook':
    case 'refactor':
    case 'generic':
      return model.path ? [model.path] : []
    case 'fs':
      return [model.source, model.destination].filter(Boolean)
    case 'glob':
      return []
  }
}

function resultPreviewKind(text: string): EditPreviewKind | null {
  if (!text) return null
  if (DRY_RUN_HEAD_RE.test(text) || DRY_RUN_NOTE_RE.test(text)) return 'dryRun'
  if (PREVIEW_HEAD_RE.test(text)) return 'preview'
  return null
}

function inputPreviewKind(model: EditModel, hasResult: boolean): EditPreviewKind | null {
  switch (model.kind) {
    case 'patch':
      if (model.dryRun) return 'dryRun'
      return model.action === 'preview' || model.action === 'stats' ? 'preview' : null
    case 'refactor':
      return model.preview ?? null
    case 'glob':
      return !hasResult && !model.confirmToken ? 'preview' : null
    default:
      return null
  }
}

function previewKindOf(model: EditModel, report: EditReport | null, hasResult: boolean): EditPreviewKind | null {
  if (report?.preview) return report.preview
  if (report?.glob?.kind === 'preview') return 'preview'
  if (report?.glob?.kind === 'applied') return null
  return inputPreviewKind(model, hasResult)
}

function previewLabel(kind: EditPreviewKind, t: Translator): string {
  return kind === 'dryRun' ? t('tool.status.dryRun') : t('tool.status.preview')
}

function entryTexts(entry: EditEntry): { oldText: string; newText: string } {
  switch (entry.mode) {
    case 'insert_after':
      return { oldText: entry.oldString, newText: entry.oldString + entry.newString }
    case 'insert_before':
      return { oldText: entry.oldString, newText: entry.newString + entry.oldString }
    case 'append':
      return { oldText: '', newText: entry.newString }
    default:
      return { oldText: entry.oldString, newText: entry.newString }
  }
}

function quickCounts(oldText: string, newText: string): { additions: number; deletions: number } {
  if (oldText.length + newText.length > HEADER_DIFF_MAX_CHARS) {
    return { additions: countTextLines(newText), deletions: countTextLines(oldText) }
  }
  const hunks = computeHunks(oldText, newText, { context: 0, timeoutMs: 40 })
  if (!hunks) return { additions: countTextLines(newText), deletions: countTextLines(oldText) }
  return hunkStats(hunks)
}

function reportCounts(report: EditReport | null): { additions: number; deletions: number } | null {
  if (!report || report.files.length === 0) return null
  let additions = 0
  let deletions = 0
  let any = false
  for (const f of report.files) {
    if (f.additions !== undefined) {
      additions += f.additions
      any = true
    } else if (f.lineCount !== undefined && f.status === 'added') {
      additions += f.lineCount
      any = true
    }
    if (f.deletions !== undefined) {
      deletions += f.deletions
      any = true
    }
  }
  return any ? { additions, deletions } : null
}

function inputCounts(model: EditModel): { additions: number; deletions: number } | null {
  switch (model.kind) {
    case 'edits': {
      if (model.entries.length === 0) return null
      let additions = 0
      let deletions = 0
      for (const entry of model.entries) {
        const { oldText, newText } = entryTexts(entry)
        const c = quickCounts(oldText, newText)
        additions += c.additions
        deletions += c.deletions
      }
      return { additions, deletions }
    }
    case 'write':
      return model.content ? { additions: countTextLines(model.content), deletions: 0 } : null
    case 'patch':
    case 'diffApply':
      return model.files.length > 0 ? diffFilesStats(model.files) : null
    default:
      return null
  }
}

function inputRenderable(model: EditModel): boolean {
  switch (model.kind) {
    case 'edits':
      return model.entries.some((e) => e.oldString || e.newString)
    case 'write':
      return model.content.length > 0
    case 'patch':
    case 'diffApply':
      return model.files.length > 0
    default:
      return false
  }
}

function reportUnchanged(report: EditReport | null): boolean {
  return !!report && report.files.length > 0 && report.files.every((f) => f.unchanged === true)
}

function firstLineOf(text: string): string {
  const idx = text.indexOf('\n')
  return (idx < 0 ? text : text.slice(0, idx)).trim()
}

function usePostEditSummary(report: EditReport | null) {
  return useMemo(
    () => (report && report.diagnostics.length > 0 ? parseDiagnosticsText(report.diagnostics.join('\n')) : null),
    [report],
  )
}

export function getEditVerb({ toolName, input, result }: ToolViewProps, t: Translator): string | null {
  const text = result && !result.isError ? extractTextContent(result.content) : ''
  switch (toolName) {
    case 'copy_path':
      return t('tool.verb.copied')
    case 'move_path':
      return t('tool.verb.moved')
    case 'delete_path':
      return t('tool.verb.deleted')
    case 'create_directory':
      return t('tool.verb.created')
    case 'lsp_rename':
      return inputBool(input, 'dry_run') === true || resultPreviewKind(text) !== null
        ? t('tool.verb.previewed')
        : t('tool.verb.renamed')
    case 'lsp_format':
      return t('tool.verb.formatted')
    case 'restore_file':
      return t('tool.verb.restored')
    case 'code_xfile_refactor': {
      const mode = inputString(input, ['mode']).toLowerCase()
      const previewed = text ? resultPreviewKind(text) !== null : mode !== 'apply'
      return previewed ? t('tool.verb.previewed') : t('tool.verb.refactored')
    }
    case 'patch_apply': {
      const action = inputString(input, ['action'])
      return inputBool(input, 'dry_run') === true ||
        action === 'preview' ||
        action === 'stats' ||
        resultPreviewKind(text) === 'dryRun'
        ? t('tool.verb.previewed')
        : t('tool.verb.patched')
    }
    case 'glob_edit': {
      const previewed = text ? PREVIEW_HEAD_RE.test(text) : !inputString(input, ['confirm_token'])
      return previewed ? t('tool.verb.previewed') : t('tool.verb.replaced')
    }
    default:
      break
  }
  if (WRITE_TOOLS.has(toolName)) {
    return /^Created\b/.test(firstLineOf(text)) ? t('tool.verb.created') : t('tool.verb.wrote')
  }
  return null
}

function HeaderTarget({ model, toolName }: { model: EditModel; toolName: string }) {
  const t = useTranslation()
  switch (model.kind) {
    case 'glob':
      return (
        <span className="min-w-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={model.pattern}>
          {model.pattern || toolName}
        </span>
      )
    case 'refactor':
      if (!model.path && model.pattern) {
        return (
          <span className="min-w-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={model.pattern}>
            {model.pattern}
          </span>
        )
      }
      break
    case 'fs':
      if (model.op === 'copy' || model.op === 'move') {
        return (
          <span className="flex min-w-0 items-center gap-1.5 text-[12px]" title={`${model.source} → ${model.destination}`}>
            <PathText path={model.source || '?'} className="min-w-0 max-w-[48%]" />
            <span className="shrink-0 text-[var(--color-text-tertiary)]">→</span>
            <PathText path={model.destination || '?'} className="min-w-0 max-w-[48%]" />
          </span>
        )
      }
      break
    default:
      break
  }
  const paths = modelPaths(model)
  const first = paths[0] ?? ''
  if (!first) {
    return <span className="min-w-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-tertiary)]">{toolName}</span>
  }
  if (isWorkspaceRootPath(first)) {
    return (
      <span className="min-w-0 truncate font-[var(--font-mono)] text-[12px] italic text-[var(--color-text-tertiary)]">
        {t('tool.list.workspaceRoot')}
      </span>
    )
  }
  return <PathText path={first} className="text-[12px]" />
}

export function EditHeader({ toolName, input, result, isStreaming }: ToolViewProps) {
  const t = useTranslation()
  const model = useEditModel(toolName, input)
  const text = useResultText(result)
  const report = useReport(result, text)
  const postEdit = usePostEditSummary(report)
  const failed = result?.isError === true
  const unchanged = reportUnchanged(report)
  const counts = useMemo(() => {
    if (failed || unchanged) return null
    return reportCounts(report) ?? inputCounts(model)
  }, [failed, unchanged, report, model])
  const paths = modelPaths(model)
  const fileCount = report?.glob
    ? 0
    : model.kind === 'edits' || model.kind === 'patch' || model.kind === 'diffApply'
      ? paths.length
      : report && report.files.length > 1
        ? uniquePaths(report.files.map((f) => f.path)).length
        : 0
  const preview = previewKindOf(model, report, !!result)
  const newErrors = postEdit ? postEdit.postEdit?.newErrors ?? postEdit.errors : 0
  const showCounts = !!counts && !(isStreaming && counts.additions === 0 && counts.deletions === 0)

  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      <span className="flex min-w-0 flex-1 items-center gap-1.5">
        <HeaderTarget model={model} toolName={toolName} />
        {model.kind === 'notebook' && model.cell && <ToolChip tone="outline">{t('tool.edit.cell', { cell: model.cell })}</ToolChip>}
        {model.kind === 'refactor' && model.summary && (
          <span className="min-w-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={model.summary}>
            {model.summary}
          </span>
        )}
      </span>
      {fileCount > 1 && (
        <ToolChip tone="outline" title={paths.join('\n')}>
          {t('tool.edit.multiFiles', { count: fileCount })}
        </ToolChip>
      )}
      {preview && (
        <ToolChip tone="info" title={t('tool.edit.previewHint')}>
          {previewLabel(preview, t)}
        </ToolChip>
      )}
      {unchanged && (
        <ToolChip tone="outline" title={t('tool.edit.unchangedHint')} mono={false}>
          {t('tool.edit.unchanged')}
        </ToolChip>
      )}
      {newErrors > 0 && (
        <ToolChip tone="error" title={t('tool.edit.diagnostics')}>
          {newErrors === 1 ? t('tool.edit.newErrorOne') : t('tool.edit.newErrors', { count: newErrors })}
        </ToolChip>
      )}
      {failed ? (
        <ToolChip tone="error">{t('tool.status.failed')}</ToolChip>
      ) : report?.glob ? (
        <>
          <ToolChip tone="neutral">
            {report.glob.kind === 'preview'
              ? t('tool.edit.globMatches', { count: report.glob.total, files: report.glob.files })
              : t('tool.edit.globReplaced', { count: report.glob.total, files: report.glob.files })}
          </ToolChip>
          {report.glob.kind === 'applied' && counts && (
            <DiffCountChips additions={counts.additions} deletions={counts.deletions} />
          )}
        </>
      ) : showCounts && counts ? (
        <DiffCountChips additions={counts.additions} deletions={counts.deletions} />
      ) : null}
    </span>
  )
}

export function EditActions({ toolName, input }: ToolViewProps) {
  const t = useTranslation()
  const model = useEditModel(toolName, input)
  const paths =
    model.kind === 'glob'
      ? model.pattern
        ? [model.pattern]
        : []
      : model.kind === 'refactor' && !model.path && model.pattern
        ? [model.pattern]
        : modelPaths(model)
  if (paths.length === 0) return null
  return (
    <IconCopyButton
      text={paths.join('\n')}
      label={paths.length > 1 ? t('tool.edit.copyPaths') : t('diff.copyPath')}
    />
  )
}

function fileLabel(file: DiffFile | EditReportFile, t: Translator): string | undefined {
  const status = file.status
  if ('fragment' in file && file.fragment === 'cell') return t('tool.edit.cellSource')
  if ('binary' in file && file.binary) return t('tool.edit.binaryFile')
  if ('unchanged' in file && file.unchanged) return t('tool.edit.unchanged')
  if (status === 'added') return t('tool.edit.newFile')
  if (status === 'deleted') return t('tool.edit.deletedFile')
  if (status === 'renamed' && file.oldPath) return `${t('tool.edit.renamedFile')} ← ${file.oldPath}`
  return undefined
}

function verbLabel(verb: string, t: Translator): string {
  switch (verb.toLowerCase()) {
    case 'edited':
      return t('tool.verb.edited')
    case 'created':
      return t('tool.verb.created')
    case 'deleted':
      return t('tool.verb.deleted')
    case 'renamed':
      return t('tool.verb.renamed')
    case 'wrote':
    case 'overwrote':
      return t('tool.verb.wrote')
    case 'replaced':
      return t('tool.verb.replaced')
    case 'copied':
      return t('tool.verb.copied')
    case 'moved':
      return t('tool.verb.moved')
    case 'formatted':
      return t('tool.verb.formatted')
    case 'restored':
      return t('tool.verb.restored')
    case 'matched':
      return t('tool.edit.verbMatched')
    case 'appended':
      return t('tool.edit.verbAppended')
    case 'unchanged':
      return t('tool.edit.unchanged')
    default:
      return verb
  }
}

function ReportDiffs({ report, status }: { report: EditReport; status: DiffStatus }) {
  const t = useTranslation()
  return (
    <div className="space-y-2">
      {report.files.map((file, idx) => (
        <div key={`${file.path}-${idx}`} className="space-y-1.5">
          {file.diffs.length > 0 ? (
            file.diffs.map((diff, dIdx) => (
              <DiffViewer
                key={`${diff.path}-${dIdx}`}
                filePath={diff.path || file.path}
                hunks={diff.hunks}
                status={status}
                lineLinks={diff.fragment ? false : undefined}
                label={fileLabel(diff, t) ?? fileLabel(file, t)}
              />
            ))
          ) : (
            <FileSummaryRow file={file} />
          )}
          <NoteList notes={file.notes} />
        </div>
      ))}
    </div>
  )
}

function FileSummaryRow({ file }: { file: EditReportFile }) {
  const t = useTranslation()
  const label = fileLabel(file, t)
  return (
    <div className="flex min-w-0 items-center gap-2 rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-1.5 text-[11px]">
      <span className="shrink-0 rounded bg-[var(--color-surface-container-high)] px-1 font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]">
        {verbLabel(file.verb, t)}
      </span>
      <FilePathLink path={file.path} className="flex min-w-0 flex-1">
        <PathText path={file.path} className="text-[11px]" />
      </FilePathLink>
      {label && <ToolChip tone="outline">{label}</ToolChip>}
      {file.matches !== undefined && <ToolChip tone="neutral">{t('tool.edit.fileMatches', { count: file.matches })}</ToolChip>}
      {file.lineCount !== undefined && file.additions === undefined && (
        <ToolChip tone="neutral">{t('tool.read.totalLines', { count: file.lineCount })}</ToolChip>
      )}
      <DiffCountChips additions={file.additions ?? 0} deletions={file.deletions ?? 0} compact />
    </div>
  )
}

function groupEntries(entries: EditEntry[]): Array<{ path: string; entries: EditEntry[] }> {
  const groups: Array<{ path: string; entries: EditEntry[] }> = []
  const index = new Map<string, number>()
  for (const entry of entries) {
    const key = normalizePathKey(entry.path)
    const existing = index.get(key)
    if (existing !== undefined) {
      groups[existing]!.entries.push(entry)
    } else {
      index.set(key, groups.length)
      groups.push({ path: entry.path, entries: [entry] })
    }
  }
  return groups
}

function EntryDiff({ entry, status }: { entry: EditEntry; status: DiffStatus | undefined }) {
  const t = useTranslation()
  const { oldText, newText } = entryTexts(entry)
  const appendHunks = useMemo<DiffHunk[] | undefined>(
    () => (entry.mode === 'append' && newText ? [insertionHunk(newText)] : undefined),
    [entry.mode, newText],
  )
  const notes: string[] = []
  if (entry.mode === 'append') notes.push(t('tool.edit.appendHint'))
  if (entry.mode === 'insert_after') notes.push(t('tool.edit.insertAfterHint'))
  if (entry.mode === 'insert_before') notes.push(t('tool.edit.insertBeforeHint'))
  if (entry.nearLine) notes.push(t('tool.edit.nearLine', { line: entry.nearLine }))
  return (
    <DiffViewer
      filePath={entry.path}
      oldString={appendHunks ? undefined : oldText}
      newString={appendHunks ? undefined : newText}
      hunks={appendHunks}
      lineNumbers={false}
      lineLinks={false}
      status={status}
      label={entry.replaceAll ? t('tool.edit.replaceAll') : undefined}
      note={notes.length > 0 ? notes.join(' · ') : undefined}
    />
  )
}

function InputDiffs({
  model,
  status,
  writeIsNew,
}: {
  model: EditModel
  status: DiffStatus | undefined
  writeIsNew: boolean
}) {
  const t = useTranslation()
  switch (model.kind) {
    case 'edits': {
      const entries = model.entries.filter((e) => e.oldString || e.newString)
      if (entries.length === 0) return null
      const groups = groupEntries(entries)
      return (
        <div className="space-y-2">
          {groups.map((group, gIdx) => (
            <div key={`${group.path}-${gIdx}`} className="space-y-1.5">
              {groups.length > 1 && group.entries.length > 1 && (
                <SectionLabel>
                  <span className="normal-case tracking-normal">{group.path}</span>
                </SectionLabel>
              )}
              {group.entries.map((entry, eIdx) => (
                <EntryDiff key={`${gIdx}-${eIdx}`} entry={entry} status={status} />
              ))}
            </div>
          ))}
        </div>
      )
    }
    case 'write':
      if (!model.content) return null
      return (
        <DiffViewer
          filePath={model.path}
          oldString=""
          newString={model.content}
          status={status}
          lineLinks={status === 'applied'}
          label={writeIsNew ? t('tool.edit.newFile') : undefined}
        />
      )
    case 'patch':
    case 'diffApply': {
      if (model.files.length === 0) {
        const raw = model.kind === 'patch' ? model.raw : model.raw.map((r) => r.diff).join('\n')
        return raw ? <CodeViewer code={raw} language="diff" maxLines={30} /> : null
      }
      return (
        <div className="space-y-2">
          {model.files.map((file, idx) => (
            <DiffViewer
              key={`${file.path}-${idx}`}
              filePath={file.path}
              hunks={file.hunks}
              status={status}
              label={fileLabel(file, t)}
            />
          ))}
        </div>
      )
    }
    case 'notebook':
      if (model.editMode === 'delete') {
        return (
          <div className="rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-1.5 text-[11px] text-[var(--color-text-tertiary)]">
            {t('tool.edit.cellDeleted')}
          </div>
        )
      }
      if (!model.newSource) return null
      return (
        <div className="space-y-1">
          <SectionLabel>{t('tool.edit.newSource')}</SectionLabel>
          <CodeViewer
            code={model.newSource}
            language={model.cellType === 'markdown' ? 'markdown' : 'python'}
            maxLines={24}
          />
        </div>
      )
    default:
      return null
  }
}

const EXISTING_CODE_RE = /^\s*(?:\/\/|#|--|;|\/\*+|<!--|\*)?\s*\.{3}\s*existing code\s*\.{0,3}\s*(?:\*\/|-->)?\s*$/i

function CodeEditSketch({ path, code }: { path: string; code: string }) {
  const t = useTranslation()
  const [showAll, setShowAll] = useState(false)
  const language = useMemo(() => prismLanguageForPath(path), [path])
  const lines = useMemo(() => code.replace(/\r\n?/g, '\n').split('\n'), [code])
  const tokens = useMemo(() => tokenizeLines(lines.join('\n'), language), [lines, language])
  const limit = showAll ? lines.length : Math.min(lines.length, 120)
  return (
    <div className="overflow-hidden rounded-[var(--radius-lg)] border border-[var(--color-outline-variant)]/50">
      <div className="flex items-center justify-between gap-2 border-b border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container)] px-3 py-1 text-[10px] uppercase tracking-[0.14em] text-[var(--color-text-tertiary)]">
        <span>{t('tool.edit.codeEdit')}</span>
        <IconCopyButton text={code} label={t('common.copy')} />
      </div>
      <div className="max-h-[420px] overflow-auto bg-[var(--color-code-bg)] py-1 font-[var(--font-mono)] text-[12px] leading-[1.45]">
        <div className="w-max min-w-full">
          {lines.slice(0, limit).map((line, idx) => {
            const dim = EXISTING_CODE_RE.test(line)
            const lineTokens = tokens?.[idx]
            return (
              <div
                key={idx}
                className={`whitespace-pre px-3 ${dim ? 'italic text-[var(--color-text-tertiary)] opacity-60' : 'text-[var(--color-code-fg)]'}`}
              >
                {line.length === 0
                  ? '\u00a0'
                  : dim || !lineTokens
                    ? line
                    : lineTokens.map((tk, tIdx) => (
                        <span key={tIdx} style={tokenStyle(tk.types)}>
                          {tk.content}
                        </span>
                      ))}
              </div>
            )
          })}
        </div>
      </div>
      {lines.length > limit && (
        <button
          type="button"
          onClick={() => setShowAll(true)}
          className="w-full border-t border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container)] px-3 py-1 text-left text-[11px] text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
        >
          {t('diff.showMoreLines', { count: lines.length - limit })}
        </button>
      )}
    </div>
  )
}

function ModelSummary({ model }: { model: EditModel }) {
  const t = useTranslation()
  switch (model.kind) {
    case 'applyEdit':
      return (
        <div className="space-y-2">
          {model.instructions && (
            <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-1.5 text-[11.5px] italic text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">
              <span className="mr-1.5 not-italic text-[10px] uppercase tracking-[0.14em] text-[var(--color-outline)]">
                {t('tool.edit.instructions')}
              </span>
              {model.instructions}
            </div>
          )}
          {model.codeEdit && <CodeEditSketch path={model.path} code={model.codeEdit} />}
        </div>
      )
    case 'glob': {
      const rows: MetaRow[] = [{ label: t('tool.edit.globPattern'), value: model.pattern || '—' }]
      return (
        <div className="space-y-1.5">
          <MetaRows rows={rows} />
          {(model.oldString || model.newString) && (
            <div className="overflow-hidden rounded-md border border-[var(--color-border)] bg-[var(--color-code-bg)] font-[var(--font-mono)] text-[11.5px]">
              <div className="flex bg-[var(--color-diff-removed-bg)] px-2 py-0.5 text-[var(--color-code-fg)]">
                <span className="w-4 shrink-0 select-none text-[var(--color-diff-removed-text)]">−</span>
                <span className="min-w-0 whitespace-pre-wrap [overflow-wrap:anywhere]">{model.oldString}</span>
              </div>
              <div className="flex bg-[var(--color-diff-added-bg)] px-2 py-0.5 text-[var(--color-code-fg)]">
                <span className="w-4 shrink-0 select-none text-[var(--color-diff-added-text)]">+</span>
                <span className="min-w-0 whitespace-pre-wrap [overflow-wrap:anywhere]">{model.newString}</span>
              </div>
            </div>
          )}
          <div className="flex flex-wrap items-center gap-1.5">
            {model.regex && <ToolChip tone="outline">{t('tool.edit.regex')}</ToolChip>}
            {model.wordBoundary && <ToolChip tone="outline">{t('tool.edit.wordBoundary')}</ToolChip>}
            {model.maxFiles !== undefined && <ToolChip tone="outline">{t('tool.edit.maxFiles', { count: model.maxFiles })}</ToolChip>}
            {model.confirmToken && (
              <ToolChip tone="neutral" title={model.confirmToken}>
                {t('tool.edit.confirmToken')} {model.confirmToken.slice(0, 8)}
              </ToolChip>
            )}
          </div>
        </div>
      )
    }
    case 'fs': {
      const rows: MetaRow[] = []
      if (model.op === 'copy' || model.op === 'move') {
        rows.push({ label: t('tool.meta.source'), value: model.source ? <FilePathLink path={model.source} /> : '—', title: model.source })
        rows.push({
          label: t('tool.meta.target'),
          value: model.destination ? <FilePathLink path={model.destination} /> : '—',
          title: model.destination,
        })
      } else if (model.source) {
        rows.push({ label: t('tool.meta.path'), value: <FilePathLink path={model.source} />, title: model.source })
      }
      return (
        <div className="space-y-1.5">
          <MetaRows rows={rows} />
          {(model.recursive || model.overwrite) && (
            <div className="flex flex-wrap gap-1.5">
              {model.recursive && <ToolChip tone="outline">{t('tool.edit.recursive')}</ToolChip>}
              {model.overwrite && <ToolChip tone="warning">{t('tool.edit.overwrite')}</ToolChip>}
            </div>
          )}
        </div>
      )
    }
    case 'notebook': {
      const chips: ReactNode[] = []
      if (model.cell) chips.push(<ToolChip key="cell" tone="outline">{t('tool.edit.cell', { cell: model.cell })}</ToolChip>)
      const modeKey =
        model.editMode === 'insert'
          ? 'tool.edit.cellMode.insert'
          : model.editMode === 'delete'
            ? 'tool.edit.cellMode.delete'
            : 'tool.edit.cellMode.replace'
      chips.push(<ToolChip key="mode" tone="neutral">{t(modeKey)}</ToolChip>)
      if (model.cellType) chips.push(<ToolChip key="type" tone="outline">{model.cellType}</ToolChip>)
      return <div className="flex flex-wrap items-center gap-1.5">{chips}</div>
    }
    case 'refactor': {
      const rows: MetaRow[] = []
      if (model.summary) rows.push({ label: t('tool.meta.symbol'), value: model.summary, multiline: true })
      if (model.pattern) rows.push({ label: t('tool.edit.globPattern'), value: model.pattern, multiline: true })
      return <MetaRows rows={rows} />
    }
    case 'patch':
      if (model.files.length <= 1) return null
      return (
        <div className="space-y-0.5 rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-1.5">
          <SectionLabel>{t('tool.edit.patchFiles')}</SectionLabel>
          {model.files.map((file, idx) => (
            <div key={`${file.path}-${idx}`} className="flex min-w-0 items-center gap-2 text-[11px]">
              <span className="w-3 shrink-0 font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]">
                {file.status === 'added' ? 'A' : file.status === 'deleted' ? 'D' : file.status === 'renamed' ? 'R' : 'M'}
              </span>
              <FilePathLink path={file.path} className="flex min-w-0 flex-1">
                <PathText path={file.path} className="text-[11px]" />
              </FilePathLink>
              <DiffCountChips additions={file.additions} deletions={file.deletions} compact />
            </div>
          ))}
        </div>
      )
    default:
      return null
  }
}

function DiagnosticsSection({ lines, paths }: { lines: string[]; paths: string[] }) {
  const t = useTranslation()
  const text = lines.join('\n')
  const parsed = useMemo(() => parseDiagnosticsText(text), [text])
  const resolvePath = useCallback(
    (file: string) => paths.find((candidate) => pathsMatch(candidate, file)) ?? file,
    [paths],
  )
  if (!text.trim()) return null
  const newErrors = parsed.postEdit?.newErrors ?? parsed.errors
  const omitted = parsed.postEdit?.omitted ?? 0
  const hasErrors = newErrors > 0 || parsed.errors > 0
  const rawBody = lines.slice(1).join('\n').trim() || text
  return (
    <div
      className={`space-y-1 rounded-md border px-3 py-2 ${
        hasErrors
          ? 'border-[var(--color-error)]/35 bg-[var(--color-error-container)]/30'
          : 'border-[var(--color-warning)]/30 bg-[var(--color-warning)]/5'
      }`}
    >
      <div className={`flex items-center gap-1.5 text-[11px] font-semibold ${hasErrors ? 'text-[var(--color-error)]' : 'text-[var(--color-warning)]'}`}>
        <span className="material-symbols-outlined text-[14px]">{hasErrors ? 'error' : 'warning'}</span>
        <span>{t('tool.edit.diagnostics')}</span>
        {newErrors > 0 && (
          <ToolChip tone="error">
            {newErrors === 1 ? t('tool.edit.newErrorOne') : t('tool.edit.newErrors', { count: newErrors })}
          </ToolChip>
        )}
        {parsed.warnings > 0 && <ToolChip tone="warning">{t('tool.diagnostics.warnings', { count: parsed.warnings })}</ToolChip>}
      </div>
      {parsed.items.length > 0 ? (
        <DiagnosticRows items={parsed.items} resolvePath={resolvePath} />
      ) : (
        <CappedText text={rawBody} maxLines={16} tone={hasErrors ? 'error' : 'default'} />
      )}
      {omitted > 0 && (
        <div className="text-[10.5px] font-normal text-[var(--color-text-tertiary)]">
          {t('tool.edit.moreDiagnostics', { count: omitted })}
        </div>
      )}
    </div>
  )
}

function InfoLine({ icon, children }: { icon: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 items-start gap-1.5 rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-1.5 text-[11px] text-[var(--color-text-tertiary)]">
      <span className="material-symbols-outlined mt-px shrink-0 text-[13px]">{icon}</span>
      <span className="min-w-0 [overflow-wrap:anywhere]">{children}</span>
    </div>
  )
}

function WriteContentFallback({ model }: { model: Extract<EditModel, { kind: 'write' }> }) {
  if (!model.content) return null
  return <CodeViewer code={model.content} language={inferLanguageFromPath(model.path)} maxLines={30} showLineNumbers />
}

function EditDetailView({
  toolName,
  input,
  result,
  isStreaming,
  interrupted,
  argsStreaming,
  awaitingApproval,
}: ToolViewProps) {
  const t = useTranslation()
  const model = useEditModel(toolName, input)
  const text = useResultText(result)
  const report = useReport(result, text)
  const failed = result?.isError === true
  const preview = previewKindOf(model, report, !!result)
  const unchanged = reportUnchanged(report)
  const status: DiffStatus | undefined = failed
    ? 'failed'
    : preview
      ? preview
      : !result && (isStreaming || argsStreaming)
        ? 'pending'
        : result
          ? 'applied'
          : undefined
  const canRenderInput = inputRenderable(model)
  const useReportDiffs = !!report && report.hasDiff && (report.hasRenderableDiff || !canRenderInput)
  const reportDiffOmitted = !!report && report.hasDiff && !report.hasRenderableDiff && canRenderInput
  const paths = useMemo(() => {
    const fromReport = report ? report.files.flatMap((f) => [f.path, ...f.diffs.map((d) => d.path)]) : []
    return uniquePaths([...modelPaths(model), ...fromReport])
  }, [model, report])
  const firstPath = modelPaths(model)[0] ?? ''
  const showRunning = !result && (isStreaming || argsStreaming) && !interrupted && !awaitingApproval
  const writeOverwriteWithoutDiff =
    model.kind === 'write' && !!report && !report.hasDiff && report.files.some((f) => f.status !== 'added' && /wrote|overwrote/i.test(f.verb))
  const writeIsNew = model.kind === 'write' && !!report && report.files.some((f) => f.status === 'added')
  const notes = report
    ? useReportDiffs
      ? report.notes
      : [...report.notes, ...report.files.flatMap((f) => f.notes)]
    : []

  return (
    <div className="min-w-0 space-y-2">
      {failed && (
        <ErrorBanner
          title={t('tool.edit.failedTitle')}
          text={text.trim() || t('tool.status.failed')}
        />
      )}
      {showRunning && (
        <RunningLine label={firstPath ? t('tool.edit.executing', { path: firstPath }) : t('tool.edit.executingGeneric')} />
      )}
      {preview && !failed && <InfoLine icon="visibility">{t('tool.edit.previewHint')}</InfoLine>}
      <ModelSummary model={model} />
      {report?.headline && (
        <div className="px-0.5 font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">
          {report.headline}
        </div>
      )}
      {unchanged ? (
        <InfoLine icon="check_circle">{t('tool.edit.unchangedHint')}</InfoLine>
      ) : useReportDiffs && report ? (
        <ReportDiffs report={report} status={status ?? 'applied'} />
      ) : writeOverwriteWithoutDiff ? (
        <WriteContentFallback model={model as Extract<EditModel, { kind: 'write' }>} />
      ) : (
        <InputDiffs model={model} status={status} writeIsNew={writeIsNew} />
      )}
      {reportDiffOmitted && <InfoLine icon="visibility_off">{t('tool.edit.fullDiffOmitted')}</InfoLine>}
      {failed && (model.kind === 'edits' || model.kind === 'write' || model.kind === 'patch' || model.kind === 'diffApply') && (
        <div className="text-[10.5px] text-[var(--color-text-tertiary)]">{t('tool.edit.notAppliedHint')}</div>
      )}
      {report && !useReportDiffs && !unchanged && report.files.length > 0 && (model.kind === 'fs' || model.kind === 'refactor' || model.kind === 'glob' || model.kind === 'generic') && (
        <div className="space-y-1">
          {report.files.map((file, idx) => (
            <FileSummaryRow key={`${file.path}-${idx}`} file={file} />
          ))}
        </div>
      )}
      {report?.omittedDiffFiles !== undefined && report.omittedDiffFiles > 0 && (
        <InfoLine icon="unfold_less">{t('tool.edit.diffsOmitted', { count: report.omittedDiffFiles })}</InfoLine>
      )}
      {report?.confirmToken && (
        <div className="flex flex-wrap items-center gap-1.5">
          <ToolChip tone="neutral" title={report.confirmToken}>
            {t('tool.edit.confirmToken')} {report.confirmToken.slice(0, 8)}
          </ToolChip>
        </div>
      )}
      <NoteList notes={notes} />
      {report && report.diagnostics.length > 0 && <DiagnosticsSection lines={report.diagnostics} paths={paths} />}
      {report && report.extra.length > 0 && (
        <div className="rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-1.5">
          <CappedText text={report.extra.join('\n')} maxLines={14} tone="muted" />
        </div>
      )}
    </div>
  )
}

export const EditDetail = withToolLinkScope(EditDetailView)
