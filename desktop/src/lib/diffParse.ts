// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { structuredPatch } from 'diff'

export type DiffLineKind = 'context' | 'add' | 'del' | 'note'

export type DiffLine = {
  kind: DiffLineKind
  text: string
  oldNo?: number
  newNo?: number
}

export type DiffOmittedSubject = 'large' | 'binary' | 'unreadable' | 'file'

export type DiffOmittedChange = 'edited' | 'created' | 'deleted'

export type DirectoryChange = 'created' | 'removed'

export type DiffNotice =
  | {
      kind: 'omitted'
      subject?: DiffOmittedSubject
      change?: DiffOmittedChange
      oldBytes?: number
      newBytes?: number
    }
  | { kind: 'truncated'; omittedLines?: number }
  | { kind: 'binary' }
  | { kind: 'directory'; change: DirectoryChange }

export type DiffHunk = {
  oldStart: number
  oldLines: number
  newStart: number
  newLines: number
  header: string
  numbered: boolean
  lines: DiffLine[]
  notice?: DiffNotice
}

export type DiffFileStatus = 'modified' | 'added' | 'deleted' | 'renamed' | 'copied'

export type DiffFile = {
  oldPath: string
  newPath: string
  path: string
  status: DiffFileStatus
  hunks: DiffHunk[]
  additions: number
  deletions: number
  binary: boolean
  fragment?: string
}

export type EditReportFile = {
  verb: string
  path: string
  oldPath?: string
  additions?: number
  deletions?: number
  lineCount?: number
  matches?: number
  status?: DiffFileStatus
  unchanged?: boolean
  diffs: DiffFile[]
  notes: string[]
}

export type GlobEditSummary = {
  kind: 'preview' | 'applied'
  total: number
  files: number
  scanned?: number
  skipped?: number
}

export type EditPreviewKind = 'preview' | 'dryRun'

export type EditReport = {
  files: EditReportFile[]
  notes: string[]
  diagnostics: string[]
  extra: string[]
  mtimes: number[]
  glob?: GlobEditSummary
  confirmToken?: string
  preview?: EditPreviewKind
  headline?: string
  omittedDiffFiles?: number
  hasDiff: boolean
  hasRenderableDiff: boolean
}

export type GitHunkJson = {
  file?: unknown
  header?: unknown
  lines?: unknown
}

const HUNK_HEADER_RE = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@ ?(.*)$/
const OMITTED_EDIT_RE =
  /^@@ (large file|binary file|unreadable file|file) edit omitted\b[^@]*?(?:\((\d+) -> (\d+) bytes\))?\s*@@\s*$/i
const OMITTED_CONTENT_RE =
  /^@@ (large file|binary file|unreadable file|file) (created|deleted); content omitted from preview(?: \((\d+) bytes\))?\s*@@\s*$/i
const DIRECTORY_HUNK_RE = /^@@ directory (created|removed) @@\s*$/i
const DIRECTORY_DIFF_RE = /^@@ directory (created|removed) @@\s*$/im
const TRUNCATED_MARKER_RE = /^\.\.\. \(diff truncated\)\s*$/
const FENCE_RE = /^\s{0,3}(`{3,}|~{3,})\s*([\w+-]*)[^`]*$/
const MTIME_RE = /\s*\[mtime_ms:\s*(\d+)\]\s*/g
const MTIME_LINE_RE = /^\s*\[mtime_ms:\s*(\d+)\]/
const VERB_COUNTS_RE =
  /^((?:Would|Will) [a-z]+|[A-Z][a-z]+(?:ed|ote)) (.+?) \(\+(\d+) -(\d+)\)\.?$/
const VERB_ADDED_RE = /^(Created) (.+?) \(\+(\d+)\)\.?$/
const VERB_LINES_RE = /^((?:Would|Will) [a-z]+|Created|Wrote|Overwrote) (.+?) \((\d+) lines?\)\.?$/
const NOTEBOOK_EDIT_RE = /^Edited (.+?\.ipynb): (.+) \(\+(\d+) -(\d+)\)$/i
const UNCHANGED_RE = /^Unchanged (.+?) \(it already has exactly this content; nothing was written\)$/
const DELETED_PATH_RE = /^Deleted (\S+)$/
const PATCH_SUMMARY_RE = /^([MADRC]) (\S+)(?: -> (\S+))?(?: \(\+(\d+)(?: -(\d+))?\))?$/
const PATCH_SUMMARY_SPACED_RE = /^([MAR]) (.+?)(?: -> (.+?))? \(\+(\d+)(?: -(\d+))?\)$/
const BARE_COUNTS_RE = /^(.+?) \(\+(\d+) -(\d+)\)$/
const GLOB_FILE_RE =
  /^(.+?): (\d+) (?:matches|match|replacements?|occurrences?)(?: \(\+(\d+) -(\d+)\))?$/
const GLOB_PREVIEW_RE =
  /^Preview: (\d+) match(?:es)? in (\d+) files?(?: \(scanned (\d+) files?(?:, (\d+) skipped)?\))?/i
const GLOB_APPLIED_RE = /^Applied: (\d+) replacements? in (\d+) files?/i
const DRY_RUN_HEAD_RE = /^Preview \(dry run; no files were written\):\s*(.*)$/i
const REFACTOR_PREVIEW_RE = /^Preview: (rename .+?); nothing was written$/i
const RENAME_HEAD_RE = /^Renamed (`.+)$/
const CONFIRM_RE = /^confirm_token:\s*(\S+)/i
const LEGACY_EDITED_RE = /^Edited (.+?): (replaced \d+ occurrence.*)$/
const LEGACY_APPENDED_RE = /^Appended to (.+?):$/
const NOTE_RE = /^Note:\s*(.*)$/
const NOTE_DRY_RUN_RE = /^dry run; no files were written\.?$/i
const NOTE_APPLY_HINT_RE = /^run again with mode=apply to write these changes\.?$/i
const NOTE_DIFF_TRUNCATED_RE = /^diff truncated \((\d+) more changed line\(s\) not shown\)$/i
const NOTE_DIFFS_OMITTED_RE = /^diffs for (\d+) more file\(s\) were omitted\b/i
const DIAGNOSTICS_RE = /^Post-edit diagnostics:?\s*(.*)$/i
const DIAGNOSTICS_FOOTER_RE = /^Fix these before continuing\b/i
const PATCH_INPUT_KEYS = ['patch', 'input', 'diff'] as const
const MAX_COMPUTE_CHARS = 1_500_000

export function normalizeEol(text: string): string {
  return text.includes('\r') ? text.replace(/\r\n?/g, '\n') : text
}

export function countTextLines(text: string): number {
  if (!text) return 0
  let n = 0
  for (let i = 0; i < text.length; i++) {
    if (text.charCodeAt(i) === 10) n++
  }
  return text.endsWith('\n') ? n : n + 1
}

export function normalizePathKey(path: string): string {
  return path
    .trim()
    .replace(/\\/g, '/')
    .replace(/^\.\//, '')
    .toLowerCase()
}

function cleanDiffPath(raw: string): string {
  let p = raw.trim()
  const tab = p.indexOf('\t')
  if (tab >= 0) p = p.slice(0, tab)
  if (p.length >= 2 && p.startsWith('"') && p.endsWith('"')) p = p.slice(1, -1)
  if (p === '/dev/null') return ''
  if (/^[ab]\//.test(p)) p = p.slice(2)
  return p
}

function emptyFile(): DiffFile {
  return {
    oldPath: '',
    newPath: '',
    path: '',
    status: 'modified',
    hunks: [],
    additions: 0,
    deletions: 0,
    binary: false,
  }
}

function omittedSubject(label: string): DiffOmittedSubject {
  switch (label.toLowerCase()) {
    case 'large file':
      return 'large'
    case 'binary file':
      return 'binary'
    case 'unreadable file':
      return 'unreadable'
    default:
      return 'file'
  }
}

function byteCount(raw: string | undefined): number | undefined {
  if (raw === undefined) return undefined
  const value = Number(raw)
  return Number.isFinite(value) ? value : undefined
}

function placeholderNotice(line: string): DiffNotice | null {
  if (!line.startsWith('@@ ')) return null
  const edited = OMITTED_EDIT_RE.exec(line)
  if (edited) {
    return {
      kind: 'omitted',
      subject: omittedSubject(edited[1] ?? ''),
      change: 'edited',
      oldBytes: byteCount(edited[2]),
      newBytes: byteCount(edited[3]),
    }
  }
  const content = OMITTED_CONTENT_RE.exec(line)
  if (content) {
    const created = (content[2] ?? '').toLowerCase() === 'created'
    const bytes = byteCount(content[3])
    return {
      kind: 'omitted',
      subject: omittedSubject(content[1] ?? ''),
      change: created ? 'created' : 'deleted',
      oldBytes: created ? undefined : bytes,
      newBytes: created ? bytes : undefined,
    }
  }
  const directory = DIRECTORY_HUNK_RE.exec(line)
  if (directory) {
    return {
      kind: 'directory',
      change: (directory[1] ?? '').toLowerCase() === 'created' ? 'created' : 'removed',
    }
  }
  return null
}

export function directoryChangeOfDiff(diff: string | null | undefined): DirectoryChange | null {
  if (!diff) return null
  const match = DIRECTORY_DIFF_RE.exec(diff)
  if (!match) return null
  return (match[1] ?? '').toLowerCase() === 'created' ? 'created' : 'removed'
}

function noticeHunk(notice: DiffNotice): DiffHunk {
  return {
    oldStart: 0,
    oldLines: 0,
    newStart: 0,
    newLines: 0,
    header: '',
    numbered: false,
    lines: [],
    notice,
  }
}

function finalizeFiles(files: DiffFile[]): DiffFile[] {
  for (const file of files) {
    if (file.status === 'modified' && file.oldPath && file.newPath && file.oldPath !== file.newPath) {
      file.status = 'renamed'
    }
    file.path = file.status === 'deleted' ? file.oldPath || file.newPath : file.newPath || file.oldPath
    if (file.binary && file.hunks.length === 0) {
      file.hunks.push(noticeHunk({ kind: 'binary' }))
    }
  }
  return files.filter(
    (f) => f.hunks.length > 0 || f.path || f.binary || f.status !== 'modified',
  )
}

export function hasRenderableHunks(hunks: readonly DiffHunk[]): boolean {
  return hunks.some((h) => h.lines.length > 0)
}

export function patchTextFromInput(input: unknown): string {
  if (!input || typeof input !== 'object') return ''
  const obj = input as Record<string, unknown>
  for (const key of PATCH_INPUT_KEYS) {
    const value = obj[key]
    if (typeof value === 'string' && value.length > 0) return value
  }
  return ''
}

function looksLikeHunkLine(line: string): boolean {
  const c = line.charAt(0)
  return c === ' ' || c === '+' || c === '-' || c === '\\'
}

export function parseUnifiedDiff(input: string): DiffFile[] {
  if (!input) return []
  const lines = normalizeEol(input).split('\n')
  const files: DiffFile[] = []
  let file: DiffFile | null = null
  let hunk: DiffHunk | null = null
  let minusSeen = false
  let plusSeen = false
  let oldRemaining = 0
  let newRemaining = 0
  let oldNo = 0
  let newNo = 0

  const startFile = (): DiffFile => {
    const created = emptyFile()
    files.push(created)
    file = created
    hunk = null
    minusSeen = false
    plusSeen = false
    return created
  }

  for (let idx = 0; idx < lines.length; idx++) {
    const line = lines[idx]!
    const current = file as DiffFile | null
    const activeHunk = hunk as DiffHunk | null
    if (activeHunk && current) {
      const strict = oldRemaining > 0 || newRemaining > 0
      const next = lines[idx + 1] ?? ''
      const isNewHeader =
        line.startsWith('diff --git ') ||
        line.startsWith('@@ ') ||
        line.startsWith('Index: ') ||
        (line.startsWith('--- ') && next.startsWith('+++ ') && !strict)
      const beforeTruncation = line === '' && TRUNCATED_MARKER_RE.test(next)
      if (
        !isNewHeader &&
        !beforeTruncation &&
        (strict ? looksLikeHunkLine(line) || line === '' : looksLikeHunkLine(line))
      ) {
        const c = line.charAt(0)
        if (c === '\\') {
          activeHunk.lines.push({ kind: 'note', text: line.slice(1).trim() })
          continue
        }
        if (c === '+') {
          activeHunk.lines.push({ kind: 'add', text: line.slice(1), newNo })
          newNo++
          newRemaining--
          current.additions++
          continue
        }
        if (c === '-') {
          activeHunk.lines.push({ kind: 'del', text: line.slice(1), oldNo })
          oldNo++
          oldRemaining--
          current.deletions++
          continue
        }
        if (line === '' && idx === lines.length - 1) continue
        activeHunk.lines.push({ kind: 'context', text: line.slice(1), oldNo, newNo })
        oldNo++
        newNo++
        oldRemaining--
        newRemaining--
        continue
      }
      hunk = null
    }

    if (line.startsWith('diff --git ')) {
      const created = startFile()
      const m = /^diff --git "?a\/(.+?)"? "?b\/(.+?)"?$/.exec(line)
      if (m) {
        created.oldPath = m[1] ?? ''
        created.newPath = m[2] ?? ''
      }
      continue
    }
    const hunkHeader = HUNK_HEADER_RE.exec(line)
    if (hunkHeader) {
      const target = current ?? startFile()
      const oldStart = Number(hunkHeader[1])
      const oldLines = hunkHeader[2] === undefined ? 1 : Number(hunkHeader[2])
      const newStart = Number(hunkHeader[3])
      const newLines = hunkHeader[4] === undefined ? 1 : Number(hunkHeader[4])
      const created: DiffHunk = {
        oldStart,
        oldLines,
        newStart,
        newLines,
        header: (hunkHeader[5] ?? '').trim(),
        numbered: true,
        lines: [],
      }
      target.hunks.push(created)
      hunk = created
      oldRemaining = oldLines
      newRemaining = newLines
      oldNo = oldStart
      newNo = newStart
      continue
    }
    const placeholder = placeholderNotice(line)
    if (placeholder) {
      const target = current ?? startFile()
      target.hunks.push(noticeHunk(placeholder))
      hunk = null
      continue
    }
    if (TRUNCATED_MARKER_RE.test(line)) {
      if (current) current.hunks.push(noticeHunk({ kind: 'truncated' }))
      hunk = null
      continue
    }
    if (line.startsWith('--- ')) {
      const target =
        current && current.hunks.length === 0 && !minusSeen ? current : startFile()
      const p = cleanDiffPath(line.slice(4))
      if (p) target.oldPath = p
      else target.status = 'added'
      minusSeen = true
      continue
    }
    if (line.startsWith('+++ ')) {
      const target = current && minusSeen && !plusSeen && current.hunks.length === 0 ? current : startFile()
      const p = cleanDiffPath(line.slice(4))
      if (p) target.newPath = p
      else target.status = 'deleted'
      plusSeen = true
      continue
    }
    if (!current) continue
    if (line.startsWith('new file mode')) {
      current.status = 'added'
    } else if (line.startsWith('deleted file mode')) {
      current.status = 'deleted'
    } else if (line.startsWith('rename from ')) {
      current.oldPath = line.slice('rename from '.length).trim()
      current.status = 'renamed'
    } else if (line.startsWith('rename to ')) {
      current.newPath = line.slice('rename to '.length).trim()
      current.status = 'renamed'
    } else if (line.startsWith('copy from ')) {
      current.oldPath = line.slice('copy from '.length).trim()
      current.status = 'copied'
    } else if (line.startsWith('copy to ')) {
      current.newPath = line.slice('copy to '.length).trim()
      current.status = 'copied'
    } else if (/^Binary files .* differ$/.test(line) || line.startsWith('GIT binary patch')) {
      current.binary = true
    }
  }
  return finalizeFiles(files)
}

export function isPatchEnvelope(text: string): boolean {
  return /^\s*\*\*\* (?:Begin Patch|Update File:|Add File:|Delete File:)/m.test(text)
}

export function parsePatchEnvelope(input: string): DiffFile[] {
  const lines = normalizeEol(input).split('\n')
  const files: DiffFile[] = []
  let file: DiffFile | null = null
  let hunk: DiffHunk | null = null

  const ensureHunk = (target: DiffFile, header = ''): DiffHunk => {
    const created: DiffHunk = {
      oldStart: 0,
      oldLines: 0,
      newStart: 0,
      newLines: 0,
      header,
      numbered: false,
      lines: [],
    }
    target.hunks.push(created)
    hunk = created
    return created
  }

  for (const line of lines) {
    const update = /^\*\*\* Update File:\s*(.+)$/.exec(line)
    if (update) {
      file = { ...emptyFile(), oldPath: update[1]!.trim(), newPath: update[1]!.trim() }
      files.push(file)
      hunk = null
      continue
    }
    const add = /^\*\*\* Add File:\s*(.+)$/.exec(line)
    if (add) {
      file = { ...emptyFile(), newPath: add[1]!.trim(), status: 'added' }
      files.push(file)
      hunk = null
      continue
    }
    const del = /^\*\*\* Delete File:\s*(.+)$/.exec(line)
    if (del) {
      file = { ...emptyFile(), oldPath: del[1]!.trim(), status: 'deleted' }
      files.push(file)
      hunk = null
      continue
    }
    const move = /^\*\*\* Move to:\s*(.+)$/.exec(line)
    if (move && file) {
      file.newPath = move[1]!.trim()
      file.status = 'renamed'
      continue
    }
    if (line.startsWith('***')) continue
    if (!file) continue
    const target: DiffFile = file
    if (line.startsWith('@@')) {
      ensureHunk(target, line.replace(/^@@+\s?/, '').replace(/\s?@@+$/, '').trim())
      continue
    }
    const c = line.charAt(0)
    if (c !== ' ' && c !== '+' && c !== '-') continue
    const current: DiffHunk = (hunk as DiffHunk | null) ?? ensureHunk(target)
    if (c === '+') {
      current.lines.push({ kind: 'add', text: line.slice(1) })
      current.newLines++
      target.additions++
    } else if (c === '-') {
      current.lines.push({ kind: 'del', text: line.slice(1) })
      current.oldLines++
      target.deletions++
    } else {
      current.lines.push({ kind: 'context', text: line.slice(1) })
      current.oldLines++
      current.newLines++
    }
  }
  return finalizeFiles(files)
}

export function parsePatchText(text: string): DiffFile[] {
  if (!text) return []
  return isPatchEnvelope(text) ? parsePatchEnvelope(text) : parseUnifiedDiff(text)
}

function looksLikeDiffBody(body: string): boolean {
  return /^@@ -\d/m.test(body) || /^--- \S/m.test(body) || /^diff --git /m.test(body)
}

export function insertionHunk(text: string, kind: 'add' | 'del' = 'add'): DiffHunk {
  const body = normalizeEol(text).replace(/\n$/, '')
  const lines: DiffLine[] = body.split('\n').map((t) => ({ kind, text: t }))
  return {
    oldStart: 0,
    oldLines: kind === 'del' ? lines.length : 0,
    newStart: 0,
    newLines: kind === 'add' ? lines.length : 0,
    header: '',
    numbered: false,
    lines,
  }
}

export function hunkStats(hunks: readonly DiffHunk[]): { additions: number; deletions: number } {
  let additions = 0
  let deletions = 0
  for (const h of hunks) {
    for (const l of h.lines) {
      if (l.kind === 'add') additions++
      else if (l.kind === 'del') deletions++
    }
  }
  return { additions, deletions }
}

export function diffFilesStats(files: readonly DiffFile[]): { additions: number; deletions: number } {
  let additions = 0
  let deletions = 0
  for (const f of files) {
    additions += f.additions
    deletions += f.deletions
  }
  return { additions, deletions }
}

export function computeHunks(
  oldText: string,
  newText: string,
  options: { context?: number; startLine?: number; timeoutMs?: number } = {},
): DiffHunk[] | null {
  let a = normalizeEol(oldText)
  let b = normalizeEol(newText)
  if (a === b) return []
  if (a.length + b.length > MAX_COMPUTE_CHARS) return null
  if (a && b && !a.endsWith('\n') && !b.endsWith('\n')) {
    a += '\n'
    b += '\n'
  } else if (!a && b && !b.endsWith('\n')) {
    b += '\n'
  } else if (!b && a && !a.endsWith('\n')) {
    a += '\n'
  }
  const offset = Math.max(0, (options.startLine ?? 1) - 1)
  const patch = structuredPatch('a', 'b', a, b, undefined, undefined, {
    context: options.context ?? 3,
    timeout: options.timeoutMs ?? 150,
  })
  if (!patch) return null
  return patch.hunks.map((h) => {
    let oldNo = h.oldStart + offset
    let newNo = h.newStart + offset
    const lines: DiffLine[] = []
    for (const raw of h.lines) {
      const c = raw.charAt(0)
      const text = raw.slice(1)
      if (c === '+') {
        lines.push({ kind: 'add', text, newNo })
        newNo++
      } else if (c === '-') {
        lines.push({ kind: 'del', text, oldNo })
        oldNo++
      } else if (c === '\\') {
        lines.push({ kind: 'note', text: text.trim() })
      } else {
        lines.push({ kind: 'context', text, oldNo, newNo })
        oldNo++
        newNo++
      }
    }
    return {
      oldStart: h.oldStart + offset,
      oldLines: h.oldLines,
      newStart: h.newStart + offset,
      newLines: h.newLines,
      header: '',
      numbered: true,
      lines,
    }
  })
}

export function diffFilesFromGitHunks(raw: readonly GitHunkJson[]): DiffFile[] {
  const byPath = new Map<string, DiffFile>()
  const order: DiffFile[] = []
  for (const entry of raw) {
    const path = typeof entry.file === 'string' ? entry.file : ''
    const header = typeof entry.header === 'string' ? entry.header : ''
    const rawLines = Array.isArray(entry.lines) ? entry.lines : []
    let file = byPath.get(path)
    if (!file) {
      file = { ...emptyFile(), oldPath: path, newPath: path, path }
      byPath.set(path, file)
      order.push(file)
    }
    const m = HUNK_HEADER_RE.exec(header)
    if (!m) {
      for (const item of rawLines) {
        const text = item && typeof item === 'object' ? (item as { text?: unknown }).text : undefined
        if (typeof text !== 'string') continue
        if (text.startsWith('new file mode')) file.status = 'added'
        else if (text.startsWith('deleted file mode')) file.status = 'deleted'
        else if (text.startsWith('rename from ')) {
          file.oldPath = text.slice('rename from '.length).trim()
          file.status = 'renamed'
        } else if (text.startsWith('rename to ')) {
          file.newPath = text.slice('rename to '.length).trim()
          file.status = 'renamed'
        } else if (/^Binary files .* differ$/.test(text)) file.binary = true
      }
      continue
    }
    let oldNo = Number(m[1])
    let newNo = Number(m[3])
    const hunk: DiffHunk = {
      oldStart: oldNo,
      oldLines: m[2] === undefined ? 1 : Number(m[2]),
      newStart: newNo,
      newLines: m[4] === undefined ? 1 : Number(m[4]),
      header: (m[5] ?? '').trim(),
      numbered: true,
      lines: [],
    }
    for (const item of rawLines) {
      if (!item || typeof item !== 'object') continue
      const text = (item as { text?: unknown }).text
      const type = (item as { type?: unknown }).type
      if (typeof text !== 'string') continue
      if (text.startsWith('\\')) {
        hunk.lines.push({ kind: 'note', text: text.slice(1).trim() })
      } else if (type === 'add' || text.startsWith('+')) {
        hunk.lines.push({ kind: 'add', text: text.slice(1), newNo })
        newNo++
        file.additions++
      } else if (type === 'delete' || text.startsWith('-')) {
        hunk.lines.push({ kind: 'del', text: text.slice(1), oldNo })
        oldNo++
        file.deletions++
      } else {
        hunk.lines.push({ kind: 'context', text: text.slice(1), oldNo, newNo })
        oldNo++
        newNo++
      }
    }
    file.hunks.push(hunk)
  }
  return finalizeFiles(order)
}

export function pathsMatch(a: string, b: string): boolean {
  if (!a || !b) return false
  const ka = normalizePathKey(a)
  const kb = normalizePathKey(b)
  return ka === kb || ka.endsWith(`/${kb}`) || kb.endsWith(`/${ka}`)
}

function findReportFileExact(files: EditReportFile[], path: string): EditReportFile | undefined {
  if (!path) return undefined
  const key = normalizePathKey(path)
  return files.find(
    (f) => normalizePathKey(f.path) === key || (f.oldPath ? normalizePathKey(f.oldPath) === key : false),
  )
}

function findReportFile(files: EditReportFile[], path: string): EditReportFile | undefined {
  if (!path) return undefined
  return (
    findReportFileExact(files, path) ??
    files.find((f) => pathsMatch(f.path, path) || (f.oldPath ? pathsMatch(f.oldPath, path) : false))
  )
}

function statusFromLetter(letter: string): DiffFileStatus {
  switch (letter) {
    case 'A':
      return 'added'
    case 'D':
      return 'deleted'
    case 'R':
      return 'renamed'
    case 'C':
      return 'copied'
    default:
      return 'modified'
  }
}

export function parseEditReport(input: string): EditReport {
  const report: EditReport = {
    files: [],
    notes: [],
    diagnostics: [],
    extra: [],
    mtimes: [],
    hasDiff: false,
    hasRenderableDiff: false,
  }
  if (!input) return report
  const lines = normalizeEol(input).split('\n')
  let current: EditReportFile | null = null
  let inDiagnostics = false
  let bareRows = false
  let summaryFirst = false
  let rowsSinceFence = 0

  const openFile = (entry: EditReportFile): EditReportFile => {
    const existing = findReportFileExact(report.files, entry.path)
    if (existing && existing.diffs.length === 0 && existing.verb === entry.verb) {
      Object.assign(existing, { ...entry, diffs: existing.diffs, notes: existing.notes })
      current = existing
      return existing
    }
    report.files.push(entry)
    current = entry
    rowsSinceFence++
    if (rowsSinceFence > 1) summaryFirst = true
    return entry
  }

  let i = 0
  while (i < lines.length) {
    const rawLine = lines[i]!
    const fence = FENCE_RE.exec(rawLine)
    if (fence) {
      const marker = fence[1]!
      const lang = (fence[2] ?? '').toLowerCase()
      const body: string[] = []
      let j = i + 1
      while (j < lines.length) {
        const candidate = lines[j]!.trimEnd()
        if (candidate.length >= marker.length && candidate === marker.charAt(0).repeat(candidate.length)) break
        body.push(lines[j]!)
        j++
      }
      const bodyText = body.join('\n')
      i = j + 1
      const owner = current as EditReportFile | null
      if ((lang === 'diff' || lang === 'patch' || lang === 'udiff' || lang === '') && looksLikeDiffBody(bodyText)) {
        const parsed = parseUnifiedDiff(bodyText)
        for (const diffFile of parsed) {
          if (diffFile.path.endsWith('#cell')) {
            diffFile.path = diffFile.path.slice(0, -'#cell'.length)
            diffFile.oldPath = diffFile.oldPath.replace(/#cell$/, '')
            diffFile.newPath = diffFile.newPath.replace(/#cell$/, '')
            diffFile.fragment = 'cell'
          }
          let target = findReportFileExact(report.files, diffFile.path)
          if (!target && owner && (!diffFile.path || pathsMatch(diffFile.path, owner.path))) target = owner
          if (!target) target = findReportFile(report.files, diffFile.path)
          if (!target && owner && owner.diffs.length === 0 && parsed.length === 1 && !report.glob) target = owner
          if (!target) {
            target = openFile({
              verb: diffFile.status === 'added' ? 'Created' : diffFile.status === 'deleted' ? 'Deleted' : 'Edited',
              path: diffFile.path,
              status: diffFile.status,
              diffs: [],
              notes: [],
            })
          }
          if (!diffFile.path && target.path) {
            diffFile.path = target.path
            diffFile.newPath = diffFile.newPath || target.path
          }
          target.diffs.push(diffFile)
        }
        inDiagnostics = false
        bareRows = false
        rowsSinceFence = 0
        if (summaryFirst) current = null
        continue
      }
      if (owner && /^append/i.test(owner.verb) && bodyText) {
        owner.diffs.push({
          ...emptyFile(),
          path: owner.path,
          newPath: owner.path,
          oldPath: owner.path,
          hunks: [insertionHunk(bodyText)],
          additions: countTextLines(bodyText),
        })
        continue
      }
      if (inDiagnostics) report.diagnostics.push(...body)
      else report.extra.push(...body)
      continue
    }

    let line = rawLine
    if (line.includes('[mtime_ms')) {
      const leading = MTIME_LINE_RE.exec(line)
      if (leading) {
        report.mtimes.push(Number(leading[1]))
        i++
        continue
      }
      line = line.replace(MTIME_RE, (_m, n: string) => {
        report.mtimes.push(Number(n))
        return ' '
      }).trimEnd()
      if (!line.trim()) {
        i++
        continue
      }
    }
    const trimmed = line.trim()
    i++

    if (DIAGNOSTICS_RE.test(trimmed)) {
      inDiagnostics = true
      report.diagnostics.push(trimmed)
      continue
    }
    if (inDiagnostics && DIAGNOSTICS_FOOTER_RE.test(trimmed)) {
      inDiagnostics = false
      continue
    }

    const globPreview = GLOB_PREVIEW_RE.exec(trimmed)
    if (globPreview) {
      report.glob = {
        kind: 'preview',
        total: Number(globPreview[1]),
        files: Number(globPreview[2]),
        scanned: globPreview[3] ? Number(globPreview[3]) : undefined,
        skipped: globPreview[4] ? Number(globPreview[4]) : undefined,
      }
      report.preview = 'preview'
      summaryFirst = true
      continue
    }
    const globApplied = GLOB_APPLIED_RE.exec(trimmed)
    if (globApplied) {
      report.glob = { kind: 'applied', total: Number(globApplied[1]), files: Number(globApplied[2]) }
      summaryFirst = true
      continue
    }
    if (report.glob && !inDiagnostics) {
      const globFile = GLOB_FILE_RE.exec(trimmed)
      if (globFile) {
        const entry =
          findReportFileExact(report.files, globFile[1]!) ??
          openFile({
            verb: report.glob.kind === 'applied' ? 'Replaced' : 'Matched',
            path: globFile[1]!,
            diffs: [],
            notes: [],
          })
        entry.matches = Number(globFile[2])
        if (globFile[3] !== undefined && globFile[4] !== undefined) {
          entry.additions = Number(globFile[3])
          entry.deletions = Number(globFile[4])
        }
        continue
      }
    }

    const notebook = NOTEBOOK_EDIT_RE.exec(trimmed)
    if (notebook) {
      inDiagnostics = false
      const entry = openFile({
        verb: 'Edited',
        path: notebook[1]!,
        additions: Number(notebook[3]),
        deletions: Number(notebook[4]),
        status: 'modified',
        diffs: [],
        notes: [],
      })
      entry.notes.push(notebook[2]!)
      continue
    }
    const counts = VERB_COUNTS_RE.exec(trimmed)
    if (counts) {
      inDiagnostics = false
      const verb = counts[1]!
      let path = counts[2]!
      let oldPath: string | undefined
      let status: DiffFileStatus = /^creat/i.test(verb) ? 'added' : /^delet/i.test(verb) ? 'deleted' : 'modified'
      const arrow = /^renam/i.test(verb) ? path.indexOf(' -> ') : -1
      if (arrow > 0) {
        oldPath = path.slice(0, arrow)
        path = path.slice(arrow + ' -> '.length)
        status = 'renamed'
      }
      openFile({
        verb,
        path,
        oldPath,
        additions: Number(counts[3]),
        deletions: Number(counts[4]),
        status,
        diffs: [],
        notes: [],
      })
      continue
    }
    const added = VERB_ADDED_RE.exec(trimmed)
    if (added) {
      inDiagnostics = false
      openFile({
        verb: added[1]!,
        path: added[2]!,
        additions: Number(added[3]),
        deletions: 0,
        status: 'added',
        diffs: [],
        notes: [],
      })
      continue
    }
    const created = VERB_LINES_RE.exec(trimmed)
    if (created) {
      inDiagnostics = false
      openFile({
        verb: created[1]!,
        path: created[2]!,
        lineCount: Number(created[3]),
        status: /creat/i.test(created[1]!) ? 'added' : 'modified',
        diffs: [],
        notes: [],
      })
      continue
    }
    const unchanged = UNCHANGED_RE.exec(trimmed)
    if (unchanged) {
      inDiagnostics = false
      openFile({ verb: 'Unchanged', path: unchanged[1]!, unchanged: true, diffs: [], notes: [] })
      continue
    }
    const legacyEdited = LEGACY_EDITED_RE.exec(trimmed)
    if (legacyEdited) {
      inDiagnostics = false
      const entry = openFile({ verb: 'Edited', path: legacyEdited[1]!, diffs: [], notes: [] })
      entry.notes.push(legacyEdited[2]!)
      continue
    }
    const legacyAppended = LEGACY_APPENDED_RE.exec(trimmed)
    if (legacyAppended) {
      inDiagnostics = false
      openFile({ verb: 'Appended', path: legacyAppended[1]!, diffs: [], notes: [] })
      continue
    }
    const dryRun = DRY_RUN_HEAD_RE.exec(trimmed)
    if (dryRun) {
      report.preview = 'dryRun'
      report.headline = (dryRun[1] ?? '').replace(/^rename\s+/i, '')
      summaryFirst = true
      continue
    }
    const refactorPreview = REFACTOR_PREVIEW_RE.exec(trimmed)
    if (refactorPreview) {
      report.preview = 'preview'
      report.headline = (refactorPreview[1] ?? '').replace(/^rename\s+/i, '')
      summaryFirst = true
      bareRows = true
      continue
    }
    const renameHead = report.headline === undefined ? RENAME_HEAD_RE.exec(trimmed) : null
    if (renameHead) {
      report.headline = renameHead[1]!
      summaryFirst = true
      continue
    }
    const confirm = CONFIRM_RE.exec(trimmed)
    if (confirm) {
      report.confirmToken = confirm[1]
      continue
    }
    const note = NOTE_RE.exec(trimmed)
    if (note) {
      const body = note[1] ?? ''
      if (NOTE_DRY_RUN_RE.test(body)) {
        report.preview = 'dryRun'
        continue
      }
      if (NOTE_APPLY_HINT_RE.test(body)) {
        if (!report.preview) report.preview = 'preview'
        continue
      }
      const omittedFiles = NOTE_DIFFS_OMITTED_RE.exec(body)
      if (omittedFiles) {
        report.omittedDiffFiles = (report.omittedDiffFiles ?? 0) + Number(omittedFiles[1])
        continue
      }
      const owner = summaryFirst ? null : (current as EditReportFile | null)
      const truncated = NOTE_DIFF_TRUNCATED_RE.exec(body)
      const lastDiff = owner && owner.diffs.length > 0 ? owner.diffs[owner.diffs.length - 1] : undefined
      if (truncated && lastDiff) {
        lastDiff.hunks.push(noticeHunk({ kind: 'truncated', omittedLines: Number(truncated[1]) }))
        continue
      }
      if (owner) owner.notes.push(body)
      else report.notes.push(body)
      continue
    }
    if (!inDiagnostics) {
      const summary = PATCH_SUMMARY_RE.exec(trimmed) ?? PATCH_SUMMARY_SPACED_RE.exec(trimmed)
      if (summary && (summary[4] !== undefined || /[./\\]/.test(summary[2]!))) {
        const status = statusFromLetter(summary[1]!)
        const renamed = summary[3]
        openFile({
          verb: summary[1]!,
          path: renamed ?? summary[2]!,
          oldPath: renamed ? summary[2]! : undefined,
          additions: summary[4] !== undefined ? Number(summary[4]) : undefined,
          deletions: summary[5] !== undefined ? Number(summary[5]) : summary[4] !== undefined && status === 'added' ? 0 : undefined,
          status,
          diffs: [],
          notes: [],
        })
        summaryFirst = true
        continue
      }
      if (bareRows) {
        const bare = BARE_COUNTS_RE.exec(trimmed)
        if (bare) {
          openFile({
            verb: 'M',
            path: bare[1]!,
            additions: Number(bare[2]),
            deletions: Number(bare[3]),
            status: 'modified',
            diffs: [],
            notes: [],
          })
          continue
        }
      }
      const deleted = DELETED_PATH_RE.exec(trimmed)
      if (deleted && /[./\\]/.test(deleted[1]!)) {
        openFile({ verb: 'Deleted', path: deleted[1]!, status: 'deleted', diffs: [], notes: [] })
        continue
      }
    }
    if (inDiagnostics) {
      report.diagnostics.push(line)
      continue
    }
    if (!trimmed) {
      if (report.extra.length > 0 && report.extra[report.extra.length - 1] !== '') report.extra.push('')
      continue
    }
    report.extra.push(line)
  }

  while (report.extra.length > 0 && report.extra[report.extra.length - 1] === '') report.extra.pop()
  while (report.diagnostics.length > 0 && !report.diagnostics[report.diagnostics.length - 1]!.trim()) {
    report.diagnostics.pop()
  }
  for (const f of report.files) {
    if (f.diffs.length > 0) {
      report.hasDiff = true
      if (f.diffs.some((d) => hasRenderableHunks(d.hunks))) report.hasRenderableDiff = true
      if (f.additions === undefined || f.deletions === undefined) {
        const stats = diffFilesStats(f.diffs)
        f.additions = f.additions ?? stats.additions
        f.deletions = f.deletions ?? stats.deletions
      }
    }
  }
  return report
}
