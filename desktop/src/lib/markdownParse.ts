// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import katex from 'katex'
import { marked, type Token, type Tokens } from 'marked'
import { normalizeCodeLanguage } from './mermaidDetect'

export type CodeBlock = {
  id: string
  code: string
  language: string | undefined
}

export type ParsedMarkdown = {
  html: string
  blocks: string[]
  codeBlocks: CodeBlock[]
}

const renderer = new marked.Renderer()

let activeCodeBlockSink: CodeBlock[] | null = null

renderer.code = function ({ text, lang }: Tokens.Code) {
  const sink = activeCodeBlockSink
  if (!sink) {
    const escaped = text.replace(
      /[<&]/g,
      (ch) => (ch === '<' ? '&lt;' : '&amp;'),
    )
    return `<pre><code>${escaped}</code></pre>`
  }
  const id = `cb-${sink.length}`
  sink.push({
    id,
    code: text,
    language: normalizeCodeLanguage(lang || undefined) || undefined,
  })
  return `<div data-codeblock-id="${id}"></div>`
}

function renderKatex(source: string, displayMode: boolean): string {
  try {
    return katex.renderToString(source, {
      throwOnError: false,
      displayMode,
      trust: false,
      output: 'html',
      strict: 'warn',
    })
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err)
    const safe = message.replace(/[<&]/g, (ch) => (ch === '<' ? '&lt;' : '&amp;'))
    return `<span class="katex-error" title="${safe}">${safe}</span>`
  }
}

const BLOCK_MATH_RE = /^\$\$([\s\S]+?)\$\$(?:\n|$)/
const INLINE_MATH_RE = /^\$(?![\s$])((?:\\[^\n]|[^\\$\n])+?)(?<![\s\\])\$(?![\w{$])/
const WORDISH_CHAR_RE = /[\w\\$]/

const blockMathExtension = {
  name: 'blockMath',
  level: 'block' as const,
  start(src: string) {
    const idx = src.indexOf('$$')
    return idx >= 0 ? idx : undefined
  },
  tokenizer(src: string) {
    const match = BLOCK_MATH_RE.exec(src)
    if (!match) return undefined
    const text = match[1]?.trim() ?? ''
    if (!text) return undefined
    return {
      type: 'blockMath',
      raw: match[0],
      text,
    }
  },
  renderer(token: { text: string }) {
    return `<div class="md-math-block">${renderKatex(token.text, true)}</div>`
  },
}

function previousInlineChar(tokens: Token[] | undefined): string {
  if (!tokens || tokens.length === 0) return ''
  const last = tokens[tokens.length - 1]
  const raw = last && typeof last.raw === 'string' ? last.raw : ''
  return raw.length > 0 ? raw.charAt(raw.length - 1) : ''
}

const inlineMathExtension = {
  name: 'inlineMath',
  level: 'inline' as const,
  start(src: string) {
    const idx = src.indexOf('$')
    return idx >= 0 ? idx : undefined
  },
  tokenizer(src: string, tokens: Token[]) {
    if (src.startsWith('$$')) return undefined
    const prev = previousInlineChar(tokens)
    if (prev && WORDISH_CHAR_RE.test(prev)) return undefined
    const match = INLINE_MATH_RE.exec(src)
    if (!match) return undefined
    const text = match[1]?.trim() ?? ''
    if (!text) return undefined
    return {
      type: 'inlineMath',
      raw: match[0],
      text,
    }
  },
  renderer(token: { text: string }) {
    return `<span class="md-math-inline">${renderKatex(token.text, false)}</span>`
  },
}

marked.setOptions({
  breaks: true,
  gfm: true,
})
marked.use({ renderer })
marked.use({
  extensions: [blockMathExtension, inlineMathExtension],
})

export function parseMarkdown(content: string): ParsedMarkdown {
  const sink: CodeBlock[] = []
  const previousSink = activeCodeBlockSink
  activeCodeBlockSink = sink
  try {
    const tokens = marked.lexer(content)
    const parser = new marked.Parser()
    const blocks: string[] = []
    let hasRawHtml = false
    for (const token of tokens) {
      if (token.type === 'html') hasRawHtml = true
      const chunk = parser.parse([token])
      if (chunk) blocks.push(chunk)
    }
    const html = blocks.join('')
    return { html, blocks: hasRawHtml ? [html] : blocks, codeBlocks: sink }
  } finally {
    activeCodeBlockSink = previousSink
  }
}
