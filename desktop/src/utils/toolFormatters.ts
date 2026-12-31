// SPDX-License-Identifier: MIT

import { parsePartialJson } from '../lib/partialJson'
import { canonicalToolName } from './toolCategory'

function firstKey(input: unknown, keys: readonly string[]): unknown {
  if (!input || typeof input !== 'object') return undefined
  const obj = input as Record<string, unknown>
  for (const k of keys) {
    if (obj[k] !== undefined && obj[k] !== null && obj[k] !== '') return obj[k]
  }
  return undefined
}

function readString(input: unknown, keys: readonly string[]): string | undefined {
  const value = firstKey(input, keys)
  return typeof value === 'string' ? value : undefined
}

function readNumber(input: unknown, keys: readonly string[]): number | undefined {
  const value = firstKey(input, keys)
  if (typeof value === 'number' && Number.isFinite(value)) return value
  if (typeof value === 'string' && value.trim()) {
    const n = Number(value)
    if (Number.isFinite(n)) return n
  }
  return undefined
}

export function inputString(input: unknown, keys: readonly string[]): string {
  const value = readString(input, keys)
  return value && value.trim() ? value : ''
}

export function inputRawString(input: unknown, key: string): string {
  if (!input || typeof input !== 'object') return ''
  const v = (input as Record<string, unknown>)[key]
  return typeof v === 'string' ? v : ''
}

export function inputNumber(input: unknown, keys: readonly string[]): number | undefined {
  return readNumber(input, keys)
}

export function inputBool(input: unknown, key: string): boolean | undefined {
  if (!input || typeof input !== 'object') return undefined
  const v = (input as Record<string, unknown>)[key]
  if (typeof v === 'boolean') return v
  if (v === 'true') return true
  if (v === 'false') return false
  return undefined
}

export function inputArray(input: unknown, key: string): unknown[] {
  if (!input || typeof input !== 'object') return []
  const v = (input as Record<string, unknown>)[key]
  return Array.isArray(v) ? v : []
}

export function normalizeToolInput(input: unknown): unknown {
  if (input === null || input === undefined) return {}
  if (typeof input !== 'string') return input
  const trimmed = input.trim()
  if (!trimmed) return {}
  if (trimmed.startsWith('{') || trimmed.startsWith('[')) {
    const parsed = parsePartialJson(trimmed)
    if (parsed !== undefined && parsed !== null) return parsed
  }
  return input
}

export function stringifyInput(input: unknown): string {
  if (typeof input === 'string') return input
  try {
    return JSON.stringify(input ?? null, null, 2) ?? ''
  } catch {
    return String(input)
  }
}

export function basename(path: string | undefined): string {
  if (!path) return ''
  const trimmed = path.replace(/[\\/]+$/, '')
  const idx = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'))
  return idx >= 0 ? trimmed.slice(idx + 1) : trimmed
}

export function splitPathForDisplay(
  path: string | undefined,
): { dir: string; tail: string; separator: string } {
  if (!path) return { dir: '', tail: '', separator: '/' }
  let p = path
  const extendedMatch = /^\\\\\?\\(.+)$/.exec(p)
  if (extendedMatch && extendedMatch[1]) {
    p = extendedMatch[1]
  }
  const trimmed = p.replace(/[\\/]+$/, '')
  const separator = trimmed.includes('\\') && !trimmed.includes('/') ? '\\' : '/'
  const idx = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'))
  if (idx < 0) return { dir: '', tail: trimmed, separator }
  return {
    dir: trimmed.slice(0, idx),
    tail: trimmed.slice(idx + 1),
    separator,
  }
}

export function isWorkspaceRootPath(raw: string | undefined): boolean {
  const t = raw?.trim() ?? ''
  return t === '' || t === '.' || t === './' || t === '.\\'
}

export function meaningfulListPath(raw: string | undefined): string {
  const t = raw?.trim() ?? ''
  if (!t || t === '.' || t === './' || t === '.\\') return ''
  return t
}

export function extractPath(input: unknown): string {
  return (
    readString(input, [
      'path',
      'file_path',
      'filepath',
      'filename',
      'notebook_path',
      'target_notebook',
      'target',
      'target_path',
      'glob_pattern',
      'directory',
    ]) ?? ''
  )
}

export function uniquePaths(paths: readonly string[]): string[] {
  const seen = new Set<string>()
  const out: string[] = []
  for (const raw of paths) {
    const p = raw.trim()
    if (!p) continue
    const key = p.replace(/\\/g, '/').replace(/^\.\//, '').toLowerCase()
    if (seen.has(key)) continue
    seen.add(key)
    out.push(p)
  }
  return out
}

export function extractQuery(input: unknown): string {
  return (
    readString(input, ['query', 'q', 'pattern', 'search', 'keyword', 'prompt']) ?? ''
  )
}

export function extractUrl(input: unknown): string {
  return readString(input, ['url', 'href', 'link']) ?? ''
}

export function extractAction(input: unknown): string {
  return readString(input, ['action', 'op', 'method']) ?? ''
}

export function extractCommand(input: unknown): string {
  return readString(input, ['command', 'cmd', 'script']) ?? ''
}

export function firstWord(command: string): string {
  const trimmed = command.trim()
  if (!trimmed) return ''

  const afterAnd = trimmed.split(/&&|\|\|/).pop()?.trim() ?? trimmed
  const tokens = afterAnd.split(/\s+/)
  return tokens[0] ?? ''
}

export type FileRange = { offset?: number; limit?: number }

export function extractRange(input: unknown): FileRange {
  return {
    offset: readNumber(input, ['offset', 'start', 'startLine', 'start_line']),
    limit: readNumber(input, ['limit', 'count', 'lines', 'maxLines']),
  }
}

export function urlHost(url: string): string {
  if (!url) return ''
  try {
    return new URL(url).hostname.replace(/^www\./, '')
  } catch {
    return ''
  }
}

function isImageBlock(value: unknown): boolean {
  if (!value || typeof value !== 'object') return false
  const type = (value as { type?: unknown }).type
  return type === 'image' || type === 'image_url' || type === 'input_image'
}

function blockText(chunk: unknown): string {
  if (typeof chunk === 'string') return chunk
  if (!chunk || typeof chunk !== 'object' || isImageBlock(chunk)) return ''
  const obj = chunk as Record<string, unknown>
  if (typeof obj.text === 'string') return obj.text
  const resource = obj.resource
  if (resource && typeof resource === 'object') {
    const text = (resource as Record<string, unknown>).text
    if (typeof text === 'string') return text
    const uri = (resource as Record<string, unknown>).uri
    if (typeof uri === 'string') return uri
  }
  if (typeof obj.content === 'string') return obj.content
  try {
    return JSON.stringify(obj, null, 2)
  } catch {
    return ''
  }
}

export function extractTextContent(content: unknown): string {
  if (typeof content === 'string') return content
  if (content === null || content === undefined) return ''
  if (Array.isArray(content)) {
    return content.map(blockText).filter(Boolean).join('\n')
  }
  if (typeof content === 'object') {
    if (isImageBlock(content)) return ''
    const text = (content as { text?: unknown }).text
    if (typeof text === 'string' && Object.keys(content as object).length <= 2) return text
    try {
      return JSON.stringify(content, null, 2)
    } catch {
      return String(content)
    }
  }
  return String(content)
}

export type ImageSource = {
  src: string
  alt: string
}

function imageFromBlock(value: unknown, index: number): ImageSource | null {
  if (!value || typeof value !== 'object') return null
  const obj = value as Record<string, unknown>
  const alt = typeof obj.alt === 'string' ? obj.alt : `image-${index + 1}`
  if (obj.type === 'image_url' || obj.type === 'input_image') {
    const raw = obj.image_url
    const url = typeof raw === 'string' ? raw : raw && typeof raw === 'object' ? (raw as { url?: unknown }).url : undefined
    return typeof url === 'string' && url ? { src: url, alt } : null
  }
  if (obj.type !== 'image') return null
  const source = obj.source
  if (source && typeof source === 'object') {
    const s = source as Record<string, unknown>
    if (typeof s.data === 'string' && s.data) {
      const mime = typeof s.media_type === 'string' ? s.media_type : typeof s.mediaType === 'string' ? s.mediaType : 'image/png'
      return { src: s.data.startsWith('data:') ? s.data : `data:${mime};base64,${s.data}`, alt }
    }
    if (typeof s.url === 'string' && s.url) return { src: s.url, alt }
  }
  if (typeof obj.data === 'string' && obj.data) {
    const mime = typeof obj.mimeType === 'string' ? obj.mimeType : typeof obj.mime_type === 'string' ? obj.mime_type : 'image/png'
    return { src: obj.data.startsWith('data:') ? obj.data : `data:${mime};base64,${obj.data}`, alt }
  }
  if (typeof obj.url === 'string' && obj.url) return { src: obj.url, alt }
  return null
}

export function extractImageSources(content: unknown): ImageSource[] {
  if (!content || typeof content !== 'object') return []
  const blocks = Array.isArray(content) ? content : [content]
  const out: ImageSource[] = []
  blocks.forEach((block, idx) => {
    const image = imageFromBlock(block, idx)
    if (image) out.push(image)
  })
  return out
}

export function hasMeaningfulContent(content: unknown): boolean {
  if (content == null) return false
  if (typeof content === 'string') return content.trim().length > 0
  if (Array.isArray(content)) return content.length > 0
  if (typeof content === 'object') return Object.keys(content as object).length > 0
  return true
}

export function truncate(s: string, max: number): string {
  if (!s) return ''
  if (s.length <= max) return s
  return `${s.slice(0, Math.max(0, max - 1))}…`
}

export type WebSearchHit = {
  title: string
  url: string
  snippet?: string
  host: string
  source?: string
  publishedAt?: string
  engine?: string
  index?: number
}

export type WebSearchFailedEngine = { engine: string; reason: string }

export type WebSearchSummary = {
  query: string
  provider?: string
  engine?: string
  successfulEngines?: string[]
  hits: WebSearchHit[]
  raw: string
  looksLikeError: boolean
  errorMessage?: string
  fallbackHeader?: string
  status?: string
  notice?: string
  failedEngines?: WebSearchFailedEngine[]
  triedEngines?: number
  elapsedMs?: number
}

const WEB_SEARCH_ENVELOPE_RE =
  /===WEB_SEARCH_JSON_BEGIN===\s*([\s\S]*?)\s*===WEB_SEARCH_JSON_END===/

function parseWebSearchEnvelope(text: string): WebSearchSummary | null {
  if (!text) return null
  const match = text.match(WEB_SEARCH_ENVELOPE_RE)
  if (!match || !match[1]) return null
  let payload: unknown
  try {
    payload = JSON.parse(match[1].trim())
  } catch {
    return null
  }
  if (!payload || typeof payload !== 'object') return null
  const obj = payload as Record<string, unknown>
  const query = typeof obj.query === 'string' ? obj.query : ''
  const successfulEngines = Array.isArray(obj.successful_engines)
    ? (obj.successful_engines.filter((s) => typeof s === 'string') as string[])
    : undefined
  const rawHits = Array.isArray(obj.hits) ? obj.hits : []
  const hits: WebSearchHit[] = []
  for (const h of rawHits) {
    if (!h || typeof h !== 'object') continue
    const hobj = h as Record<string, unknown>
    const title = typeof hobj.title === 'string' ? hobj.title.trim() : ''
    const url = typeof hobj.url === 'string' ? hobj.url.trim() : ''
    if (!title || !url) continue
    const description =
      typeof hobj.description === 'string' ? hobj.description.trim() : ''
    const sourceRaw = typeof hobj.source === 'string' ? hobj.source.trim() : ''
    const engineRaw = typeof hobj.engine === 'string' ? hobj.engine.trim() : ''
    const publishedRaw =
      typeof hobj.publishedAt === 'string' ? hobj.publishedAt.trim() : ''
    const hostRaw = typeof hobj.host === 'string' ? hobj.host.trim() : ''
    const indexRaw = typeof hobj.index === 'number' ? hobj.index : undefined
    hits.push({
      title,
      url,
      snippet: description || undefined,
      host: hostRaw || safeHost(url),
      source: sourceRaw || undefined,
      engine: engineRaw || undefined,
      publishedAt: publishedRaw || undefined,
      index: indexRaw,
    })
  }
  if (hits.length === 0 && !query) return null
  const status = typeof obj.status === 'string' ? obj.status : undefined
  const notice =
    typeof obj.notice === 'string' && obj.notice.trim().length > 0
      ? obj.notice.trim()
      : undefined
  const failedEngines: WebSearchFailedEngine[] = Array.isArray(obj.failed_engines)
    ? (obj.failed_engines as unknown[])
        .map((f) => {
          if (!f || typeof f !== 'object') return null
          const fobj = f as Record<string, unknown>
          const engine = typeof fobj.engine === 'string' ? fobj.engine.trim() : ''
          const reason = typeof fobj.reason === 'string' ? fobj.reason.trim() : ''
          if (!engine && !reason) return null
          return { engine: engine || 'search', reason }
        })
        .filter((f): f is WebSearchFailedEngine => f !== null)
    : []
  const triedEngines =
    typeof obj.tried_engines === 'number' ? obj.tried_engines : undefined
  const elapsedMs = typeof obj.elapsed_ms === 'number' ? obj.elapsed_ms : undefined
  const isErrorStatus = status === 'network_error' || status === 'blocked'
  return {
    query,
    successfulEngines,
    hits,
    raw: text,
    looksLikeError: isErrorStatus,
    errorMessage: isErrorStatus ? notice : undefined,
    status,
    notice,
    failedEngines: failedEngines.length > 0 ? failedEngines : undefined,
    triedEngines,
    elapsedMs,
  }
}

const WEB_SEARCH_ERROR_PREFIXES = [
  'Error:',
  'error:',
  'Error executing ',
  'Unknown tool: ',
  '[Tool error]',
  '[Refused]',
  'Tool failed:',
  'Blocked by guardrails:',
]

const WEB_SEARCH_ERROR_NEEDLES = [
  'error sending request for url',
  'failed to send request',
  'connection refused',
  'connection reset',
  'operation timed out',
  'dns error',
  'tls handshake',
  'all web search providers failed',
  'baidu blocked the request',
]

function detectWebSearchError(raw: string): { isError: boolean; message?: string } {
  const trimmed = raw.trimStart()
  if (!trimmed) return { isError: false }
  for (const prefix of WEB_SEARCH_ERROR_PREFIXES) {
    if (trimmed.startsWith(prefix)) {
      const firstLine = trimmed.split(/\r?\n/, 1)[0] ?? trimmed
      return { isError: true, message: firstLine.trim() }
    }
  }
  const head = trimmed.slice(0, 1024).toLowerCase()
  for (const needle of WEB_SEARCH_ERROR_NEEDLES) {
    if (head.includes(needle)) {
      const lineWithNeedle =
        trimmed
          .split(/\r?\n/)
          .find((line) => line.toLowerCase().includes(needle)) ?? trimmed
      return { isError: true, message: lineWithNeedle.trim() }
    }
  }
  return { isError: false }
}

export function safeHost(url: string): string {
  if (!url) return ''
  try {
    const u = new URL(url)
    return u.hostname.replace(/^www\./i, '')
  } catch {
    const m = url.match(/^[a-z]+:\/\/([^/]+)/i)
    if (m && m[1]) return m[1].replace(/^www\./i, '')
    const slashSplit = url.split('/').filter(Boolean)
    return (slashSplit[0] ?? url).replace(/^www\./i, '')
  }
}

export function parseWebSearchResults(text: string): WebSearchSummary {
  if (text) {
    const envelope = parseWebSearchEnvelope(text)
    if (envelope) return envelope
  }

  const summary: WebSearchSummary = {
    query: '',
    hits: [],
    raw: text || '',
    looksLikeError: false,
  }
  if (!text) return summary

  const errorDetection = detectWebSearchError(text)
  if (errorDetection.isError) {
    summary.looksLikeError = true
    summary.errorMessage = errorDetection.message
  }

  const lines = text.split(/\r?\n/)
  let cursor = 0
  while (cursor < lines.length && !(lines[cursor] ?? '').trim()) cursor += 1

  if (cursor < lines.length) {
    const head = (lines[cursor] ?? '').trim()
    const sourcesMatch = head.match(
      /^Sources:\s*\d+\s*engine\(s\)\s*returned\s*\d+\s*aggregated\s*result\(s\)\s*[—-]\s*(.+)$/i,
    )
    if (sourcesMatch && sourcesMatch[1]) {
      summary.successfulEngines = sourcesMatch[1]
        .split(/,\s*/)
        .map((s) => s.trim())
        .filter(Boolean)
      cursor += 1
      while (cursor < lines.length && !(lines[cursor] ?? '').trim()) cursor += 1
    }
  }

  if (cursor < lines.length) {
    const head = (lines[cursor] ?? '').trim()
    const fallbackMatch = head.match(/^\[Fallback\]\s*(.+)$/i)
    if (fallbackMatch && fallbackMatch[1]) {
      summary.fallbackHeader = fallbackMatch[1].trim()
      cursor += 1
      while (cursor < lines.length && !(lines[cursor] ?? '').trim()) cursor += 1
    }
  }
  if (cursor < lines.length) {
    const head = (lines[cursor] ?? '').trim()
    const headMatch = head.match(
      /^(?:#\s*Web\s+Search\s+Results\s+for|Search\s+results\s+for):\s*(.+?)(?:\s+\(via\s+([^)]+)\))?\.?$/i,
    )
    if (headMatch) {
      summary.query = (headMatch[1] ?? '').trim()
      if (headMatch[2]) summary.provider = headMatch[2].trim()
      cursor += 1
    } else if (/^No results found for:/i.test(head)) {
      const m = head.match(/^No results found for:\s*(.+)$/i)
      if (m && m[1]) summary.query = m[1].trim()
      return summary
    }
  }

  while (cursor < lines.length) {
    const probe = (lines[cursor] ?? '').trim()
    if (!probe) {
      cursor += 1
      continue
    }
    const foundMatch = probe.match(/^Found\s+\d+\s+result/i)
    if (foundMatch) {
      cursor += 1
      continue
    }
    const engineMatch = probe.match(/^Engine:\s*(.+)$/i)
    if (engineMatch && engineMatch[1]) {
      summary.engine = engineMatch[1].trim().toLowerCase()
      cursor += 1
      continue
    }
    break
  }

  let i = cursor
  let indexCounter = 0
  while (i < lines.length) {
    const numberMatch =
      lines[i]?.match(/^\s*(\d+)\.\s+(.+?)\s*$/) ??
      lines[i]?.match(/^##\s*(\d+)\.\s+(.+?)\s*$/)
    if (!numberMatch) {
      i += 1
      continue
    }
    indexCounter += 1
    const title = (numberMatch[2] ?? '').trim()
    let url = ''
    let snippet: string | undefined
    let engine: string | undefined
    let source: string | undefined
    let publishedAt: string | undefined

    let j = i + 1
    while (j < lines.length) {
      const next = lines[j]
      if (!next || !next.trim()) {
        j += 1
        continue
      }
      if (/^\s*\d+\.\s+/.test(next) || /^##\s*\d+\.\s+/.test(next)) break
      const indented = /^\s+\S/.test(next) || /^[A-Z]/.test(next)
      if (!indented && !url) break
      const stripped = next.trim()

      const urlMatch = stripped.match(/^URL:\s*(.+)$/i)
      if (!url && urlMatch && urlMatch[1]) {
        url = urlMatch[1].trim()
        j += 1
        continue
      }
      const engineFieldMatch = stripped.match(/^Engine:\s*(.+)$/i)
      if (engineFieldMatch && engineFieldMatch[1]) {
        engine = engineFieldMatch[1].trim()
        j += 1
        continue
      }
      const sourceFieldMatch = stripped.match(/^Source:\s*(.+)$/i)
      if (sourceFieldMatch && sourceFieldMatch[1]) {
        source = sourceFieldMatch[1].trim()
        j += 1
        continue
      }
      const publishedFieldMatch = stripped.match(/^Published:\s*(.+)$/i)
      if (publishedFieldMatch && publishedFieldMatch[1]) {
        publishedAt = publishedFieldMatch[1].trim()
        j += 1
        continue
      }
      if (!url && /^[a-z][a-z0-9+\-.]*:\/\//i.test(stripped)) {
        url = stripped
        j += 1
        continue
      }
      if (url && !snippet) {
        snippet = stripped
      } else if (url && snippet) {
        snippet = `${snippet} ${stripped}`.trim()
      }
      j += 1
    }

    summary.hits.push({
      title,
      url,
      snippet,
      host: safeHost(url),
      source,
      publishedAt,
      engine,
      index: indexCounter,
    })
    i = j
  }

  return summary
}

export const WEB_SEARCH_TOOL_NAMES: ReadonlySet<string> = new Set([
  'web_search',
  'web_search_tool',
  'WebSearch',
  'tavily_search',
  'exa_search',
  'multi_search',
  'github_search',
  'youtube_search',
  'reddit_search',
  'image_search',
])

export function isWebSearchTool(name: string | undefined | null): boolean {
  return !!name && (WEB_SEARCH_TOOL_NAMES.has(name) || WEB_SEARCH_TOOL_NAMES.has(canonicalToolName(name)))
}
