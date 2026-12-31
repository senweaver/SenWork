// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { stripAnsi } from '../../../lib/ansi'
import { normalizeEol } from '../../../lib/diffParse'

export type SearchLineKind = 'match' | 'context' | 'gap'

export type SearchLine = {
  kind: SearchLineKind
  line: number
  text: string
}

export type SearchFileGroup = {
  path: string
  lines: SearchLine[]
  matchCount: number
}

export type ContentSearchResult = {
  groups: SearchFileGroup[]
  files: string[]
  counts: Array<{ path: string; count: number }>
  total?: number
  totalFiles?: number
  showing?: { from: number; to: number; total: number; nextOffset?: number }
  noMatches: boolean
  hints: string[]
  notes: string[]
  matchLines: number
}

export type CodebaseHit = {
  index: number
  path: string
  line: number
  snippet: string
}

export type CodebaseSearchResult = {
  query: string
  hits: CodebaseHit[]
  empty: boolean
  notes: string[]
}

export type DeepSearchHit = {
  index: number
  path: string
  startLine: number
  endLine: number
  score?: number
  tokens: string[]
  snippet: string
}

export type DeepSearchResult = {
  query: string
  intent: string
  hits: DeepSearchHit[]
  empty: boolean
  reflection: string
}

export type MessageHit = {
  author: string
  channel: string
  time: string
  content: string
  score?: number
}

export type MessageSearchResult = {
  hits: MessageHit[]
  total?: number
  empty: boolean
  notes: string[]
}

const MESSAGES_HEADER_RE = /^Found (\d+) Discord messages?:?$/i
const MESSAGES_EMPTY_RE = /^No Discord messages found\.?$/i
const MESSAGE_META_RE = /^@(\S+) in #(.+?) at (\S+): ([\s\S]*)$/
const MESSAGE_SCORE_RE = /^([\s\S]*) \[(\d+)%\]$/

const MATCH_RE = /^(.+?):(\d+):(.*)$/
const CONTEXT_TAIL_RE = /^(\d+)-(.*)$/
const TOTAL_RE = /^Total:\s*(\d+)\s+matching\s+lines?\s+in\s+(\d+)\s+files?/i
const SHOWING_RE = /^Showing matches (\d+)\s*-\s*(\d+) of (\d+)(?:;\s*pass offset=(\d+) to continue)?/i
const NO_MATCHES_RE = /^No matches found\.?\s*(.*)$/i
const COUNT_RE = /^(.+):(\d+)$/
const EXT_TAIL_RE = /\.[A-Za-z0-9_+-]{1,12}$/

function prepareLines(text: string): string[] {
  return stripAnsi(normalizeEol(text)).split('\n')
}

function parseContextLine(line: string, knownPaths: readonly string[]): { path: string; line: number; text: string } | null {
  for (const path of knownPaths) {
    if (line.length > path.length + 1 && line.startsWith(path) && line.charAt(path.length) === '-') {
      const tail = CONTEXT_TAIL_RE.exec(line.slice(path.length + 1))
      if (tail) return { path, line: Number(tail[1]), text: tail[2] ?? '' }
    }
  }
  const re = /-(\d+)-/g
  let first: { path: string; line: number; text: string } | null = null
  let m: RegExpExecArray | null
  while ((m = re.exec(line)) !== null) {
    const path = line.slice(0, m.index)
    if (!path || /^\s/.test(path)) continue
    const candidate = { path, line: Number(m[1]), text: line.slice(m.index + m[0].length) }
    if (EXT_TAIL_RE.test(path)) return candidate
    if (!first) first = candidate
    re.lastIndex = m.index + 1
  }
  return first
}

export function parseContentSearch(text: string, outputMode?: string): ContentSearchResult {
  const result: ContentSearchResult = {
    groups: [],
    files: [],
    counts: [],
    noMatches: false,
    hints: [],
    notes: [],
    matchLines: 0,
  }
  if (!text) return result
  const lines = prepareLines(text)
  const knownSet = new Set<string>()
  for (const line of lines) {
    const m = MATCH_RE.exec(line)
    if (m && m[1] && !TOTAL_RE.test(line)) knownSet.add(m[1])
  }
  const knownPaths = [...knownSet].sort((a, b) => b.length - a.length)
  const mode = (outputMode ?? '').toLowerCase()
  let group: SearchFileGroup | null = null
  let pendingGap = false
  let afterNoMatches = false

  const groupFor = (path: string): SearchFileGroup => {
    const current = group as SearchFileGroup | null
    if (current && current.path === path) {
      if (pendingGap && current.lines.length > 0) current.lines.push({ kind: 'gap', line: 0, text: '' })
      pendingGap = false
      return current
    }
    const created: SearchFileGroup = { path, lines: [], matchCount: 0 }
    result.groups.push(created)
    group = created
    pendingGap = false
    return created
  }

  for (const raw of lines) {
    const line = raw.replace(/\s+$/, '')
    if (!line) continue
    const total = TOTAL_RE.exec(line)
    if (total) {
      result.total = Number(total[1])
      result.totalFiles = Number(total[2])
      continue
    }
    const showing = SHOWING_RE.exec(line)
    if (showing) {
      result.showing = {
        from: Number(showing[1]),
        to: Number(showing[2]),
        total: Number(showing[3]),
        nextOffset: showing[4] ? Number(showing[4]) : undefined,
      }
      continue
    }
    const none = NO_MATCHES_RE.exec(line)
    if (none) {
      result.noMatches = true
      afterNoMatches = true
      if (none[1]) result.hints.push(none[1])
      continue
    }
    if (afterNoMatches) {
      result.hints.push(line)
      continue
    }
    if (line === '--') {
      pendingGap = true
      continue
    }
    if (mode === 'files_with_matches' || mode === 'files') {
      result.files.push(line.trim())
      continue
    }
    if (mode === 'count') {
      const c = COUNT_RE.exec(line)
      if (c) {
        result.counts.push({ path: c[1]!, count: Number(c[2]) })
        continue
      }
    }
    const match = MATCH_RE.exec(line)
    if (match) {
      const target = groupFor(match[1]!)
      target.lines.push({ kind: 'match', line: Number(match[2]), text: match[3] ?? '' })
      target.matchCount++
      result.matchLines++
      continue
    }
    const context = parseContextLine(line, knownPaths)
    if (context) {
      const target = groupFor(context.path)
      target.lines.push({ kind: 'context', line: context.line, text: context.text })
      continue
    }
    result.notes.push(line)
  }
  if (result.groups.length === 0 && result.files.length === 0 && result.counts.length === 0 && result.notes.length > 0 && !mode) {
    const looksLikePaths = result.notes.every((n) => !/\s{2,}/.test(n) && EXT_TAIL_RE.test(n.trim()))
    if (looksLikePaths) {
      result.files = result.notes.map((n) => n.trim())
      result.notes = []
    }
  }
  return result
}

export function contentSearchHitCount(result: ContentSearchResult): number {
  if (result.total !== undefined) return result.total
  if (result.matchLines > 0) return result.matchLines
  if (result.counts.length > 0) return result.counts.reduce((n, c) => n + c.count, 0)
  return result.files.length
}

export function parseCodebaseSearch(text: string): CodebaseSearchResult {
  const result: CodebaseSearchResult = { query: '', hits: [], empty: false, notes: [] }
  if (!text) return result
  const lines = prepareLines(text)
  let current: CodebaseHit | null = null
  const snippet: string[] = []
  const flush = () => {
    const hit = current as CodebaseHit | null
    if (hit) {
      while (snippet.length > 0 && !snippet[snippet.length - 1]!.trim()) snippet.pop()
      hit.snippet = snippet.join('\n')
      result.hits.push(hit)
    }
    current = null
    snippet.length = 0
  }
  for (const line of lines) {
    const header = /^Codebase search results for:\s*(.*)$/i.exec(line)
    if (header) {
      result.query = header[1]!.trim()
      continue
    }
    const empty = /^No codebase matches for query:\s*(.*)$/i.exec(line)
    if (empty) {
      result.empty = true
      result.query = empty[1]!.trim()
      continue
    }
    const hit = /^(\d+)\.\s+(.+):(\d+)\s*$/.exec(line)
    if (hit) {
      flush()
      current = { index: Number(hit[1]), path: hit[2]!.trim(), line: Number(hit[3]), snippet: '' }
      continue
    }
    if (current && (line.startsWith('    ') || line.startsWith('\t'))) {
      snippet.push(line.startsWith('\t') ? line.slice(1) : line.slice(4))
      continue
    }
    if (current && !line.trim()) {
      snippet.push('')
      continue
    }
    if (line.trim()) {
      flush()
      result.notes.push(line)
    }
  }
  flush()
  return result
}

export function parseDeepSearch(text: string): DeepSearchResult {
  const result: DeepSearchResult = { query: '', intent: '', hits: [], empty: false, reflection: '' }
  if (!text) return result
  const lines = normalizeEol(text).split('\n')
  let current: DeepSearchHit | null = null
  let inFence = false
  let fenceBody: string[] = []
  const reflection: string[] = []
  let seenHit = false
  let afterCite = false
  for (const line of lines) {
    const hit = current as DeepSearchHit | null
    if (inFence) {
      if (/^\s*```\s*$/.test(line)) {
        inFence = false
        if (hit) hit.snippet = fenceBody.join('\n')
        fenceBody = []
      } else {
        fenceBody.push(line)
      }
      continue
    }
    const title = /^#\s+Workspace DeepSearch:\s*(.*)$/i.exec(line)
    if (title) {
      result.query = title[1]!.trim()
      continue
    }
    const intent = /^Intent:\s*(.*)$/i.exec(line)
    if (intent && !seenHit) {
      result.intent = intent[1]!.trim()
      continue
    }
    if (/^No workspace chunks matched/i.test(line)) {
      result.empty = true
      continue
    }
    if (/^Returning top \d+ chunks/i.test(line)) continue
    const header = /^##\s+(\d+)\.\s+(.+?):(\d+)-(\d+)\s*(?:\(score=([-\d.]+)\))?\s*$/.exec(line)
    if (header) {
      if (hit) result.hits.push(hit)
      seenHit = true
      afterCite = false
      current = {
        index: Number(header[1]),
        path: header[2]!.trim(),
        startLine: Number(header[3]),
        endLine: Number(header[4]),
        score: header[5] !== undefined ? Number(header[5]) : undefined,
        tokens: [],
        snippet: '',
      }
      continue
    }
    if (hit && !afterCite) {
      const tokens = /^Tokens:\s*(.*)$/i.exec(line)
      if (tokens) {
        hit.tokens = tokens[1]!.split(',').map((s) => s.trim()).filter(Boolean)
        continue
      }
      if (/^\s*```/.test(line)) {
        inFence = true
        fenceBody = []
        continue
      }
      if (/^Cite:/i.test(line)) {
        afterCite = true
        continue
      }
      if (!line.trim()) continue
    }
    if (!seenHit && !result.empty) continue
    if (afterCite || result.empty) reflection.push(line)
  }
  const last = current as DeepSearchHit | null
  if (last) result.hits.push(last)
  result.reflection = reflection.join('\n').trim()
  return result
}

function messageHitFrom(raw: string): MessageHit {
  let body = raw
  let score: number | undefined
  const scored = MESSAGE_SCORE_RE.exec(body)
  if (scored) {
    body = scored[1] ?? ''
    score = Number(scored[2])
  }
  const meta = MESSAGE_META_RE.exec(body)
  if (meta) {
    return { author: meta[1]!, channel: meta[2]!, time: meta[3]!, content: meta[4] ?? '', score }
  }
  return { author: '', channel: '', time: '', content: body, score }
}

export function parseMessageSearch(text: string): MessageSearchResult {
  const result: MessageSearchResult = { hits: [], empty: false, notes: [] }
  if (!text) return result
  const lines = normalizeEol(text).split('\n')
  let pending: string[] | null = null
  let structured = false
  const flush = () => {
    if (pending) result.hits.push(messageHitFrom(pending.join('\n').replace(/\s+$/, '')))
    pending = null
  }
  for (const line of lines) {
    const header = MESSAGES_HEADER_RE.exec(line.trim())
    if (header && result.total === undefined) {
      result.total = Number(header[1])
      continue
    }
    if (MESSAGES_EMPTY_RE.test(line.trim())) {
      result.empty = true
      continue
    }
    if (line.startsWith('- ')) {
      const body = line.slice(2)
      const isMeta = MESSAGE_META_RE.test(body)
      if (pending === null || isMeta || !structured) {
        flush()
        pending = [body]
        if (isMeta) structured = true
        continue
      }
    }
    const open = pending as string[] | null
    if (open) open.push(line)
    else if (line.trim()) result.notes.push(line)
  }
  flush()
  return result
}
