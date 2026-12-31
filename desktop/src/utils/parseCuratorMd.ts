// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { isMermaidBlock } from '../lib/mermaidDetect'
import { stripWinLongPathPrefix } from '../lib/workspacePath'

export const CURATOR_ENVELOPE_BEGIN = '===CURATOR_MARKDOWN_BEGIN==='
export const CURATOR_ENVELOPE_END = '===CURATOR_MARKDOWN_END==='

export type ParsedCurator = {
  slug: string
  template: string
  templateId: string
  title: string
  summary: string
  finalMdPath: string
  implBlueprintPath: string
  docxPath?: string
  finalChars?: number
  body: string
  bodyTruncated: boolean
}

export type CuratorSessionReport = {
  state: 'opened' | 'reopened' | 'resumed' | null
  slug: string
  template: string
  root: string
  relative: string
}

export type CuratorPreview = {
  text: string
  clipped: boolean
}

type Fence = {
  char: string
  length: number
  opener: string
}

const ENVELOPE_KEY_RE = /^[a-z][a-z0-9_]*$/
const ELISION_RE = /(?:^|\n)\u2026 \[\d+ lines \/ \d+ bytes omitted\] \u2026(?:\n|$)/
const HEADING_RE = /^ {0,3}#{1,6}[ \t]/
const TITLE_RE = /^ {0,3}#[ \t]+(.*)$/
const LIST_ITEM_RE = /^(?:[-*+]|\d{1,9}[.)])[ \t]/
const LINK_DEFINITION_RE = /^ {0,3}\[([^\]\n]+)\]:[ \t]+\S/
const LINK_LABEL_RE = /\[([^\]\n]{1,120})\]/g
const SESSION_LEAD_RE = /^Curator document (opened|already open|reopened)\b/
const CURATOR_DIRECTORY_RE = /(?:^|[\\/])\.(?:senwork|senweavercoding)[\\/]curators[\\/]/i
const CURATOR_INTERNAL_RECORDS: ReadonlySet<string> = new Set(['session.json', 'delivery.json'])
const SEGMENT_TARGET_CHARS = 6_000
const SEGMENT_LIMIT_CHARS = 15_000
const SEGMENT_DEFINITION_BUDGET = 3_000

function normalizeEol(text: string): string {
  return text.replace(/\r\n?/g, '\n')
}

function markerLineIndex(text: string, marker: string): number {
  let from = 0
  for (;;) {
    const at = text.indexOf(marker, from)
    if (at < 0) return -1
    if (at === 0 || text.charCodeAt(at - 1) === 10) return at
    from = at + marker.length
  }
}

function splitEnvelopeLine(line: string): { key: string; value: string } | null {
  const at = line.indexOf(': ')
  if (at < 0 && !/:\s*$/.test(line)) return null
  const key = (at >= 0 ? line.slice(0, at) : line.replace(/:\s*$/, '')).trim()
  if (!ENVELOPE_KEY_RE.test(key)) return null
  return { key, value: at >= 0 ? line.slice(at + 2).trim() : '' }
}

function fenceOpenOf(line: string): Fence | null {
  const match = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line)
  if (!match) return null
  const marker = match[1] ?? ''
  const info = match[2] ?? ''
  const char = marker.charAt(0)
  if (char === '`' && info.includes('`')) return null
  return { char, length: marker.length, opener: line }
}

function closesFence(line: string, fence: Fence): boolean {
  const match = /^ {0,3}(`{3,}|~{3,})\s*$/.exec(line)
  if (!match) return false
  const marker = match[1] ?? ''
  return marker.charAt(0) === fence.char && marker.length >= fence.length
}

function fenceCloserFor(fence: Fence): string {
  return fence.char.repeat(fence.length)
}

function fenceLanguage(fence: Fence): string {
  return fence.opener.replace(/^ {0,3}(`{3,}|~{3,})/, '').trim()
}

function plainInline(text: string): string {
  return text
    .replace(/\]\([^)]*\)/g, '')
    .replace(/[*`[\]]/g, '')
    .replace(/\s+/g, ' ')
    .trim()
}

export function hasCuratorEnvelope(text: string): boolean {
  return text.includes(CURATOR_ENVELOPE_BEGIN) && markerLineIndex(text, CURATOR_ENVELOPE_BEGIN) >= 0
}

export function parseCuratorEnvelope(output: string): ParsedCurator | null {
  if (!output.includes(CURATOR_ENVELOPE_BEGIN)) return null
  const begin = markerLineIndex(output, CURATOR_ENVELOPE_BEGIN)
  if (begin < 0) return null
  const start = begin + CURATOR_ENVELOPE_BEGIN.length
  const end = output.indexOf(CURATOR_ENVELOPE_END, start)
  const inner = normalizeEol(end >= 0 ? output.slice(start, end) : output.slice(start)).replace(
    /^\n/,
    '',
  )
  const lines = inner.split('\n')
  const separator = lines.findIndex((line) => line.trimEnd() === '---')
  const headerLines = separator >= 0 ? lines.slice(0, separator) : lines
  const fields = new Map<string, string>()
  for (const line of headerLines) {
    const entry = splitEnvelopeLine(line)
    if (entry && !fields.has(entry.key)) fields.set(entry.key, entry.value)
  }
  const slug = fields.get('slug') ?? ''
  if (!slug) return null
  const body = separator >= 0 ? lines.slice(separator + 1).join('\n').trim() : ''
  const template = fields.get('template') ?? ''
  const chars = Number.parseInt(fields.get('final_chars') ?? '', 10)
  const docxPath = stripWinLongPathPrefix(fields.get('docx_path') ?? '')
  return {
    slug,
    template,
    templateId: fields.get('template_id') || template,
    title: fields.get('title') || extractCuratorTitle(body),
    summary: fields.get('summary') ?? '',
    finalMdPath: stripWinLongPathPrefix(fields.get('final_md_path') ?? ''),
    implBlueprintPath: stripWinLongPathPrefix(fields.get('impl_blueprint_path') ?? ''),
    docxPath: docxPath || undefined,
    finalChars: Number.isFinite(chars) && chars >= 0 ? chars : undefined,
    body,
    bodyTruncated: body.length > 0 && (end < 0 || ELISION_RE.test(body)),
  }
}

export function extractCuratorTitle(markdown: string): string {
  let fence: Fence | null = null
  for (const line of normalizeEol(markdown).split('\n')) {
    if (fence) {
      if (closesFence(line, fence)) fence = null
      continue
    }
    const opened = fenceOpenOf(line)
    if (opened) {
      fence = opened
      continue
    }
    const match = TITLE_RE.exec(line)
    if (!match) continue
    const title = plainInline((match[1] ?? '').replace(/[ \t]+#+[ \t]*$/, ''))
    if (title) return title
  }
  return ''
}

function markdownBlocks(markdown: string): Array<{ lines: string[]; fence: Fence | null }> {
  const blocks: Array<{ lines: string[]; fence: Fence | null }> = []
  let current: string[] = []
  let currentFence: Fence | null = null
  let open: Fence | null = null
  const flush = () => {
    if (current.length > 0) blocks.push({ lines: current, fence: currentFence })
    current = []
    currentFence = null
  }
  for (const line of normalizeEol(markdown).replace(/^\uFEFF/, '').split('\n')) {
    if (open) {
      current.push(line)
      if (closesFence(line, open)) {
        open = null
        flush()
      }
      continue
    }
    const opened = fenceOpenOf(line)
    if (opened) {
      flush()
      open = opened
      currentFence = opened
      current.push(line)
      continue
    }
    if (line.trim() === '') {
      flush()
      continue
    }
    current.push(line)
  }
  flush()
  return blocks
}

function clipBlock(lines: string[], fence: Fence | null, budget: number): string {
  const kept: string[] = []
  let used = 0
  for (const line of lines) {
    if (kept.length > 0 && used + line.length + 1 > budget) break
    if (kept.length === 0 && line.length > budget) {
      kept.push(`${line.slice(0, Math.max(1, budget))}\u2026`)
      used = budget
      break
    }
    kept.push(line)
    used += line.length + 1
  }
  if (fence) {
    const last = kept[kept.length - 1]
    if (kept.length < 2 || last === undefined || !closesFence(last, fence)) {
      kept.push(fenceCloserFor(fence))
    }
  }
  return kept.join('\n')
}

export function buildCuratorPreview(
  markdown: string,
  limits: { maxBlocks: number; maxChars: number },
): CuratorPreview {
  const blocks = markdownBlocks(markdown)
  const first = blocks[0]
  if (first && !first.fence && first.lines.length === 1 && TITLE_RE.test(first.lines[0] ?? '')) {
    blocks.shift()
  }
  const taken: string[] = []
  let used = 0
  let clipped = false
  for (let i = 0; i < blocks.length; i++) {
    const block = blocks[i]!
    if (block.fence) {
      const code = block.lines.slice(1, -1).join('\n')
      if (isMermaidBlock(fenceLanguage(block.fence), code)) {
        clipped = true
        continue
      }
    }
    const text = block.lines.join('\n')
    if (used + text.length > limits.maxChars) {
      if (taken.length === 0) taken.push(clipBlock(block.lines, block.fence, limits.maxChars))
      clipped = true
      break
    }
    taken.push(text)
    used += text.length + 2
    if (taken.length >= limits.maxBlocks) {
      clipped = clipped || i < blocks.length - 1
      break
    }
  }
  return { text: taken.join('\n\n'), clipped }
}

function splitLongLine(line: string, limit: number): string[] {
  if (line.length <= limit) return [line]
  const parts: string[] = []
  for (let at = 0; at < line.length; at += limit) parts.push(line.slice(at, at + limit))
  return parts
}

function definitionKey(label: string): string {
  return label.replace(/\s+/g, ' ').trim().toLowerCase()
}

function withLinkDefinitions(segment: string, definitions: ReadonlyMap<string, string>): string {
  if (definitions.size === 0) return segment
  const wanted: string[] = []
  const seen = new Set<string>()
  let budget = SEGMENT_DEFINITION_BUDGET
  for (const match of segment.matchAll(LINK_LABEL_RE)) {
    const key = definitionKey(match[1] ?? '')
    if (!key || seen.has(key)) continue
    seen.add(key)
    const definition = definitions.get(key)
    if (!definition || segment.includes(definition)) continue
    if (definition.length + 1 > budget) continue
    budget -= definition.length + 1
    wanted.push(definition)
  }
  return wanted.length > 0 ? `${segment}\n\n${wanted.join('\n')}` : segment
}

export function splitCuratorDocument(markdown: string): string[] {
  const lines = normalizeEol(markdown)
    .replace(/^\uFEFF/, '')
    .split('\n')
    .flatMap((line) => splitLongLine(line, SEGMENT_LIMIT_CHARS))
  const definitions = new Map<string, string>()
  const segments: string[] = []
  let current: string[] = []
  let size = 0
  let fence: Fence | null = null
  let fenceBodyLines = 0
  let previousBlank = true
  const flush = () => {
    const text = current.join('\n').replace(/^\n+/, '').replace(/\s+$/, '')
    if (text) segments.push(text)
    current = []
    size = 0
  }
  for (const line of lines) {
    const insideFence: Fence | null = fence
    const closing = insideFence !== null && closesFence(line, insideFence)
    if (!insideFence) {
      const heading = HEADING_RE.test(line)
      const paragraphStart =
        previousBlank && line.trim() !== '' && !/^\s/.test(line) && !LIST_ITEM_RE.test(line)
      if (
        current.length > 0 &&
        ((heading && size >= SEGMENT_TARGET_CHARS) ||
          (paragraphStart && size >= SEGMENT_LIMIT_CHARS * 0.75))
      ) {
        flush()
      }
      const definition = LINK_DEFINITION_RE.exec(line)
      if (definition) {
        const key = definitionKey(definition[1] ?? '')
        if (key && !definitions.has(key)) definitions.set(key, line.trim())
      }
    }
    if (!closing && current.length > 0 && size + line.length + 1 > SEGMENT_LIMIT_CHARS) {
      if (insideFence) {
        if (fenceBodyLines === 0) current.pop()
        else current.push(fenceCloserFor(insideFence))
        flush()
        current.push(insideFence.opener)
        size = insideFence.opener.length + 1
        fenceBodyLines = 0
      } else {
        flush()
      }
    }
    current.push(line)
    size += line.length + 1
    if (insideFence) {
      if (closing) fence = null
      else fenceBodyLines += 1
    } else {
      fence = fenceOpenOf(line)
      fenceBodyLines = 0
    }
    previousBlank = line.trim() === ''
  }
  flush()
  return segments.map((segment) => withLinkDefinitions(segment, definitions))
}

export function curatorPathKey(path: string | null | undefined): string {
  if (!path) return ''
  return stripWinLongPathPrefix(path).replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase()
}

export function sameCuratorPath(
  a: string | null | undefined,
  b: string | null | undefined,
): boolean {
  const key = curatorPathKey(a)
  return key.length > 0 && key === curatorPathKey(b)
}

export function isCuratorDocumentPath(path: string): boolean {
  if (!CURATOR_DIRECTORY_RE.test(path)) return false
  const name = path.split(/[\\/]/).pop() ?? ''
  return !CURATOR_INTERNAL_RECORDS.has(name.toLowerCase())
}

export function stripToolErrorPrefix(text: string): string {
  return text.replace(/^\s*Error:\s*/, '')
}

export function parseCuratorSessionReport(text: string): CuratorSessionReport | null {
  const body = stripToolErrorPrefix(text).trimStart()
  const firstLine = body.split('\n', 1)[0] ?? ''
  const slug = /slug=`([^`]+)`/.exec(firstLine)?.[1] ?? ''
  if (!slug) return null
  const lead = SESSION_LEAD_RE.exec(firstLine)?.[1]
  return {
    state:
      lead === 'opened'
        ? 'opened'
        : lead === 'reopened'
          ? 'reopened'
          : lead === 'already open'
            ? 'resumed'
            : null,
    slug,
    template: /template=([^\s`]+)/.exec(firstLine)?.[1] ?? '',
    root: stripWinLongPathPrefix(/root=`([^`]+)`/.exec(firstLine)?.[1] ?? ''),
    relative: /\(relative `([^`]+)`\)/.exec(firstLine)?.[1] ?? '',
  }
}

export function buildCuratorContinuationPrompt(slug: string): string {
  const target = slug.trim()
  const reopen = target
    ? `Reopen the existing Curator document first by calling \`enter_curator_mode(intent=<the original goal of this document>, slug=${JSON.stringify(target)})\`. That call reattaches the directory with everything already collected; do not create a new document and do not pass \`new_document\`.`
    : 'Reopen the Curator document that is already open in this chat by calling `enter_curator_mode` with the original intent; it returns the open document with its progress instead of starting over.'
  return [
    'Continue the unfinished Curator document.',
    reopen,
    'Reuse the research in `sources.md` and `research_notes.md` together with the current `draft.md`, and fix every item the last `exit_curator_mode` rejection listed.',
    'Write the finished document to `final.md` and the implementation contract to `impl_blueprint.md` in the document directory with `file_write`, then end this turn by calling `exit_curator_mode()` with no arguments.',
    'Do not repeat research that is already sufficient.',
  ].join(' ')
}
