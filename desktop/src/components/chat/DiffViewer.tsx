// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { memo, useMemo, useState, type KeyboardEvent, type ReactNode } from 'react'
import { diffWordsWithSpace } from 'diff'
import { useTranslation } from '../../i18n'
import {
  computeHunks,
  countTextLines,
  hunkStats,
  normalizeEol,
  type DiffHunk,
  type DiffLine,
  type DiffNotice,
} from '../../lib/diffParse'
import { openFileReference } from '../../lib/fileLinks'
import { formatBytes } from '../../lib/formatBytes'
import { prismLanguageForPath, tokenizeLines, tokenStyle, type SyntaxToken } from './tools/syntaxTokens'
import { ScopedFileLink, useToolLinkScope } from './tools/ToolLinkScope'
import { DiffCountChips, IconCopyButton, PathText, ToolChip } from './tools/ToolPrimitives'
import type { Translator } from './tools/ToolViewProps'

export type DiffStatus = 'applied' | 'failed' | 'preview' | 'dryRun' | 'pending'

type Props = {
  filePath: string
  oldString?: string
  newString?: string
  hunks?: DiffHunk[]
  startLine?: number
  lineNumbers?: boolean
  lineLinks?: boolean
  status?: DiffStatus
  label?: string
  note?: string
  initialLines?: number
}

type Mark = [number, number]

type Row =
  | { type: 'gap'; key: string; count: number | null }
  | { type: 'header'; key: string; text: string }
  | { type: 'notice'; key: string; notice: DiffNotice }
  | {
      type: 'line'
      key: string
      line: DiffLine
      numbered: boolean
      tokens: SyntaxToken[] | null
      marks: Mark[] | null
      newTarget?: number
      oldTarget?: number
    }

const DEFAULT_INITIAL_LINES = 300
const SHOW_MORE_STEP = 2_000
const HARD_LINE_CAP = 20_000
const MAX_LINE_RENDER_CHARS = 4_000
const WORD_DIFF_MAX_CHARS = 400
const WORD_DIFF_MAX_PAIRS = 300
const WORD_DIFF_MAX_CHANGED_RATIO = 0.7
const LINE_LINK_SELECTOR = 'button[data-diff-line]'

function tokenizeSide(lines: DiffLine[], language: string | null): SyntaxToken[][] | null {
  if (!language || lines.length === 0) return null
  return tokenizeLines(lines.map((l) => l.text).join('\n'), language)
}

function wordMarks(oldText: string, newText: string): { oldMarks: Mark[]; newMarks: Mark[] } | null {
  if (!oldText || !newText) return null
  if (oldText.length + newText.length > WORD_DIFF_MAX_CHARS) return null
  const parts = diffWordsWithSpace(oldText, newText)
  const oldMarks: Mark[] = []
  const newMarks: Mark[] = []
  let oldPos = 0
  let newPos = 0
  let oldChanged = 0
  let newChanged = 0
  for (const part of parts) {
    const len = part.value.length
    if (part.added) {
      newMarks.push([newPos, newPos + len])
      newPos += len
      newChanged += len
    } else if (part.removed) {
      oldMarks.push([oldPos, oldPos + len])
      oldPos += len
      oldChanged += len
    } else {
      oldPos += len
      newPos += len
    }
  }
  if (oldChanged / oldText.length > WORD_DIFF_MAX_CHANGED_RATIO && newChanged / newText.length > WORD_DIFF_MAX_CHANGED_RATIO) {
    return null
  }
  return { oldMarks, newMarks }
}

function lineTargets(hunk: DiffHunk): { newSide: Array<number | undefined>; oldSide: Array<number | undefined> } {
  const lines = hunk.lines
  const newSide: Array<number | undefined> = new Array<number | undefined>(lines.length).fill(undefined)
  const oldSide: Array<number | undefined> = new Array<number | undefined>(lines.length).fill(undefined)
  let nextNew: number | undefined
  let nextOld: number | undefined
  for (let i = lines.length - 1; i >= 0; i--) {
    const line = lines[i]!
    if (line.kind === 'note') continue
    if (line.kind !== 'del' && line.newNo !== undefined) nextNew = line.newNo
    if (line.kind !== 'add' && line.oldNo !== undefined) nextOld = line.oldNo
    newSide[i] = nextNew
    oldSide[i] = nextOld
  }
  let prevNew: number | undefined
  let prevOld: number | undefined
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!
    if (line.kind === 'note') continue
    if (line.kind !== 'del' && line.newNo !== undefined) prevNew = line.newNo
    if (line.kind !== 'add' && line.oldNo !== undefined) prevOld = line.oldNo
    if (newSide[i] === undefined) newSide[i] = prevNew ?? Math.max(1, hunk.newStart)
    if (oldSide[i] === undefined) oldSide[i] = prevOld ?? Math.max(1, hunk.oldStart)
  }
  return { newSide, oldSide }
}

function buildRows(hunks: readonly DiffHunk[], language: string | null): Row[] {
  const rows: Row[] = []
  let pairsBudget = WORD_DIFF_MAX_PAIRS
  hunks.forEach((hunk, hunkIdx) => {
    if (hunk.notice) {
      rows.push({ type: 'notice', key: `ntc-${hunkIdx}`, notice: hunk.notice })
      return
    }
    const prev = hunkIdx > 0 ? hunks[hunkIdx - 1] : undefined
    if (hunk.numbered) {
      const gapStart = prev && prev.numbered ? prev.oldStart + prev.oldLines : 1
      const gap = hunk.oldStart - gapStart
      if (gap > 0) rows.push({ type: 'gap', key: `gap-${hunkIdx}`, count: gap })
    } else if (prev && !prev.notice) {
      rows.push({ type: 'gap', key: `gap-${hunkIdx}`, count: null })
    }
    if (hunk.header) rows.push({ type: 'header', key: `hdr-${hunkIdx}`, text: hunk.header })

    const oldSide: DiffLine[] = []
    const newSide: DiffLine[] = []
    const oldIndex = new Map<DiffLine, number>()
    const newIndex = new Map<DiffLine, number>()
    for (const line of hunk.lines) {
      if (line.kind === 'context' || line.kind === 'del') {
        oldIndex.set(line, oldSide.length)
        oldSide.push(line)
      }
      if (line.kind === 'context' || line.kind === 'add') {
        newIndex.set(line, newSide.length)
        newSide.push(line)
      }
    }
    const oldTokens = tokenizeSide(oldSide, language)
    const newTokens = tokenizeSide(newSide, language)

    const marks = new Map<DiffLine, Mark[]>()
    let i = 0
    const lines = hunk.lines
    while (i < lines.length && pairsBudget > 0) {
      if (lines[i]!.kind !== 'del') {
        i++
        continue
      }
      const dels: DiffLine[] = []
      while (i < lines.length && lines[i]!.kind === 'del') dels.push(lines[i++]!)
      const adds: DiffLine[] = []
      while (i < lines.length && lines[i]!.kind === 'add') adds.push(lines[i++]!)
      const pairs = Math.min(dels.length, adds.length)
      for (let p = 0; p < pairs && pairsBudget > 0; p++) {
        pairsBudget--
        const result = wordMarks(dels[p]!.text, adds[p]!.text)
        if (!result) continue
        if (result.oldMarks.length > 0) marks.set(dels[p]!, result.oldMarks)
        if (result.newMarks.length > 0) marks.set(adds[p]!, result.newMarks)
      }
    }

    const targets = hunk.numbered ? lineTargets(hunk) : null
    hunk.lines.forEach((line, lineIdx) => {
      let tokens: SyntaxToken[] | null = null
      if (line.kind === 'del') {
        const idx = oldIndex.get(line)
        tokens = idx !== undefined && oldTokens ? oldTokens[idx] ?? null : null
      } else if (line.kind === 'add' || line.kind === 'context') {
        const idx = newIndex.get(line)
        tokens = idx !== undefined && newTokens ? newTokens[idx] ?? null : null
      }
      rows.push({
        type: 'line',
        key: `l-${hunkIdx}-${lineIdx}`,
        line,
        numbered: hunk.numbered,
        tokens,
        marks: marks.get(line) ?? null,
        newTarget: targets?.newSide[lineIdx],
        oldTarget: targets?.oldSide[lineIdx],
      })
    })
  })
  return rows
}

function renderContent(text: string, tokens: SyntaxToken[] | null, marks: Mark[] | null, markClass: string): ReactNode {
  if (text.length > MAX_LINE_RENDER_CHARS) {
    return `${text.slice(0, MAX_LINE_RENDER_CHARS)}…`
  }
  const source: SyntaxToken[] =
    tokens && tokens.reduce((n, tk) => n + tk.content.length, 0) === text.length
      ? tokens
      : [{ content: text, types: [] }]
  if (!marks || marks.length === 0) {
    if (source.length === 1 && source[0]!.types.length === 0) return text
    return source.map((tk, idx) => (
      <span key={idx} style={tokenStyle(tk.types)}>
        {tk.content}
      </span>
    ))
  }
  const out: ReactNode[] = []
  let offset = 0
  let key = 0
  for (const tk of source) {
    const start = offset
    const end = offset + tk.content.length
    let cursor = start
    const style = tokenStyle(tk.types)
    for (const [ms, me] of marks) {
      if (me <= cursor || ms >= end) continue
      const s = Math.max(ms, cursor)
      const e = Math.min(me, end)
      if (s > cursor) {
        out.push(
          <span key={key++} style={style}>
            {tk.content.slice(cursor - start, s - start)}
          </span>,
        )
      }
      out.push(
        <span key={key++} style={style} className={markClass}>
          {tk.content.slice(s - start, e - start)}
        </span>,
      )
      cursor = e
    }
    if (cursor < end) {
      out.push(
        <span key={key++} style={style}>
          {tk.content.slice(cursor - start)}
        </span>,
      )
    }
    offset = end
  }
  return out
}

function maxLineNumber(hunks: readonly DiffHunk[]): number {
  let max = 0
  for (const hunk of hunks) {
    for (const line of hunk.lines) {
      if (line.oldNo && line.oldNo > max) max = line.oldNo
      if (line.newNo && line.newNo > max) max = line.newNo
    }
  }
  return max
}

const OMITTED_SUBJECT_KEYS = {
  large: 'diff.omitted.large',
  binary: 'diff.omitted.binary',
  unreadable: 'diff.omitted.unreadable',
  file: 'diff.omitted.file',
} as const

function omittedText(notice: Extract<DiffNotice, { kind: 'omitted' }>, t: Translator): string {
  const subjectKind = notice.subject ?? 'large'
  const change = notice.change ?? 'edited'
  if (subjectKind === 'large' && change === 'edited') {
    return notice.oldBytes !== undefined && notice.newBytes !== undefined
      ? t('diff.omittedLargeSizes', { from: formatBytes(notice.oldBytes), to: formatBytes(notice.newBytes) })
      : t('diff.omittedLarge')
  }
  const subject = t(OMITTED_SUBJECT_KEYS[subjectKind])
  if (change === 'created') {
    return notice.newBytes !== undefined
      ? t('diff.omitted.created', { subject, size: formatBytes(notice.newBytes) })
      : t('diff.omitted.createdNoSize', { subject })
  }
  if (change === 'deleted') {
    return notice.oldBytes !== undefined
      ? t('diff.omitted.deleted', { subject, size: formatBytes(notice.oldBytes) })
      : t('diff.omitted.deletedNoSize', { subject })
  }
  return notice.oldBytes !== undefined && notice.newBytes !== undefined
    ? t('diff.omitted.edited', {
        subject,
        from: formatBytes(notice.oldBytes),
        to: formatBytes(notice.newBytes),
      })
    : t('diff.omitted.editedNoSize', { subject })
}

function noticeView(notice: DiffNotice, t: Translator): { icon: string; text: string } {
  switch (notice.kind) {
    case 'omitted':
      return { icon: 'visibility_off', text: omittedText(notice, t) }
    case 'directory':
      return notice.change === 'created'
        ? { icon: 'create_new_folder', text: t('diff.directoryCreated') }
        : { icon: 'folder_delete', text: t('diff.directoryRemoved') }
    case 'truncated':
      return {
        icon: 'content_cut',
        text:
          notice.omittedLines !== undefined && notice.omittedLines > 0
            ? t('diff.truncatedLines', { count: notice.omittedLines.toLocaleString() })
            : t('diff.truncated'),
      }
    case 'binary':
      return { icon: 'draft', text: t('diff.binary') }
  }
}

function moveLineFocus(event: KeyboardEvent<HTMLDivElement>) {
  const key = event.key
  if (key !== 'ArrowDown' && key !== 'ArrowUp' && key !== 'Home' && key !== 'End') return
  const origin = event.target instanceof HTMLElement ? event.target.closest(LINE_LINK_SELECTOR) : null
  if (!origin) return
  const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>(LINE_LINK_SELECTOR))
  const index = buttons.findIndex((button) => button === origin)
  if (index < 0) return
  const nextIndex =
    key === 'Home'
      ? 0
      : key === 'End'
        ? buttons.length - 1
        : key === 'ArrowDown'
          ? Math.min(buttons.length - 1, index + 1)
          : Math.max(0, index - 1)
  event.preventDefault()
  buttons[nextIndex]?.focus()
}

function DiffViewerImpl({
  filePath,
  oldString,
  newString,
  hunks,
  startLine,
  lineNumbers = true,
  lineLinks,
  status,
  label,
  note,
  initialLines = DEFAULT_INITIAL_LINES,
}: Props) {
  const t = useTranslation()
  const scope = useToolLinkScope()
  const [limit, setLimit] = useState(initialLines)
  const language = useMemo(() => prismLanguageForPath(filePath), [filePath])

  const computed = useMemo((): { hunks: DiffHunk[] | null; identical: boolean } => {
    if (hunks) return { hunks, identical: hunks.length === 0 }
    const a = normalizeEol(oldString ?? '')
    const b = normalizeEol(newString ?? '')
    if (a === b) return { hunks: [], identical: true }
    return { hunks: computeHunks(a, b, { startLine }), identical: false }
  }, [hunks, oldString, newString, startLine])

  const effectiveHunks = computed.hunks
  const rows = useMemo(
    () => (effectiveHunks && effectiveHunks.length > 0 ? buildRows(effectiveHunks, language) : []),
    [effectiveHunks, language],
  )
  const stats = useMemo(() => (effectiveHunks ? hunkStats(effectiveHunks) : null), [effectiveHunks])
  const showNumbers = lineNumbers && !!effectiveHunks && effectiveHunks.some((h) => h.numbered)
  const linksEnabled =
    !!filePath && showNumbers && (lineLinks ?? (hunks !== undefined || startLine !== undefined))
  const oldSideOnDisk = status === 'failed' || status === 'preview' || status === 'dryRun' || status === 'pending'
  const jumpLine = useMemo(() => {
    if (!filePath || !(lineLinks ?? (hunks !== undefined || startLine !== undefined))) return undefined
    for (const row of rows) {
      if (row.type !== 'line' || !row.numbered) continue
      if (row.line.kind !== 'add' && row.line.kind !== 'del') continue
      return oldSideOnDisk ? row.oldTarget : row.newTarget
    }
    return undefined
  }, [rows, filePath, lineLinks, hunks, startLine, oldSideOnDisk])
  const gutterWidth = useMemo(() => {
    const digits = String(Math.max(9, effectiveHunks ? maxLineNumber(effectiveHunks) : 0)).length
    return `${digits + 1}ch`
  }, [effectiveHunks])

  const lineRowCount = useMemo(() => rows.reduce((n, r) => n + (r.type === 'line' ? 1 : 0), 0), [rows])
  const cappedLimit = Math.min(limit, HARD_LINE_CAP)
  const visibleRows = useMemo(() => {
    if (lineRowCount <= cappedLimit) return rows
    const out: Row[] = []
    let seen = 0
    for (const row of rows) {
      if (row.type === 'line') {
        if (seen >= cappedLimit) break
        seen++
      }
      out.push(row)
    }
    return out
  }, [rows, lineRowCount, cappedLimit])
  const hiddenLines = Math.max(0, lineRowCount - cappedLimit)
  const firstLinkKey = useMemo(() => {
    if (!linksEnabled) return null
    for (const row of visibleRows) {
      if (row.type === 'line' && row.numbered && (oldSideOnDisk ? row.oldTarget : row.newTarget) !== undefined) {
        return row.key
      }
    }
    return null
  }, [visibleRows, linksEnabled, oldSideOnDisk])

  const openLine = (line: number) => {
    void openFileReference({ path: filePath, line }, scope.workDir, { baseDir: scope.cwd })
  }

  const statusChip =
    status === 'failed' ? (
      <ToolChip tone="error">{t('tool.status.notApplied')}</ToolChip>
    ) : status === 'preview' || status === 'dryRun' ? (
      <>
        <ToolChip tone="info">{status === 'dryRun' ? t('tool.status.dryRun') : t('tool.status.preview')}</ToolChip>
        <ToolChip tone="outline">{t('tool.status.notApplied')}</ToolChip>
      </>
    ) : status === 'pending' ? (
      <ToolChip tone="accent" pulse>
        {t('tool.status.running')}
      </ToolChip>
    ) : null

  return (
    <div
      className={`min-w-0 overflow-hidden rounded-[var(--radius-lg)] border bg-[var(--color-surface-container-low)] ${
        status === 'failed' ? 'border-[var(--color-error)]/35' : 'border-[var(--color-outline-variant)]/50'
      }`}
    >
      <div className="flex min-w-0 items-center gap-2 border-b border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container)] px-3 py-1.5">
        <span className="material-symbols-outlined shrink-0 text-[13px] text-[var(--color-outline)]">difference</span>
        <span className="flex min-w-0 flex-1 items-center gap-2">
          {filePath ? (
            <ScopedFileLink
              fileRef={{ path: filePath, line: jumpLine }}
              className="flex min-w-0 text-[11px]"
              title={filePath}
            >
              <PathText path={filePath} className="text-[11px]" />
            </ScopedFileLink>
          ) : null}
          {label && <ToolChip tone="outline">{label}</ToolChip>}
          {statusChip}
        </span>
        {stats && status !== 'failed' && <DiffCountChips additions={stats.additions} deletions={stats.deletions} />}
        {filePath && <IconCopyButton text={filePath} label={t('diff.copyPath')} />}
      </div>
      {note && (
        <div className="border-b border-[var(--color-outline-variant)]/30 bg-[var(--color-surface-container-low)] px-3 py-1 text-[10.5px] text-[var(--color-text-tertiary)]">
          {note}
        </div>
      )}
      {computed.identical ? (
        <div className="px-3 py-2 text-[11px] text-[var(--color-text-tertiary)]">{t('diff.noChanges')}</div>
      ) : !effectiveHunks ? (
        <div className="space-y-0.5 px-3 py-2 text-[11px] text-[var(--color-text-tertiary)]">
          <div>{t('diff.tooLarge')}</div>
          <div className="font-[var(--font-mono)] text-[10.5px]">
            {countTextLines(oldString ?? '')} → {countTextLines(newString ?? '')}
          </div>
        </div>
      ) : (
        <div
          className="max-h-[420px] overflow-auto bg-[var(--color-code-bg)] font-[var(--font-mono)] text-[12px] leading-[1.45]"
          onKeyDown={linksEnabled ? moveLineFocus : undefined}
        >
          <div className="w-max min-w-full py-0.5">
            {visibleRows.map((row) => {
              if (row.type === 'gap') {
                return (
                  <div
                    key={row.key}
                    className="flex items-center gap-2 bg-[var(--color-diff-title-bg)] px-3 py-0.5 text-[10.5px] text-[var(--color-diff-title-color)]"
                  >
                    <span className="material-symbols-outlined text-[12px]">unfold_more</span>
                    <span>{row.count !== null ? t('diff.unchangedLines', { count: row.count }) : '⋯'}</span>
                  </div>
                )
              }
              if (row.type === 'header') {
                return (
                  <div
                    key={row.key}
                    className="truncate bg-[var(--color-diff-title-bg)] px-3 py-0.5 text-[10.5px] text-[var(--color-diff-title-color)]"
                    title={row.text}
                  >
                    {row.text}
                  </div>
                )
              }
              if (row.type === 'notice') {
                const view = noticeView(row.notice, t)
                return (
                  <div
                    key={row.key}
                    role="note"
                    className="flex items-center gap-2 bg-[var(--color-diff-title-bg)] px-3 py-1 font-[var(--font-body)] text-[11px] text-[var(--color-diff-title-color)]"
                  >
                    <span className="material-symbols-outlined shrink-0 text-[13px]">{view.icon}</span>
                    <span>{view.text}</span>
                  </div>
                )
              }
              const { line } = row
              if (line.kind === 'note') {
                return (
                  <div key={row.key} className="px-3 text-[10.5px] italic text-[var(--color-text-tertiary)]">
                    {line.text}
                  </div>
                )
              }
              const isAdd = line.kind === 'add'
              const isDel = line.kind === 'del'
              const rowBg = isAdd
                ? 'bg-[var(--color-diff-added-bg)]'
                : isDel
                  ? 'bg-[var(--color-diff-removed-bg)]'
                  : ''
              const gutterBg = isAdd
                ? 'bg-[var(--color-diff-added-gutter)] text-[var(--color-diff-added-text)]'
                : isDel
                  ? 'bg-[var(--color-diff-removed-gutter)] text-[var(--color-diff-removed-text)]'
                  : 'text-[var(--color-text-tertiary)]'
              const markClass = isAdd
                ? 'rounded-[2px] bg-[var(--color-diff-added-word)]'
                : 'rounded-[2px] bg-[var(--color-diff-removed-word)]'
              const oldNumber = row.numbered && !isAdd ? line.oldNo : undefined
              const newNumber = row.numbered && !isDel ? line.newNo : undefined
              const target = linksEnabled && row.numbered ? (oldSideOnDisk ? row.oldTarget : row.newTarget) : undefined
              const linkSide =
                target === undefined
                  ? null
                  : oldSideOnDisk
                    ? oldNumber !== undefined
                      ? 'old'
                      : 'new'
                    : newNumber !== undefined
                      ? 'new'
                      : 'old'
              const gutterCell = (side: 'old' | 'new', value: number | undefined) => {
                if (target !== undefined && linkSide === side && value !== undefined) {
                  const title = t('diff.openLine', { path: filePath, line: target })
                  return (
                    <button
                      type="button"
                      data-diff-line=""
                      tabIndex={row.key === firstLinkKey ? 0 : -1}
                      onClick={(event) => {
                        event.stopPropagation()
                        openLine(target)
                      }}
                      title={title}
                      aria-label={title}
                      className={`shrink-0 cursor-pointer select-none px-1.5 text-right text-[11px] hover:underline focus-visible:outline focus-visible:outline-1 focus-visible:-outline-offset-1 focus-visible:outline-[var(--color-primary)] ${gutterBg}`}
                      style={{ width: gutterWidth }}
                    >
                      {value}
                    </button>
                  )
                }
                return (
                  <span
                    className={`shrink-0 select-none px-1.5 text-right text-[11px] ${gutterBg}`}
                    style={{ width: gutterWidth }}
                  >
                    {value ?? ''}
                  </span>
                )
              }
              return (
                <div key={row.key} className={`flex ${rowBg}`}>
                  {showNumbers && (
                    <>
                      {gutterCell('old', oldNumber)}
                      {gutterCell('new', newNumber)}
                    </>
                  )}
                  <span className={`w-5 shrink-0 select-none text-center ${gutterBg}`}>
                    {isAdd ? '+' : isDel ? '−' : ' '}
                  </span>
                  <span className="whitespace-pre pr-4 text-[var(--color-code-fg)]">
                    {line.text.length === 0 ? '\u00a0' : renderContent(line.text, row.tokens, row.marks, markClass)}
                  </span>
                </div>
              )
            })}
          </div>
          {hiddenLines > 0 && limit < HARD_LINE_CAP && (
            <button
              type="button"
              onClick={() => setLimit((v) => v + SHOW_MORE_STEP)}
              className="sticky left-0 w-full border-t border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container)] px-3 py-1.5 text-left text-[11px] text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--color-surface-container-high)] hover:text-[var(--color-text-primary)]"
            >
              {t('diff.showMoreLines', { count: hiddenLines.toLocaleString() })}
            </button>
          )}
        </div>
      )}
    </div>
  )
}

export const DiffViewer = memo(
  DiffViewerImpl,
  (prev, next) =>
    prev.filePath === next.filePath &&
    prev.oldString === next.oldString &&
    prev.newString === next.newString &&
    prev.hunks === next.hunks &&
    prev.startLine === next.startLine &&
    prev.lineNumbers === next.lineNumbers &&
    prev.lineLinks === next.lineLinks &&
    prev.status === next.status &&
    prev.label === next.label &&
    prev.note === next.note &&
    prev.initialLines === next.initialLines,
)
