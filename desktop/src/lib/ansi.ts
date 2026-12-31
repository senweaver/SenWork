// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

export type AnsiStyle = {
  fg?: string
  bg?: string
  bold?: boolean
  dim?: boolean
  italic?: boolean
  underline?: boolean
  inverse?: boolean
}

export type AnsiSegment = {
  text: string
  style: AnsiStyle | null
}

const ESCAPE_RE =
  /\u001b\[[0-?]*[ -/]*[@-~]|\u009b[0-?]*[ -/]*[@-~]|\u001b\][^\u0007\u001b]*(?:\u0007|\u001b\\)?|\u001b[PX^_][^\u001b]*(?:\u001b\\)?|\u001b[ -/]+[0-~]?|\u001b[0-~]?/g

const SGR_RE = /^(?:\u001b\[|\u009b)([0-9;:]*)m$/

const CONTROL_RE = /[\u0000-\u0008\u000b\u000c\u000e-\u001a\u001c-\u001f\u007f]/g

const BASE_COLORS: readonly string[] = [
  'var(--color-terminal-ansi-black)',
  'var(--color-terminal-danger)',
  'var(--color-terminal-accent)',
  'var(--color-terminal-warning)',
  'var(--color-terminal-ansi-blue)',
  'var(--color-terminal-ansi-magenta)',
  'var(--color-terminal-ansi-cyan)',
  'var(--color-terminal-fg)',
  'var(--color-terminal-muted)',
  'var(--color-terminal-ansi-bright-red)',
  'var(--color-terminal-ansi-bright-green)',
  'var(--color-terminal-ansi-bright-yellow)',
  'var(--color-terminal-ansi-bright-blue)',
  'var(--color-terminal-ansi-bright-magenta)',
  'var(--color-terminal-ansi-bright-cyan)',
  'var(--color-terminal-ansi-bright-white)',
]

const CUBE_LEVELS = [0, 95, 135, 175, 215, 255] as const

function hex2(n: number): string {
  return Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, '0')
}

function palette256(index: number): string | undefined {
  if (!Number.isFinite(index) || index < 0 || index > 255) return undefined
  if (index < 16) return BASE_COLORS[index]
  if (index < 232) {
    const n = index - 16
    const r = CUBE_LEVELS[Math.floor(n / 36) % 6] ?? 0
    const g = CUBE_LEVELS[Math.floor(n / 6) % 6] ?? 0
    const b = CUBE_LEVELS[n % 6] ?? 0
    return `#${hex2(r)}${hex2(g)}${hex2(b)}`
  }
  const level = 8 + (index - 232) * 10
  return `#${hex2(level)}${hex2(level)}${hex2(level)}`
}

function rgbColor(r: number | undefined, g: number | undefined, b: number | undefined): string | undefined {
  if (r === undefined || g === undefined || b === undefined) return undefined
  if (![r, g, b].every((v) => Number.isFinite(v))) return undefined
  return `#${hex2(r)}${hex2(g)}${hex2(b)}`
}

function isDefaultStyle(style: AnsiStyle): boolean {
  return (
    !style.fg &&
    !style.bg &&
    !style.bold &&
    !style.dim &&
    !style.italic &&
    !style.underline &&
    !style.inverse
  )
}

function sameStyle(a: AnsiStyle | null, b: AnsiStyle | null): boolean {
  if (a === b) return true
  if (!a || !b) return false
  return (
    a.fg === b.fg &&
    a.bg === b.bg &&
    a.bold === b.bold &&
    a.dim === b.dim &&
    a.italic === b.italic &&
    a.underline === b.underline &&
    a.inverse === b.inverse
  )
}

function applySgr(current: AnsiStyle, rawParams: string): AnsiStyle {
  const params = rawParams === '' ? [0] : rawParams.split(/[;:]/).map((p) => (p === '' ? 0 : Number(p)))
  let style: AnsiStyle = { ...current }
  for (let i = 0; i < params.length; i++) {
    const code = params[i] ?? 0
    if (code === 0) {
      style = {}
    } else if (code === 1) {
      style.bold = true
    } else if (code === 2) {
      style.dim = true
    } else if (code === 3) {
      style.italic = true
    } else if (code === 4) {
      style.underline = true
    } else if (code === 7) {
      style.inverse = true
    } else if (code === 22) {
      style.bold = false
      style.dim = false
    } else if (code === 23) {
      style.italic = false
    } else if (code === 24) {
      style.underline = false
    } else if (code === 27) {
      style.inverse = false
    } else if (code >= 30 && code <= 37) {
      style.fg = BASE_COLORS[code - 30]
    } else if (code === 39) {
      style.fg = undefined
    } else if (code >= 40 && code <= 47) {
      style.bg = BASE_COLORS[code - 40]
    } else if (code === 49) {
      style.bg = undefined
    } else if (code >= 90 && code <= 97) {
      style.fg = BASE_COLORS[code - 90 + 8]
    } else if (code >= 100 && code <= 107) {
      style.bg = BASE_COLORS[code - 100 + 8]
    } else if (code === 38 || code === 48) {
      const mode = params[i + 1]
      let color: string | undefined
      if (mode === 5) {
        color = palette256(params[i + 2] ?? -1)
        i += 2
      } else if (mode === 2) {
        const hasColorSpace = params.length - (i + 2) >= 4 && rawParams.includes(':')
        const offset = hasColorSpace ? i + 3 : i + 2
        color = rgbColor(params[offset], params[offset + 1], params[offset + 2])
        i = offset + 2
      }
      if (color) {
        if (code === 38) style.fg = color
        else style.bg = color
      }
    }
  }
  return style
}

export function collapseCarriageReturns(text: string): string {
  if (!text.includes('\r')) return text
  const normalized = text.replace(/\r\n/g, '\n')
  if (!normalized.includes('\r')) return normalized
  return normalized
    .split('\n')
    .map((line) => {
      if (!line.includes('\r')) return line
      const parts = line.split('\r')
      for (let i = parts.length - 1; i >= 0; i--) {
        const part = parts[i]!
        if (part.length > 0) return part
      }
      return ''
    })
    .join('\n')
}

export function hasAnsi(text: string): boolean {
  return text.includes('\u001b') || text.includes('\u009b')
}

export function stripAnsi(text: string): string {
  if (!text) return ''
  const collapsed = collapseCarriageReturns(text)
  const withoutEscapes = hasAnsi(collapsed) ? collapsed.replace(ESCAPE_RE, '') : collapsed
  return withoutEscapes.replace(CONTROL_RE, '')
}

export function parseAnsi(text: string): AnsiSegment[] {
  if (!text) return []
  const source = collapseCarriageReturns(text)
  if (!hasAnsi(source)) {
    const plain = source.replace(CONTROL_RE, '')
    return plain ? [{ text: plain, style: null }] : []
  }
  const segments: AnsiSegment[] = []
  let style: AnsiStyle = {}
  let cursor = 0
  const push = (chunk: string) => {
    const clean = chunk.replace(CONTROL_RE, '')
    if (!clean) return
    const snapshot = isDefaultStyle(style) ? null : { ...style }
    const last = segments[segments.length - 1]
    if (last && sameStyle(last.style, snapshot)) {
      last.text += clean
    } else {
      segments.push({ text: clean, style: snapshot })
    }
  }
  const re = new RegExp(ESCAPE_RE.source, 'g')
  let match: RegExpExecArray | null
  while ((match = re.exec(source)) !== null) {
    if (match.index > cursor) push(source.slice(cursor, match.index))
    const sgr = SGR_RE.exec(match[0])
    if (sgr) style = applySgr(style, sgr[1] ?? '')
    cursor = match.index + match[0].length
    if (match[0].length === 0) re.lastIndex++
  }
  if (cursor < source.length) push(source.slice(cursor))
  return segments
}
