// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { CSSProperties } from 'react'
import { Prism, normalizeTokens, type PrismGrammar } from 'prism-react-renderer'

export type SyntaxToken = {
  content: string
  types: string[]
}

const MAX_TOKENIZE_CHARS = 60_000
const MAX_TOKENIZE_LINES = 4_000
const MAX_TOKENIZE_LINE_CHARS = 3_000

const EXT_TO_PRISM: Record<string, string> = {
  ts: 'typescript',
  mts: 'typescript',
  cts: 'typescript',
  tsx: 'tsx',
  js: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  jsx: 'jsx',
  py: 'python',
  pyi: 'python',
  pyw: 'python',
  rb: 'python',
  rs: 'rust',
  go: 'go',
  java: 'clike',
  cs: 'clike',
  php: 'clike',
  scala: 'clike',
  dart: 'clike',
  groovy: 'clike',
  gradle: 'clike',
  kt: 'kotlin',
  kts: 'kotlin',
  swift: 'swift',
  c: 'c',
  h: 'c',
  cc: 'cpp',
  cpp: 'cpp',
  cxx: 'cpp',
  hpp: 'cpp',
  hh: 'cpp',
  hxx: 'cpp',
  m: 'objectivec',
  mm: 'objectivec',
  json: 'json',
  jsonc: 'json',
  json5: 'json',
  ipynb: 'json',
  yaml: 'yaml',
  yml: 'yaml',
  toml: 'yaml',
  ini: 'yaml',
  cfg: 'yaml',
  conf: 'yaml',
  properties: 'yaml',
  md: 'markdown',
  mdx: 'markdown',
  markdown: 'markdown',
  css: 'css',
  scss: 'css',
  sass: 'css',
  less: 'css',
  html: 'markup',
  htm: 'markup',
  xml: 'markup',
  svg: 'markup',
  vue: 'markup',
  svelte: 'markup',
  xaml: 'markup',
  csproj: 'markup',
  sql: 'sql',
  graphql: 'graphql',
  gql: 'graphql',
  coffee: 'coffeescript',
}

const FILENAME_TO_PRISM: Record<string, string> = {
  'cargo.lock': 'yaml',
  'pipfile': 'yaml',
  'tsconfig.json': 'json',
  'package.json': 'json',
}

const STYLE_BY_TYPE: Record<string, CSSProperties> = {
  comment: { color: 'var(--color-code-comment)', fontStyle: 'italic' },
  prolog: { color: 'var(--color-code-comment)', fontStyle: 'italic' },
  doctype: { color: 'var(--color-code-comment)', fontStyle: 'italic' },
  cdata: { color: 'var(--color-code-comment)', fontStyle: 'italic' },
  string: { color: 'var(--color-code-string)' },
  char: { color: 'var(--color-code-string)' },
  'attr-value': { color: 'var(--color-code-string)' },
  'template-string': { color: 'var(--color-code-string)' },
  url: { color: 'var(--color-code-string)' },
  keyword: { color: 'var(--color-code-keyword)' },
  selector: { color: 'var(--color-code-keyword)' },
  important: { color: 'var(--color-code-keyword)' },
  atrule: { color: 'var(--color-code-keyword)' },
  tag: { color: 'var(--color-code-keyword)' },
  function: { color: 'var(--color-code-function)' },
  'function-variable': { color: 'var(--color-code-function)' },
  number: { color: 'var(--color-code-number)' },
  boolean: { color: 'var(--color-code-number)' },
  punctuation: { color: 'var(--color-code-punctuation)' },
  property: { color: 'var(--color-code-property)' },
  'attr-name': { color: 'var(--color-code-property)' },
  key: { color: 'var(--color-code-property)' },
  builtin: { color: 'var(--color-code-type)' },
  'class-name': { color: 'var(--color-code-type)' },
  constant: { color: 'var(--color-code-type)' },
  symbol: { color: 'var(--color-code-type)' },
  namespace: { color: 'var(--color-code-type)' },
  macro: { color: 'var(--color-code-type)' },
  regex: { color: 'var(--color-primary-container)' },
  inserted: { color: 'var(--color-code-inserted)' },
  deleted: { color: 'var(--color-code-deleted)' },
  bold: { fontWeight: 600 },
  italic: { fontStyle: 'italic' },
}

export function prismLanguageForPath(path: string): string | null {
  if (!path) return null
  const base = (path.replace(/\\/g, '/').split('/').pop() ?? path).toLowerCase()
  const byName = FILENAME_TO_PRISM[base]
  if (byName) return byName
  const dot = base.lastIndexOf('.')
  if (dot < 0) return null
  return EXT_TO_PRISM[base.slice(dot + 1)] ?? null
}

function grammarFor(language: string | null): PrismGrammar | null {
  if (!language) return null
  const languages = Prism.languages as unknown as Record<string, PrismGrammar | undefined>
  return languages[language] ?? null
}

export function tokenizeLines(code: string, language: string | null): SyntaxToken[][] | null {
  const grammar = grammarFor(language)
  if (!grammar) return null
  if (code.length > MAX_TOKENIZE_CHARS) return null
  let lineStart = 0
  let lines = 1
  for (let i = 0; i < code.length; i++) {
    if (code.charCodeAt(i) === 10) {
      if (i - lineStart > MAX_TOKENIZE_LINE_CHARS) return null
      lineStart = i + 1
      lines++
      if (lines > MAX_TOKENIZE_LINES) return null
    }
  }
  if (code.length - lineStart > MAX_TOKENIZE_LINE_CHARS) return null
  try {
    const tokens = Prism.tokenize(code, grammar)
    return normalizeTokens(tokens).map((line) =>
      line
        .filter((token) => !token.empty || token.content.length > 0)
        .map((token) => ({ content: token.content, types: token.types })),
    )
  } catch {
    return null
  }
}

export function tokenStyle(types: readonly string[]): CSSProperties | undefined {
  for (let i = types.length - 1; i >= 0; i--) {
    const style = STYLE_BY_TYPE[types[i]!]
    if (style) return style
  }
  return undefined
}
