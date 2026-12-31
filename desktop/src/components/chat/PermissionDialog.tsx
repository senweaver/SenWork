// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useRef, useState } from 'react'
import { useShallow } from 'zustand/react/shallow'
import {
  useChatStore,
  type PermissionResolution,
  type PermissionRuleScope,
} from '../../stores/chatStore'
import { useTabStore } from '../../stores/tabStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useTranslation } from '../../i18n'
import type { TranslationKey } from '../../i18n'
import { Button } from '../shared/Button'
import { DiffViewer, type DiffStatus } from './DiffViewer'
import { focusSession } from '../../lib/focusSession'
import { workspaceFilesApi } from '../../api/workspaceFiles'
import { approvalRulesApi } from '../../api/approvalRules'
import { ApiError } from '../../api/client'
import { resolveWorkspaceFile } from '../../lib/workspacePath'
import {
  computeHunks,
  parseEditReport,
  parsePatchText,
  parseUnifiedDiff,
  patchTextFromInput,
  type DiffFile,
  type DiffHunk,
} from '../../lib/diffParse'

type Props = {
  requestId: string
  toolName: string
  input: unknown
  description?: string
  sessionId?: string | null
}

type Translate = (key: TranslationKey, params?: Record<string, string | number>) => string

type PermissionKind =
  | 'shell'
  | 'write'
  | 'edit'
  | 'applyEdit'
  | 'patch'
  | 'globEdit'
  | 'delete'
  | 'move'
  | 'copy'
  | 'generic'

type EditEntry = { path: string; oldString: string; newString: string }

type PermissionModel = {
  kind: PermissionKind
  primaryPath: string
  secondaryPath: string
  command: string
  cwd: string
  powershell: boolean
  content: string
  diffText: string
  instructions: string
  codeEdit: string
  oldString: string
  newString: string
  edits: EditEntry[]
  patchText: string
  patchFiles: DiffFile[]
  recursive: boolean
  defaultPattern: string
  fileScoped: boolean
}

type ExistingFile = {
  status: 'idle' | 'loading' | 'ready' | 'missing' | 'unavailable'
  content: string
}

type SuggestedRule = { tool: string; pattern: string }

type PreviewFile = { path: string; hunks: DiffHunk[] }

type RequestPreview = { files: PreviewFile[]; text: string }

type DiffPresentation = { status?: DiffStatus; lineLinks?: boolean }

const TOOL_ALIASES: Record<string, string> = {
  bash: 'shell',
  sh: 'shell',
  exec: 'shell',
  command: 'shell',
  cmd: 'shell',
  terminal: 'shell',
  run_command: 'shell',
  runcommand: 'shell',
  shell_command: 'shell',
  write: 'file_write',
  writefile: 'file_write',
  write_file: 'file_write',
  create_file: 'file_write',
  createfile: 'file_write',
  file_create: 'file_write',
  edit: 'file_edit',
  str_replace: 'file_edit',
  str_replace_editor: 'file_edit',
  str_replace_based_edit_tool: 'file_edit',
  edit_file: 'file_edit',
  editfile: 'file_edit',
  search_replace: 'file_edit',
  multi_edit: 'file_edit',
  multiedit: 'file_edit',
  apply_patch: 'patch_apply',
  applypatch: 'patch_apply',
  diff_apply: 'patch_apply',
  diffapply: 'patch_apply',
}
const FILE_RULE_TOOLS = new Set([
  'notebook_edit',
  'lsp_rename',
  'lsp_format',
  'code_xfile_refactor',
  'create_directory',
  'restore_file',
])
const FILE_PATH_KEYS = [
  'path',
  'file_path',
  'filePath',
  'filepath',
  'target_file',
  'targetFile',
  'notebook_path',
  'notebookPath',
  'target_notebook',
  'targetNotebook',
] as const
const OLD_STRING_KEYS = ['old_string', 'old_str', 'oldString', 'old_text', 'oldText', 'old'] as const
const NEW_STRING_KEYS = ['new_string', 'new_str', 'newString', 'new_text', 'newText', 'new'] as const
const CONTENT_KEYS = ['content', 'contents', 'text', 'file_text', 'fileText'] as const
const PREVIEW_DIFF_KEYS = ['diff', 'patch', 'unifiedDiff', 'unified_diff'] as const
const PREVIEW_OLD_KEYS = [
  'oldContent',
  'old_content',
  'before',
  'original',
  ...OLD_STRING_KEYS,
] as const
const PREVIEW_NEW_KEYS = [
  'newContent',
  'new_content',
  'after',
  'updated',
  ...NEW_STRING_KEYS,
] as const
const PREVIEW_TEXT_KEYS = ['summary', 'message', 'note', 'description'] as const
const MAX_DIFF_PREVIEW_CHARS = 300_000
const MAX_PREVIEW_FILES = 20
const MAX_PREVIEW_NOTE_CHARS = 4_000
const MAX_EXTRA_SUGGESTION_CHIPS = 6

function asRecord(input: unknown): Record<string, unknown> {
  return input && typeof input === 'object' && !Array.isArray(input)
    ? (input as Record<string, unknown>)
    : {}
}

function canonicalToolName(name: string): string {
  const trimmed = name.trim()
  return TOOL_ALIASES[trimmed.toLowerCase()] ?? trimmed
}

function toolArguments(input: unknown): unknown {
  const obj = asRecord(input)
  if (obj.kind !== 'guardrail_approval') return input
  const inner = obj.input
  return inner && typeof inner === 'object' && !Array.isArray(inner) ? inner : input
}

function guardrailReason(input: unknown): string {
  const obj = asRecord(input)
  if (obj.kind !== 'guardrail_approval') return ''
  return typeof obj.reason === 'string' ? obj.reason.trim() : ''
}

function pickString(obj: Record<string, unknown>, keys: readonly string[]): string {
  for (const key of keys) {
    const value = obj[key]
    if (typeof value === 'string' && value.trim()) return value.trim()
  }
  return ''
}

function pickRawString(obj: Record<string, unknown>, keys: readonly string[]): string {
  for (const key of keys) {
    const value = obj[key]
    if (typeof value === 'string') return value
  }
  return ''
}

function baseName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path
}

function folderGlob(path: string): string {
  const norm = path.replace(/\\/g, '/')
  const idx = norm.lastIndexOf('/')
  return idx > 0 ? `${norm.slice(0, idx)}/**` : ''
}

function escapeGlob(path: string): string {
  return path.replace(/[*?[\]{}]/g, (ch) => `[${ch}]`)
}

function filePattern(path: string): string {
  return escapeGlob(path.replace(/\\/g, '/'))
}

function previewFilesFromText(text: string, fallbackPath: string): PreviewFile[] {
  if (!text.trim() || text.length > MAX_DIFF_PREVIEW_CHARS) return []
  const out: PreviewFile[] = []
  for (const file of parsePatchText(text)) {
    if (file.hunks.length > 0) out.push({ path: file.path || fallbackPath, hunks: file.hunks })
  }
  if (out.length > 0) return out
  for (const entry of parseEditReport(text).files) {
    for (const file of entry.diffs) {
      if (file.hunks.length === 0) continue
      out.push({ path: file.path || entry.path || fallbackPath, hunks: file.hunks })
    }
  }
  return out
}

function previewFilesFromEntry(entry: Record<string, unknown>, fallbackPath: string): PreviewFile[] {
  const path = pickString(entry, ['file', ...FILE_PATH_KEYS]) || fallbackPath
  const diffText = pickRawString(entry, PREVIEW_DIFF_KEYS)
  if (diffText.trim()) return previewFilesFromText(diffText, path)
  const hasOld = PREVIEW_OLD_KEYS.some((key) => typeof entry[key] === 'string')
  const hasNew = PREVIEW_NEW_KEYS.some((key) => typeof entry[key] === 'string')
  if (!hasOld && !hasNew) return []
  const oldText = pickRawString(entry, PREVIEW_OLD_KEYS)
  const newText = pickRawString(entry, PREVIEW_NEW_KEYS)
  if (oldText.length + newText.length > MAX_DIFF_PREVIEW_CHARS) return []
  const hunks = computeHunks(oldText, newText)
  return hunks && hunks.length > 0 ? [{ path, hunks }] : []
}

function readRequestPreview(raw: unknown, fallbackPath: string): RequestPreview | null {
  if (raw === undefined || raw === null) return null
  const files: PreviewFile[] = []
  let text = ''
  const collect = (item: unknown, nested: boolean) => {
    if (files.length >= MAX_PREVIEW_FILES) return
    if (typeof item === 'string') {
      const parsed = previewFilesFromText(item, fallbackPath)
      if (parsed.length > 0) files.push(...parsed)
      else if (!text) text = item.trim()
      return
    }
    const entry = asRecord(item)
    files.push(...previewFilesFromEntry(entry, fallbackPath))
    if (!text) text = pickString(entry, PREVIEW_TEXT_KEYS)
    if (!nested && Array.isArray(entry.files)) {
      for (const child of entry.files) collect(child, true)
    }
  }
  if (Array.isArray(raw)) {
    for (const item of raw) collect(item, false)
  } else {
    collect(raw, false)
  }
  if (files.length === 0 && !text) return null
  return {
    files: files.slice(0, MAX_PREVIEW_FILES),
    text:
      text.length > MAX_PREVIEW_NOTE_CHARS ? `${text.slice(0, MAX_PREVIEW_NOTE_CHARS)}\u2026` : text,
  }
}

function readSuggestedRules(source: unknown, toolName: string): SuggestedRule[] {
  if (!Array.isArray(source)) return []
  const canonical = canonicalToolName(toolName)
  const out: SuggestedRule[] = []
  for (const item of source) {
    const entry = asRecord(item)
    const tool = pickString(entry, ['tool', 'toolName', 'tool_name'])
    if (!tool || canonicalToolName(tool) !== canonical) continue
    const pattern = typeof entry.pattern === 'string' ? entry.pattern.trim() : ''
    if (out.some((rule) => rule.pattern === pattern)) continue
    out.push({ tool, pattern })
  }
  return out
}

function shellPattern(command: string): string {
  const words: string[] = []
  for (const token of command.trim().split(/\s+/).filter(Boolean)) {
    if (words.length === 0 && /^[A-Za-z_][A-Za-z0-9_]*=/.test(token)) continue
    if (/[|;&<>()`$]/.test(token)) break
    words.push(token)
    if (words.length === 2) break
  }
  return words.length > 0 ? `${words.join(' ')}:*` : '*'
}

function readEditEntries(obj: Record<string, unknown>, fallbackPath: string): EditEntry[] {
  const raw = Array.isArray(obj.edits) && obj.edits.length > 0 ? obj.edits : [obj]
  const out: EditEntry[] = []
  for (const item of raw) {
    const entry = asRecord(item)
    const oldString = pickRawString(entry, OLD_STRING_KEYS)
    const newString = pickRawString(entry, NEW_STRING_KEYS)
    if (!oldString && !newString) continue
    out.push({
      path: pickString(entry, FILE_PATH_KEYS) || fallbackPath,
      oldString,
      newString,
    })
  }
  return out
}

function buildPermissionModel(toolName: string, input: unknown): PermissionModel {
  const obj = asRecord(input)
  const canonical = canonicalToolName(toolName)
  const base: PermissionModel = {
    kind: 'generic',
    primaryPath: '',
    secondaryPath: '',
    command: '',
    cwd: '',
    powershell: false,
    content: '',
    diffText: '',
    instructions: '',
    codeEdit: '',
    oldString: '',
    newString: '',
    edits: [],
    patchText: '',
    patchFiles: [],
    recursive: obj.recursive === true,
    defaultPattern: '*',
    fileScoped: false,
  }
  const filePath = pickString(obj, FILE_PATH_KEYS)
  const withFilePattern = (model: PermissionModel, path: string): PermissionModel => ({
    ...model,
    primaryPath: path,
    defaultPattern: path ? filePattern(path) : '*',
    fileScoped: Boolean(path),
  })

  if (canonical === 'shell' || canonical === 'powershell') {
    const command = pickRawString(obj, ['command', 'cmd', 'script'])
    return {
      ...base,
      kind: 'shell',
      command,
      cwd: pickString(obj, ['working_dir', 'workingDir', 'cwd']),
      powershell: canonical === 'powershell',
      defaultPattern: shellPattern(command),
    }
  }
  if (canonical === 'file_write') {
    return withFilePattern(
      {
        ...base,
        kind: 'write',
        content: pickRawString(obj, CONTENT_KEYS),
        diffText: pickRawString(obj, ['diff', 'unified_diff']),
      },
      filePath,
    )
  }
  if (canonical === 'file_edit') {
    const edits = readEditEntries(obj, filePath)
    return withFilePattern({ ...base, kind: 'edit', edits }, filePath || edits[0]?.path || '')
  }
  if (canonical === 'apply_edit') {
    return withFilePattern(
      {
        ...base,
        kind: 'applyEdit',
        instructions: pickString(obj, ['instructions', 'instruction', 'description']),
        codeEdit: pickRawString(obj, ['code_edit', 'code']),
      },
      filePath,
    )
  }
  if (canonical === 'patch_apply') {
    const patchText = patchTextFromInput(obj)
    const patchFiles = patchText ? parsePatchText(patchText) : []
    const firstPath = patchFiles[0]?.path ?? ''
    return withFilePattern(
      { ...base, kind: 'patch', patchText, patchFiles },
      patchFiles.length === 1 ? firstPath : '',
    )
  }
  if (canonical === 'glob_edit') {
    const pattern = pickString(obj, ['pattern', 'glob', 'glob_pattern', 'path'])
    return {
      ...base,
      kind: 'globEdit',
      primaryPath: pattern,
      oldString: pickRawString(obj, OLD_STRING_KEYS),
      newString: pickRawString(obj, NEW_STRING_KEYS),
      defaultPattern: pattern || '*',
    }
  }
  if (canonical === 'delete_path') {
    return withFilePattern({ ...base, kind: 'delete' }, filePath)
  }
  if (canonical === 'move_path' || canonical === 'copy_path') {
    const source = pickString(obj, [
      'source',
      'src',
      'from',
      'source_path',
      'old_path',
      ...FILE_PATH_KEYS,
    ])
    return withFilePattern(
      {
        ...base,
        kind: canonical === 'move_path' ? 'move' : 'copy',
        secondaryPath: pickString(obj, [
          'destination',
          'dest',
          'to',
          'target',
          'destination_path',
          'target_path',
          'new_path',
        ]),
      },
      source,
    )
  }
  if (FILE_RULE_TOOLS.has(canonical) && filePath) {
    return withFilePattern(base, filePath)
  }
  return base
}

function permissionTitle(model: PermissionModel, toolName: string, t: Translate): string {
  const name = model.primaryPath ? baseName(model.primaryPath) : ''
  switch (model.kind) {
    case 'shell':
      return t('permission.allowBash')
    case 'write':
      return name ? t('permission.title.write', { name }) : t('permission.allowTool', { toolName })
    case 'edit':
    case 'applyEdit':
      return name ? t('permission.title.edit', { name }) : t('permission.allowTool', { toolName })
    case 'patch':
      return t('permission.title.patch', { count: Math.max(1, model.patchFiles.length) })
    case 'globEdit':
      return t('permission.title.globEdit', { pattern: model.primaryPath || '*' })
    case 'delete':
      return name ? t('permission.title.delete', { name }) : t('permission.allowTool', { toolName })
    case 'move':
      return name ? t('permission.title.move', { name }) : t('permission.allowTool', { toolName })
    case 'copy':
      return name ? t('permission.title.copy', { name }) : t('permission.allowTool', { toolName })
    case 'generic':
    default:
      return t('permission.allowTool', { toolName })
  }
}

function toolIcon(model: PermissionModel, toolName: string): { icon: string; color: string } {
  switch (model.kind) {
    case 'shell':
      return { icon: 'terminal', color: 'var(--color-warning)' }
    case 'write':
      return { icon: 'edit_document', color: 'var(--color-success)' }
    case 'edit':
    case 'applyEdit':
    case 'globEdit':
      return { icon: 'edit_note', color: 'var(--color-brand)' }
    case 'patch':
      return { icon: 'difference', color: 'var(--color-brand)' }
    case 'delete':
      return { icon: 'delete', color: 'var(--color-error)' }
    case 'move':
      return { icon: 'drive_file_move', color: 'var(--color-secondary)' }
    case 'copy':
      return { icon: 'file_copy', color: 'var(--color-secondary)' }
    case 'generic':
    default:
      return toolName.includes('__')
        ? { icon: 'extension', color: 'var(--color-tertiary)' }
        : { icon: 'shield', color: 'var(--color-text-tertiary)' }
  }
}

function resolutionKey(resolution: PermissionResolution): TranslationKey {
  switch (resolution) {
    case 'approved':
      return 'permission.resolution.approved'
    case 'denied':
      return 'permission.resolution.denied'
    case 'timeout':
      return 'permission.resolution.timeout'
    case 'cancelled':
    default:
      return 'permission.resolution.cancelled'
  }
}

function prettyJson(input: unknown): string {
  if (typeof input === 'string') return input
  try {
    return JSON.stringify(input, null, 2) ?? ''
  } catch {
    return String(input)
  }
}

function useExistingFile(enabled: boolean, workDir: string | null, path: string): ExistingFile {
  const [state, setState] = useState<ExistingFile>({ status: 'idle', content: '' })
  useEffect(() => {
    if (!enabled || !path) {
      setState({ status: 'idle', content: '' })
      return
    }
    const target = resolveWorkspaceFile([workDir], path)
    if (!target) {
      setState({ status: 'unavailable', content: '' })
      return
    }
    let cancelled = false
    setState({ status: 'loading', content: '' })
    workspaceFilesApi
      .readFile({ root: target.root, path: target.relPath })
      .then((file) => {
        if (cancelled) return
        if (file.isBinary || file.encoding !== 'utf8') {
          setState({ status: 'unavailable', content: '' })
        } else {
          setState({ status: 'ready', content: file.content })
        }
      })
      .catch((err: unknown) => {
        if (cancelled) return
        setState({
          status: err instanceof ApiError && err.status === 404 ? 'missing' : 'unavailable',
          content: '',
        })
      })
    return () => {
      cancelled = true
    }
  }, [enabled, workDir, path])
  return state
}

function PathRow({ icon, path, title }: { icon: string; path: string; title?: string }) {
  return (
    <div
      className="flex items-center gap-2 rounded-[var(--radius-md)] bg-[var(--color-surface-container)] px-3 py-2 text-xs font-[var(--font-mono)] text-[var(--color-text-secondary)]"
      title={title ?? path}
    >
      <span className="material-symbols-outlined text-[14px] text-[var(--color-outline)] flex-shrink-0">
        {icon}
      </span>
      <span className="truncate">{path}</span>
    </div>
  )
}

function RawBlock({ text }: { text: string }) {
  return (
    <pre className="max-h-[260px] overflow-auto rounded-[var(--radius-md)] bg-[var(--color-terminal-bg)] px-3 py-2.5 font-[var(--font-mono)] text-[12px] leading-[1.5] text-[var(--color-terminal-fg)] whitespace-pre-wrap break-words">
      {text}
    </pre>
  )
}

function DiffOrText({
  path,
  oldString,
  newString,
  note,
  label,
  presentation,
  t,
}: {
  path: string
  oldString: string
  newString: string
  note?: string
  label?: string
  presentation: DiffPresentation
  t: Translate
}) {
  const size = oldString.length + newString.length
  if (size > MAX_DIFF_PREVIEW_CHARS) {
    const head = newString.slice(0, 20_000)
    return (
      <div className="space-y-1">
        <div className="text-[11px] text-[var(--color-text-tertiary)]">
          {t('permission.preview.tooLarge', { size: size.toLocaleString() })}
        </div>
        <RawBlock text={head} />
      </div>
    )
  }
  return (
    <DiffViewer
      filePath={path || 'file'}
      oldString={oldString}
      newString={newString}
      initialLines={160}
      {...presentation}
      {...(note ? { note } : {})}
      {...(label ? { label } : {})}
    />
  )
}

function DerivedPreview({
  model,
  input,
  existing,
  presentation,
  t,
}: {
  model: PermissionModel
  input: unknown
  existing: ExistingFile
  presentation: DiffPresentation
  t: Translate
}) {
  switch (model.kind) {
    case 'shell':
      return (
        <div className="space-y-1.5">
          {model.cwd && (
            <div
              className="flex items-center gap-1.5 text-[11px] text-[var(--color-text-tertiary)]"
              title={model.cwd}
            >
              <span className="material-symbols-outlined text-[13px]">folder</span>
              <span>{t('permission.workingDir')}</span>
              <span className="min-w-0 truncate font-[var(--font-mono)] text-[var(--color-text-secondary)]">
                {model.cwd}
              </span>
            </div>
          )}
          <div className="max-h-[260px] overflow-auto rounded-[var(--radius-md)] bg-[var(--color-terminal-bg)] px-3 py-2.5">
            <pre className="font-[var(--font-mono)] text-[12px] leading-[1.5] text-[var(--color-terminal-fg)] whitespace-pre-wrap break-words">
              <span className="text-[var(--color-terminal-accent)] select-none">
                {model.powershell ? 'PS> ' : '$ '}
              </span>
              {model.command}
            </pre>
          </div>
        </div>
      )
    case 'write': {
      const pathRow = model.primaryPath ? (
        <PathRow icon="description" path={model.primaryPath} />
      ) : null
      if (model.diffText) {
        const files = parseUnifiedDiff(model.diffText)
        if (files.length > 0) {
          return (
            <div className="space-y-2">
              {pathRow}
              {files.map((file, idx) => (
                <DiffViewer
                  key={`${file.path}-${idx}`}
                  filePath={file.path || model.primaryPath || 'file'}
                  hunks={file.hunks}
                  {...presentation}
                />
              ))}
            </div>
          )
        }
      }
      if (existing.status === 'loading') {
        return (
          <div className="space-y-2">
            {pathRow}
            <div className="px-1 text-[11px] text-[var(--color-text-tertiary)]">
              {t('permission.preview.loadingCurrent')}
            </div>
          </div>
        )
      }
      const oldString = existing.status === 'ready' ? existing.content : ''
      const note =
        existing.status === 'missing'
          ? t('permission.preview.newFile')
          : existing.status === 'unavailable'
            ? t('permission.preview.currentUnavailable')
            : existing.status === 'ready' && existing.content === model.content
              ? t('permission.preview.noChanges')
              : undefined
      return (
        <div className="space-y-2">
          {pathRow}
          <DiffOrText
            path={model.primaryPath}
            oldString={oldString}
            newString={model.content}
            note={note}
            presentation={presentation}
            t={t}
          />
        </div>
      )
    }
    case 'edit':
      if (model.edits.length === 0) return <RawBlock text={prettyJson(input)} />
      return (
        <div className="space-y-2">
          {model.primaryPath && <PathRow icon="description" path={model.primaryPath} />}
          {model.edits.map((edit, idx) => (
            <DiffOrText
              key={`${edit.path}-${idx}`}
              path={edit.path || model.primaryPath}
              oldString={edit.oldString}
              newString={edit.newString}
              label={
                model.edits.length > 1
                  ? t('permission.preview.editIndex', { index: idx + 1, total: model.edits.length })
                  : undefined
              }
              presentation={presentation}
              t={t}
            />
          ))}
        </div>
      )
    case 'applyEdit':
      return (
        <div className="space-y-2">
          {model.primaryPath && <PathRow icon="description" path={model.primaryPath} />}
          {model.instructions && (
            <p className="text-xs text-[var(--color-text-secondary)] whitespace-pre-wrap">
              {model.instructions}
            </p>
          )}
          {model.codeEdit ? (
            <DiffOrText
              path={model.primaryPath}
              oldString=""
              newString={model.codeEdit}
              note={t('permission.preview.sketch')}
              presentation={presentation}
              t={t}
            />
          ) : (
            <RawBlock text={prettyJson(input)} />
          )}
        </div>
      )
    case 'patch':
      if (model.patchFiles.length === 0) {
        return (
          <div className="space-y-1">
            <div className="text-[11px] text-[var(--color-text-tertiary)]">
              {t('permission.preview.patchEmpty')}
            </div>
            <RawBlock text={model.patchText || prettyJson(input)} />
          </div>
        )
      }
      return (
        <div className="space-y-2">
          {model.patchFiles.map((file, idx) => (
            <DiffViewer
              key={`${file.path}-${idx}`}
              filePath={file.path || 'file'}
              hunks={file.hunks}
              initialLines={160}
              {...presentation}
            />
          ))}
        </div>
      )
    case 'globEdit':
      return (
        <div className="space-y-2">
          <PathRow icon="search" path={model.primaryPath || '*'} />
          <DiffOrText
            path={model.primaryPath || 'pattern'}
            oldString={model.oldString}
            newString={model.newString}
            label={model.primaryPath || undefined}
            presentation={presentation}
            t={t}
          />
        </div>
      )
    case 'delete':
      return (
        <div className="space-y-1.5">
          <div className="text-xs font-medium text-[var(--color-error)]">
            {model.recursive ? t('permission.fs.deleteRecursive') : t('permission.fs.delete')}
          </div>
          <PathRow icon="delete" path={model.primaryPath || '?'} />
        </div>
      )
    case 'move':
    case 'copy':
      return (
        <div className="space-y-1.5">
          <div className="text-xs font-medium text-[var(--color-text-secondary)]">
            {model.kind === 'move' ? t('permission.fs.move') : t('permission.fs.copy')}
          </div>
          <PathRow icon="description" path={model.primaryPath || '?'} />
          <div className="flex items-center gap-1 pl-3 text-[11px] text-[var(--color-text-tertiary)]">
            <span className="material-symbols-outlined text-[13px]">south</span>
            {t('permission.fs.to')}
          </div>
          <PathRow icon="folder_open" path={model.secondaryPath || '?'} />
        </div>
      )
    case 'generic':
    default:
      if (!model.primaryPath) return <RawBlock text={prettyJson(input)} />
      return (
        <div className="space-y-2">
          <PathRow icon="description" path={model.primaryPath} />
          <RawBlock text={prettyJson(input)} />
        </div>
      )
  }
}

function PermissionPreview({
  model,
  input,
  existing,
  requestPreview,
  presentation,
  t,
}: {
  model: PermissionModel
  input: unknown
  existing: ExistingFile
  requestPreview: RequestPreview | null
  presentation: DiffPresentation
  t: Translate
}) {
  const serverNote = requestPreview?.text ? (
    <p className="max-h-[120px] overflow-auto whitespace-pre-wrap text-xs text-[var(--color-text-secondary)]">
      {requestPreview.text}
    </p>
  ) : null
  const serverDiffs =
    requestPreview && requestPreview.files.length > 0
      ? requestPreview.files.map((file, idx) => (
          <DiffViewer
            key={`${file.path}-${idx}`}
            filePath={file.path || model.primaryPath || 'file'}
            hunks={file.hunks}
            initialLines={160}
            {...presentation}
          />
        ))
      : null
  const describesAction =
    model.kind === 'shell' || model.kind === 'delete' || model.kind === 'move' || model.kind === 'copy'

  if (serverDiffs && !describesAction) {
    return (
      <div className="space-y-2">
        {model.kind === 'globEdit' ? (
          <PathRow icon="search" path={model.primaryPath || '*'} />
        ) : model.primaryPath ? (
          <PathRow icon="description" path={model.primaryPath} />
        ) : null}
        {model.kind === 'applyEdit' && model.instructions && (
          <p className="text-xs text-[var(--color-text-secondary)] whitespace-pre-wrap">
            {model.instructions}
          </p>
        )}
        {serverNote}
        {serverDiffs}
      </div>
    )
  }

  const derived = (
    <DerivedPreview
      model={model}
      input={input}
      existing={existing}
      presentation={presentation}
      t={t}
    />
  )
  if (!serverNote && !serverDiffs) return derived
  return (
    <div className="space-y-2">
      {derived}
      {serverNote}
      {serverDiffs}
    </div>
  )
}

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  const tag = target.tagName
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable
}

export function PermissionDialog({
  requestId,
  toolName,
  input,
  description,
  sessionId: ownerSessionIdProp,
}: Props) {
  const t = useTranslation()
  const respondToPermission = useChatStore((s) => s.respondToPermission)
  const activeTabId = useTabStore((s) => s.activeTabId)
  const ownerSessionId = ownerSessionIdProp ?? activeTabId
  const queue = useChatStore(
    useShallow((s) => {
      const sess = ownerSessionId ? s.sessions[ownerSessionId] : undefined
      const list = sess
        ? (sess.pendingPermissions ?? (sess.pendingPermission ? [sess.pendingPermission] : []))
        : []
      const position = list.findIndex((p) => p.requestId === requestId)
      const request = position >= 0 ? list[position] : undefined
      return {
        position,
        total: list.length,
        resolution: sess?.permissionResolutions?.[requestId] ?? null,
        carriedRules: request?.suggestedRules,
        carriedPreview: request?.preview,
      }
    }),
  )
  const workDir = useSessionStore((s) =>
    ownerSessionId
      ? s.sessions.find((entry) => entry.id === ownerSessionId)?.workDir?.trim() || null
      : null,
  )
  const isPending = queue.position >= 0
  const isHead = queue.position === 0
  const isCrossSession = Boolean(ownerSessionId && ownerSessionId !== activeTabId)
  const morePending = isHead ? queue.total - 1 : 0

  const toolInput = useMemo(() => toolArguments(input), [input])
  const model = useMemo(() => buildPermissionModel(toolName, toolInput), [toolName, toolInput])
  const [retainedPreview, setRetainedPreview] = useState<unknown>(queue.carriedPreview)
  useEffect(() => {
    if (queue.carriedPreview !== undefined) setRetainedPreview(queue.carriedPreview)
  }, [queue.carriedPreview])
  const requestPreview = useMemo(
    () => readRequestPreview(queue.carriedPreview ?? retainedPreview, model.primaryPath),
    [queue.carriedPreview, retainedPreview, model.primaryPath],
  )
  const hasRequestDiff = requestPreview !== null && requestPreview.files.length > 0
  const changeNotApplied =
    isPending ||
    queue.resolution === 'denied' ||
    queue.resolution === 'timeout' ||
    queue.resolution === 'cancelled'
  const diffPresentation = useMemo<DiffPresentation>(
    () => (changeNotApplied ? { status: 'preview' } : { lineLinks: false }),
    [changeNotApplied],
  )
  const carriesRules = Array.isArray(queue.carriedRules)
  const [fetchedRules, setFetchedRules] = useState<unknown>(undefined)
  const needsRuleLookup = isPending && !isCrossSession && !carriesRules

  useEffect(() => {
    if (!needsRuleLookup) return
    let cancelled = false
    approvalRulesApi
      .suggest({ requestId })
      .catch((err: unknown) => {
        if (err instanceof ApiError && err.status === 400) {
          return approvalRulesApi.suggest({ toolName, input: toolInput })
        }
        throw err
      })
      .then((result) => {
        if (!cancelled) setFetchedRules(result.suggestions)
      })
      .catch(() => {
        if (!cancelled) setFetchedRules(undefined)
      })
    return () => {
      cancelled = true
    }
  }, [needsRuleLookup, requestId, toolName, toolInput])

  const suggestions = useMemo(
    () => readSuggestedRules(carriesRules ? queue.carriedRules : fetchedRules, toolName),
    [carriesRules, queue.carriedRules, fetchedRules, toolName],
  )
  const suggested = suggestions[0] ?? null
  const basePattern = suggested ? suggested.pattern : model.defaultPattern
  const [pattern, setPattern] = useState(basePattern)
  const [patternEdited, setPatternEdited] = useState(false)
  const [feedback, setFeedback] = useState('')
  const [feedbackOpen, setFeedbackOpen] = useState(false)
  const [detailsOpen, setDetailsOpen] = useState(false)
  const [submitting, setSubmitting] = useState(false)
  const feedbackRef = useRef<HTMLTextAreaElement>(null)

  useEffect(() => {
    if (!patternEdited) setPattern(basePattern)
  }, [basePattern, patternEdited])

  const applyPattern = (value: string, edited: boolean) => {
    setPattern(value)
    setPatternEdited(edited)
  }

  useEffect(() => {
    if (!isPending) setSubmitting(false)
  }, [isPending])

  useEffect(() => {
    if (feedbackOpen) feedbackRef.current?.focus()
  }, [feedbackOpen])

  const existing = useExistingFile(
    isPending && model.kind === 'write' && !model.diffText && !hasRequestDiff,
    workDir,
    model.primaryPath,
  )

  const respond = (
    allowed: boolean,
    rule: PermissionRuleScope,
    extra?: { pattern?: string; feedback?: string },
  ) => {
    if (!ownerSessionId || !isPending || submitting) return
    setSubmitting(true)
    const ok = respondToPermission(ownerSessionId, requestId, allowed, {
      rule,
      ...(extra?.pattern ? { pattern: extra.pattern } : {}),
      ...(extra?.feedback ? { feedback: extra.feedback } : {}),
    })
    if (!ok) setSubmitting(false)
  }
  const typedPattern = pattern.trim()
  const usesSuggestedRules =
    suggested !== null && (typedPattern === '' || typedPattern === suggested.pattern)
  const ruleExtra = (): { pattern?: string } => {
    if (usesSuggestedRules) return {}
    const value = typedPattern || model.defaultPattern
    return value ? { pattern: value } : {}
  }
  const allowOnce = () => respond(true, 'once')
  const allowSession = () => respond(true, 'session', ruleExtra())
  const allowProject = () => respond(true, 'project', ruleExtra())
  const deny = () => respond(false, 'once', { feedback: feedback.trim() })

  const actionsRef = useRef({ allowOnce, allowSession, allowProject, deny })
  actionsRef.current = { allowOnce, allowSession, allowProject, deny }

  useEffect(() => {
    if (!isHead || isCrossSession || !ownerSessionId) return
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || e.repeat) return
      if (e.ctrlKey || e.metaKey || e.altKey) return
      if (isEditableElement(e.target)) return
      if (document.querySelector('[role="dialog"], [data-modal-root]')) return
      const actions = actionsRef.current
      let handled = true
      switch (e.key) {
        case 'Enter':
        case '1':
          actions.allowOnce()
          break
        case '2':
          actions.allowSession()
          break
        case '3':
          actions.allowProject()
          break
        case '4':
        case 'Escape':
          actions.deny()
          break
        default:
          handled = false
      }
      if (handled) e.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [isHead, isCrossSession, ownerSessionId])

  const meta = toolIcon(model, toolName)
  const title = permissionTitle(model, toolName, t)
  const showBody = isPending || detailsOpen
  const folderPattern = model.fileScoped ? folderGlob(basePattern) : ''
  const filePatternChoice = folderPattern
    ? typedPattern === folderPattern
      ? { label: t('permission.useFilePattern'), value: basePattern }
      : { label: t('permission.useFolderPattern'), value: folderPattern }
    : null
  const extraSuggestions = usesSuggestedRules ? suggestions.slice(1) : []
  const shownExtraSuggestions = extraSuggestions.slice(0, MAX_EXTRA_SUGGESTION_CHIPS)
  const hiddenExtraSuggestions = extraSuggestions.length - shownExtraSuggestions.length
  const canRestoreSuggestion =
    suggested !== null && !usesSuggestedRules && typedPattern !== folderPattern
  const patternPlaceholder = suggested
    ? suggested.pattern || t('permission.patternAny')
    : model.defaultPattern
  const requestNote = description || guardrailReason(input)

  const optionCls =
    'group flex w-full items-center gap-2 rounded-[var(--radius-md)] border px-2.5 py-1.5 text-left text-xs transition-colors disabled:cursor-not-allowed disabled:opacity-50'
  const keyBadge = (key: string) =>
    isHead && !isCrossSession ? (
      <span className="inline-flex h-4 min-w-4 items-center justify-center rounded bg-[var(--color-surface-container-high)] px-1 font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]">
        {key}
      </span>
    ) : null

  return (
    <div
      className={`mb-4 overflow-hidden rounded-[var(--radius-lg)] border ${
        isPending
          ? isHead
            ? 'border-[var(--color-warning)] bg-[var(--color-surface-container-lowest)]'
            : 'border-[var(--color-warning)]/50 bg-[var(--color-surface-container-lowest)]'
          : 'border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container-low)] opacity-80'
      }`}
    >
      <div
        className={`flex items-center gap-3 px-4 py-3 ${
          isPending ? 'bg-[var(--color-surface-container)]' : 'bg-[var(--color-surface-container-low)]'
        }`}
      >
        <div
          className="flex items-center justify-center w-8 h-8 rounded-[var(--radius-md)] shrink-0"
          style={{ backgroundColor: `color-mix(in srgb, ${meta.color} 10%, transparent)` }}
        >
          <span className="material-symbols-outlined text-[18px]" style={{ color: meta.color }}>
            {meta.icon}
          </span>
        </div>
        <div className="flex-1 min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-sm font-semibold text-[var(--color-text-primary)] break-all">
              {title}
            </span>
            <span
              className="inline-flex min-w-0 max-w-[min(100%,260px)] items-center gap-1 rounded-[var(--radius-sm)] border border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container-high)] px-1.5 py-0.5 font-[var(--font-mono)] text-[10px] text-[var(--color-text-secondary)]"
              title={t('permission.toolChip', { toolName })}
            >
              <span className="material-symbols-outlined text-[11px] text-[var(--color-text-tertiary)]">
                build
              </span>
              <span className="min-w-0 truncate">{toolName}</span>
            </span>
            {isPending && isHead && (
              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] font-bold uppercase tracking-wider bg-[var(--color-warning)]/15 text-[var(--color-warning)]">
                <span className="w-1.5 h-1.5 rounded-full bg-[var(--color-warning)] animate-pulse-dot" />
                {t('permission.awaitingApproval')}
              </span>
            )}
            {isPending && !isHead && (
              <span className="inline-flex items-center px-2 py-0.5 rounded-full text-[10px] font-bold uppercase tracking-wider bg-[var(--color-surface-container-high)] text-[var(--color-text-secondary)]">
                {t('permission.queued')}
              </span>
            )}
            {!isPending && (
              <span
                className={`inline-flex items-center px-2 py-0.5 rounded-full text-[10px] font-bold uppercase tracking-wider ${
                  queue.resolution === 'approved'
                    ? 'bg-[var(--color-success)]/12 text-[var(--color-success)]'
                    : queue.resolution === 'denied'
                      ? 'bg-[var(--color-error)]/12 text-[var(--color-error)]'
                      : 'bg-[var(--color-surface-container-high)] text-[var(--color-text-tertiary)]'
                }`}
              >
                {queue.resolution ? t(resolutionKey(queue.resolution)) : t('permission.responded')}
              </span>
            )}
            {morePending > 0 && (
              <span className="inline-flex items-center px-2 py-0.5 rounded-full text-[10px] font-medium bg-[var(--color-surface-container-high)] text-[var(--color-text-secondary)]">
                {t('permission.morePending', { count: morePending })}
              </span>
            )}
          </div>
          {requestNote && (
            <p className="mt-0.5 text-xs text-[var(--color-text-secondary)] line-clamp-2">
              {requestNote}
            </p>
          )}
        </div>
        {!isPending && (
          <button
            type="button"
            onClick={() => setDetailsOpen((v) => !v)}
            className="flex shrink-0 items-center gap-1 text-[11px] text-[var(--color-text-accent)] hover:underline"
          >
            <span className="material-symbols-outlined text-[14px]">
              {detailsOpen ? 'expand_less' : 'expand_more'}
            </span>
            {detailsOpen ? t('permission.hideDetails') : t('permission.showDetails')}
          </button>
        )}
      </div>

      {showBody && (
        <div className="border-t border-[var(--color-outline-variant)]/20 px-4 py-3">
          <PermissionPreview
            model={model}
            input={toolInput}
            existing={existing}
            requestPreview={requestPreview}
            presentation={diffPresentation}
            t={t}
          />
        </div>
      )}

      {isPending && isCrossSession && (
        <div className="flex flex-wrap items-center gap-2 border-t border-[var(--color-outline-variant)]/20 bg-[var(--color-surface-container-low)] px-4 py-3">
          <Button
            variant="primary"
            size="sm"
            disabled={submitting}
            onClick={allowOnce}
            icon={<span className="material-symbols-outlined text-[14px]">check</span>}
          >
            {t('permission.option.allowOnce')}
          </Button>
          <Button
            variant="danger"
            size="sm"
            disabled={submitting}
            onClick={deny}
            icon={<span className="material-symbols-outlined text-[14px]">close</span>}
          >
            {t('permission.option.deny')}
          </Button>
          <div className="flex-1" />
          <Button
            variant="ghost"
            size="sm"
            onClick={() => ownerSessionId && focusSession(ownerSessionId)}
            icon={<span className="material-symbols-outlined text-[14px]">arrow_forward</span>}
          >
            {t('permission.switchToSession')}
          </Button>
        </div>
      )}

      {isPending && !isCrossSession && (
        <div className="space-y-1.5 border-t border-[var(--color-outline-variant)]/20 bg-[var(--color-surface-container-low)] px-4 py-3">
          <button
            type="button"
            disabled={submitting}
            onClick={allowOnce}
            className={`${optionCls} border-[var(--color-brand)]/50 bg-[var(--color-brand)]/10 font-semibold text-[var(--color-text-primary)] hover:bg-[var(--color-brand)]/15`}
          >
            {keyBadge('1')}
            <span className="material-symbols-outlined text-[15px] text-[var(--color-brand)]">check</span>
            <span className="flex-1">{t('permission.option.allowOnce')}</span>
            {isHead && (
              <span className="text-[10px] font-normal text-[var(--color-text-tertiary)]">
                {t('plan.continueKey')}
              </span>
            )}
          </button>
          <button
            type="button"
            disabled={submitting}
            onClick={allowSession}
            className={`${optionCls} border-[var(--color-outline-variant)]/40 text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]`}
          >
            {keyBadge('2')}
            <span className="material-symbols-outlined text-[15px] text-[var(--color-text-secondary)]">
              verified
            </span>
            <span className="flex-1">{t('permission.option.allowSession')}</span>
          </button>
          <button
            type="button"
            disabled={submitting}
            onClick={allowProject}
            className={`${optionCls} border-[var(--color-outline-variant)]/40 text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]`}
          >
            {keyBadge('3')}
            <span className="material-symbols-outlined text-[15px] text-[var(--color-text-secondary)]">
              workspace_premium
            </span>
            <span className="flex-1">{t('permission.option.allowProject')}</span>
          </button>
          <div className="flex items-center gap-2 pl-1">
            <label
              htmlFor={`permission-pattern-${requestId}`}
              className="shrink-0 text-[11px] text-[var(--color-text-tertiary)]"
            >
              {t('permission.patternLabel')}
            </label>
            <input
              id={`permission-pattern-${requestId}`}
              value={pattern}
              onChange={(e) => applyPattern(e.target.value, true)}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || e.keyCode === 229) return
                if (e.key === 'Enter') {
                  e.preventDefault()
                  allowProject()
                } else if (e.key === 'Escape') {
                  e.preventDefault()
                  e.currentTarget.blur()
                }
              }}
              spellCheck={false}
              placeholder={patternPlaceholder}
              title={t('permission.patternHint')}
              className="min-w-0 flex-1 rounded-[var(--radius-sm)] border border-[var(--color-outline-variant)]/50 bg-[var(--color-surface)] px-2 py-1 font-[var(--font-mono)] text-[11px] text-[var(--color-text-primary)] placeholder:text-[var(--color-text-tertiary)] focus:border-[var(--color-brand)] focus:outline-none"
            />
            {filePatternChoice && (
              <button
                type="button"
                onClick={() =>
                  applyPattern(filePatternChoice.value, filePatternChoice.value !== basePattern)
                }
                className="shrink-0 rounded-[var(--radius-sm)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--color-text-accent)] hover:bg-[var(--color-surface-hover)]"
              >
                {filePatternChoice.label}
              </button>
            )}
            {canRestoreSuggestion && suggested && (
              <button
                type="button"
                onClick={() => applyPattern(suggested.pattern, false)}
                className="shrink-0 rounded-[var(--radius-sm)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--color-text-accent)] hover:bg-[var(--color-surface-hover)]"
              >
                {t('permission.useSuggestedPattern')}
              </button>
            )}
          </div>
          {shownExtraSuggestions.length > 0 && (
            <div className="flex flex-wrap items-center gap-1 pl-1 text-[10px] text-[var(--color-text-tertiary)]">
              <span>{t('permission.suggestedAlso')}</span>
              {shownExtraSuggestions.map((rule) => (
                <span
                  key={rule.pattern}
                  className="max-w-[240px] truncate rounded bg-[var(--color-surface-container-high)] px-1.5 py-0.5 font-[var(--font-mono)] text-[var(--color-text-secondary)]"
                  title={rule.pattern || t('permission.patternAny')}
                >
                  {rule.pattern || t('permission.patternAny')}
                </span>
              ))}
              {hiddenExtraSuggestions > 0 && <span>+{hiddenExtraSuggestions}</span>}
            </div>
          )}
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={submitting}
              onClick={deny}
              className={`${optionCls} flex-1 border-[var(--color-error)]/40 text-[var(--color-error)] hover:bg-[var(--color-error)]/10`}
            >
              {keyBadge('4')}
              <span className="material-symbols-outlined text-[15px]">close</span>
              <span className="flex-1">
                {feedback.trim() ? t('permission.option.denyWithFeedback') : t('permission.option.deny')}
              </span>
              {isHead && (
                <span className="text-[10px] font-normal text-[var(--color-text-tertiary)]">
                  {t('plan.skipKey')}
                </span>
              )}
            </button>
            {!feedbackOpen && (
              <button
                type="button"
                onClick={() => setFeedbackOpen(true)}
                className="shrink-0 rounded-[var(--radius-md)] px-2 py-1 text-[11px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
              >
                {t('permission.addFeedback')}
              </button>
            )}
          </div>
          {feedbackOpen && (
            <textarea
              ref={feedbackRef}
              value={feedback}
              onChange={(e) => setFeedback(e.target.value)}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || e.keyCode === 229) return
                if (e.key === 'Enter' && !e.shiftKey) {
                  e.preventDefault()
                  deny()
                } else if (e.key === 'Escape') {
                  e.preventDefault()
                  setFeedbackOpen(false)
                }
              }}
              rows={2}
              placeholder={t('permission.feedbackPlaceholder')}
              className="w-full resize-none rounded-[var(--radius-md)] border border-[var(--color-outline-variant)]/50 bg-[var(--color-surface)] px-2.5 py-1.5 text-xs text-[var(--color-text-primary)] placeholder:text-[var(--color-text-tertiary)] focus:border-[var(--color-error)] focus:outline-none"
            />
          )}
          {isHead && (
            <div className="pt-0.5 text-[10px] text-[var(--color-text-tertiary)]">
              {t('permission.keyboardHint')}
            </div>
          )}
        </div>
      )}
    </div>
  )
}
