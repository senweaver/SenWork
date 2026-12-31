// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { memo, useCallback, useMemo, useRef } from 'react'
import type { ReactNode } from 'react'
import { handleMarkdownPointerActivation } from './markdownLinkHandler'

export type StreamingCodeBlock = {
  code: string
  language: string
}

type Props = {
  content: string
  className?: string
  workDir?: string | null
  renderCodeBlock?: (block: StreamingCodeBlock) => ReactNode
}

const URL_RE = /https?:\/\/[^\s<>"'`\u3000-\u303F\uFF00-\uFFEF]+/g
const INLINE_CODE_RE = /`([^`\n]+)`/g
const BOLD_RE = /\*\*([^*\n]+)\*\*/g
const ITALIC_RE = /(^|[^*])\*([^*\n]+)\*/g
const TRAILING_PUNCTUATION = '.,;:!?*_~'
const CLOSING_TO_OPENING: Record<string, string> = { ')': '(', ']': '[', '}': '{' }

function escapeHtml(input: string): string {
  return input
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;')
}

function countChar(text: string, ch: string): number {
  let n = 0
  for (let i = 0; i < text.length; i++) {
    if (text[i] === ch) n++
  }
  return n
}

function trimUrl(url: string): string {
  let end = url.length
  while (end > 0) {
    const ch = url[end - 1]!
    if (TRAILING_PUNCTUATION.includes(ch)) {
      end--
      continue
    }
    const opening = CLOSING_TO_OPENING[ch]
    if (opening) {
      const slice = url.slice(0, end)
      if (countChar(slice, opening) < countChar(slice, ch)) {
        end--
        continue
      }
    }
    break
  }
  return url.slice(0, end)
}

function renderEmphasis(escaped: string): string {
  return escaped.replace(BOLD_RE, '<strong>$1</strong>').replace(ITALIC_RE, '$1<em>$2</em>')
}

function renderText(raw: string): string {
  let out = ''
  let last = 0
  const re = new RegExp(URL_RE.source, 'g')
  let match: RegExpExecArray | null
  while ((match = re.exec(raw)) !== null) {
    const url = trimUrl(match[0])
    if (url.length <= 'https://'.length) continue
    out += renderEmphasis(escapeHtml(raw.slice(last, match.index)))
    const safe = escapeHtml(url)
    out += `<a href="${safe}" target="_blank" rel="noreferrer noopener">${safe}</a>`
    last = match.index + url.length
    re.lastIndex = last
  }
  out += renderEmphasis(escapeHtml(raw.slice(last)))
  return out
}

function renderInline(raw: string): string {
  let out = ''
  let last = 0
  const re = new RegExp(INLINE_CODE_RE.source, 'g')
  let match: RegExpExecArray | null
  while ((match = re.exec(raw)) !== null) {
    out += renderText(raw.slice(last, match.index))
    out += `<code class="md-stream-code">${escapeHtml(match[1] ?? '')}</code>`
    last = match.index + match[0].length
  }
  out += renderText(raw.slice(last))
  return out
}

const FENCE = '```'
const HTML_BLOCK_TARGET_CHARS = 4096
const CODE_PART_TARGET_CHARS = 2048
const LONG_LINE_SEAL_CHARS = 4096
const LONG_LINE_HARD_SEAL_CHARS = 16384
const SOFT_BREAK_RE = /[\s\u3001\u3002\uFF0C\uFF1A\uFF1B\uFF01\uFF1F]/

function renderTextHtml(text: string): string {
  if (!text) return ''
  return renderInline(text).replace(/\n/g, '<br />')
}

function softBreakBefore(content: string, from: number, to: number): number {
  for (let index = to; index > from; index--) {
    if (SOFT_BREAK_RE.test(content.charAt(index - 1))) return index
  }
  if (to - from < LONG_LINE_HARD_SEAL_CHARS) return -1
  const lastUnit = content.charCodeAt(to - 1)
  return lastUnit >= 0xd800 && lastUnit <= 0xdbff ? to - 1 : to
}

type HtmlBlock = { kind: 'html'; html: string }
type CodeBlock = { kind: 'code'; language: string; parts: string[]; closed: boolean }
type Block = HtmlBlock | CodeBlock

type Pending =
  | { kind: 'none' }
  | { kind: 'html'; html: string }
  | { kind: 'code'; text: string }
  | { kind: 'opener'; text: string }

type StreamState = {
  content: string
  blocks: Block[]
  cursor: number
  inFence: boolean
  pending: Pending
}

const NO_PENDING: Pending = { kind: 'none' }

function emptyState(): StreamState {
  return { content: '', blocks: [], cursor: 0, inFence: false, pending: NO_PENDING }
}

function appendHtml(blocks: Block[], html: string): void {
  if (!html) return
  const last = blocks[blocks.length - 1]
  if (
    last &&
    last.kind === 'html' &&
    !(last.html.length >= HTML_BLOCK_TARGET_CHARS && last.html.endsWith('<br />'))
  ) {
    blocks[blocks.length - 1] = { kind: 'html', html: last.html + html }
    return
  }
  blocks.push({ kind: 'html', html })
}

function advance(previous: StreamState, content: string): StreamState {
  if (content === previous.content) return previous
  const base = content.startsWith(previous.content) ? previous : emptyState()
  const blocks = base.blocks.slice()
  const length = content.length
  let cursor = base.cursor
  let inFence = base.inFence
  let pending: Pending = NO_PENDING

  for (;;) {
    if (inFence) {
      const index = blocks.length - 1
      const open = blocks[index]
      if (!open || open.kind !== 'code') {
        inFence = false
        continue
      }
      const close = content.indexOf(FENCE, cursor)
      if (close === -1) {
        const lastNewline = content.lastIndexOf('\n')
        let sealEnd = -1
        if (lastNewline >= cursor && lastNewline + 1 - cursor >= CODE_PART_TARGET_CHARS) {
          sealEnd = lastNewline + 1
        } else if (lastNewline < cursor && length - cursor >= LONG_LINE_SEAL_CHARS) {
          sealEnd = length - 2
        }
        if (sealEnd > cursor) {
          blocks[index] = { ...open, parts: [...open.parts, content.slice(cursor, sealEnd)] }
          cursor = sealEnd
        }
        pending = { kind: 'code', text: content.slice(cursor) }
        break
      }
      const rest = content.slice(cursor, close)
      blocks[index] = {
        ...open,
        parts: rest ? [...open.parts, rest] : open.parts,
        closed: true,
      }
      cursor = close + FENCE.length
      inFence = false
      continue
    }
    const next = content.indexOf(FENCE, cursor)
    if (next === -1) {
      const lastNewline = content.lastIndexOf('\n')
      if (lastNewline >= cursor) {
        appendHtml(blocks, renderTextHtml(content.slice(cursor, lastNewline + 1)))
        cursor = lastNewline + 1
      } else if (length - cursor >= LONG_LINE_SEAL_CHARS) {
        const cut = softBreakBefore(content, cursor, length - 3)
        if (cut > cursor) {
          appendHtml(blocks, renderTextHtml(content.slice(cursor, cut)))
          cursor = cut
        }
      }
      if (cursor < length) {
        pending = { kind: 'html', html: renderTextHtml(content.slice(cursor)) }
      }
      break
    }
    if (next > cursor) {
      appendHtml(blocks, renderTextHtml(content.slice(cursor, next)))
      cursor = next
    }
    const bodyStart = next + FENCE.length
    const lineEnd = content.indexOf('\n', bodyStart)
    const close = content.indexOf(FENCE, bodyStart)
    if (close !== -1 && (lineEnd === -1 || close < lineEnd)) {
      blocks.push({
        kind: 'code',
        language: '',
        parts: close > bodyStart ? [content.slice(bodyStart, close)] : [],
        closed: true,
      })
      cursor = close + FENCE.length
      continue
    }
    if (lineEnd === -1) {
      pending = { kind: 'opener', text: content.slice(bodyStart) }
      break
    }
    blocks.push({
      kind: 'code',
      language: content.slice(bodyStart, lineEnd).trim(),
      parts: [],
      closed: false,
    })
    cursor = lineEnd + 1
    inFence = true
  }
  return { content, blocks, cursor, inFence, pending }
}

const LINE_BREAK_HTML = '<br />'

const HtmlBlockView = memo(function HtmlBlockView({ html }: { html: string }) {
  return html.endsWith(LINE_BREAK_HTML) ? (
    <div dangerouslySetInnerHTML={{ __html: html }} />
  ) : (
    <span dangerouslySetInnerHTML={{ __html: html }} />
  )
})

const CodePartView = memo(function CodePartView({ text }: { text: string }) {
  return <>{text}</>
})

const PlainCodeBlockView = memo(function PlainCodeBlockView({
  language,
  parts,
  tail,
}: {
  language: string
  parts: string[]
  tail: string
}) {
  return (
    <pre tabIndex={0} className="md-stream-pre min-w-0 max-w-full [overflow-wrap:normal]" data-lang={language || undefined}>
      <code>
        {parts.map((part, index) => (
          <CodePartView key={index} text={part} />
        ))}
        {tail}
      </code>
    </pre>
  )
})

const CustomCodeBlockView = memo(function CustomCodeBlockView({
  block,
  render,
}: {
  block: CodeBlock
  render: (block: StreamingCodeBlock) => ReactNode
}) {
  const code = useMemo(() => block.parts.join('').replace(/\r?\n$/, ''), [block])
  return <>{render({ code, language: block.language })}</>
})

export function StreamingMarkdownRenderer({ content, className, workDir, renderCodeBlock }: Props) {
  const stateRef = useRef<StreamState>(emptyState())
  stateRef.current = advance(stateRef.current, content)
  const { blocks, pending } = stateRef.current
  const lastIndex = blocks.length - 1
  const lastBlock = blocks[lastIndex]
  const continuesLine =
    lastBlock !== undefined &&
    lastBlock.kind === 'html' &&
    !lastBlock.html.endsWith(LINE_BREAK_HTML)
  const handleClick = useCallback(
    (event: React.MouseEvent<HTMLDivElement>) => {
      handleMarkdownPointerActivation(event, workDir)
    },
    [workDir],
  )
  const handleAuxClick = useCallback(
    (event: React.MouseEvent<HTMLDivElement>) => {
      if (event.button !== 1) return
      handleMarkdownPointerActivation(event, workDir)
    },
    [workDir],
  )
  return (
    <div
      className={`streaming-markdown ${className ?? ''}`.trim()}
      onClick={handleClick}
      onAuxClick={handleAuxClick}
    >
      {blocks.map((block, index) => {
        if (block.kind === 'html') return <HtmlBlockView key={index} html={block.html} />
        if (block.closed && renderCodeBlock) {
          return <CustomCodeBlockView key={index} block={block} render={renderCodeBlock} />
        }
        return (
          <PlainCodeBlockView
            key={index}
            language={block.language}
            parts={block.parts}
            tail={
              !block.closed && index === lastIndex && pending.kind === 'code' ? pending.text : ''
            }
          />
        )
      })}
      {pending.kind === 'html' ? (
        continuesLine ? (
          <span dangerouslySetInnerHTML={{ __html: pending.html }} />
        ) : (
          <div dangerouslySetInnerHTML={{ __html: pending.html }} />
        )
      ) : null}
      {pending.kind === 'opener' ? (
        <pre tabIndex={0} className="md-stream-pre min-w-0 max-w-full [overflow-wrap:normal]">
          <code>{pending.text}</code>
        </pre>
      ) : null}
    </div>
  )
}
