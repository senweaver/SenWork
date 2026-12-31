// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

type Frame = {
  kind: 'object' | 'array'
  expect: 'key' | 'colon' | 'value' | 'next'
}

const LITERALS = ['true', 'false', 'null'] as const
const COMPLETE_NUMBER_RE = /^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$/
const DELIMITER_RE = /[\s,\]}:]/

function closersFor(stack: Frame[]): string {
  let out = ''
  for (let i = stack.length - 1; i >= 0; i--) {
    out += stack[i]!.kind === 'object' ? '}' : ']'
  }
  return out
}

function trimDanglingEscape(body: string): string {
  let out = body
  const unicode = /\\u[0-9a-fA-F]{0,3}$/.exec(out)
  if (unicode) out = out.slice(0, unicode.index)
  let slashes = 0
  for (let i = out.length - 1; i >= 0 && out[i] === '\\'; i--) slashes++
  if (slashes % 2 === 1) out = out.slice(0, -1)
  return out
}

function completeScalar(token: string): string | null {
  if (!token) return null
  for (const literal of LITERALS) {
    if (literal.startsWith(token)) return literal
  }
  if (COMPLETE_NUMBER_RE.test(token)) return token
  const trimmed = token.replace(/[.eE+-]+$/, '')
  if (trimmed && COMPLETE_NUMBER_RE.test(trimmed)) return trimmed
  return null
}

function completePartialJson(src: string): string | null {
  const stack: Frame[] = []
  let safeEnd = -1
  let safeClose = ''
  const n = src.length
  let i = 0

  const markSafe = (end: number) => {
    safeEnd = end
    safeClose = closersFor(stack)
  }
  const valueDone = () => {
    const top = stack[stack.length - 1]
    if (top) top.expect = 'next'
  }

  while (i < n) {
    const ch = src[i]!
    if (ch === ' ' || ch === '\n' || ch === '\r' || ch === '\t') {
      i++
      continue
    }
    const top = stack[stack.length - 1]
    if (ch === '{' || ch === '[') {
      if (top && top.expect !== 'value') break
      if (top) top.expect = 'next'
      stack.push({ kind: ch === '{' ? 'object' : 'array', expect: ch === '{' ? 'key' : 'value' })
      i++
      markSafe(i)
      continue
    }
    if (ch === '}' || ch === ']') {
      if (!top) break
      stack.pop()
      i++
      if (stack.length === 0) return src.slice(0, i)
      markSafe(i)
      continue
    }
    if (ch === ',') {
      if (!top || top.expect !== 'next') break
      top.expect = top.kind === 'object' ? 'key' : 'value'
      i++
      continue
    }
    if (ch === ':') {
      if (!top || top.expect !== 'colon') break
      top.expect = 'value'
      i++
      continue
    }
    if (ch === '"') {
      let j = i + 1
      let closed = false
      while (j < n) {
        const c = src[j]
        if (c === '\\') {
          j += 2
          continue
        }
        if (c === '"') {
          closed = true
          break
        }
        j++
      }
      const isKey = top?.kind === 'object' && top.expect === 'key'
      if (!closed) {
        if (isKey) break
        if (top && top.expect !== 'value') break
        const body = trimDanglingEscape(src.slice(i, n))
        return `${src.slice(0, i)}${body}"${closersFor(stack)}`
      }
      j++
      if (isKey) {
        top!.expect = 'colon'
      } else {
        if (top && top.expect !== 'value') break
        valueDone()
        if (stack.length === 0) return src.slice(0, j)
        markSafe(j)
      }
      i = j
      continue
    }
    let j = i
    while (j < n && !DELIMITER_RE.test(src[j]!)) j++
    const token = src.slice(i, j)
    if (top && top.expect !== 'value') break
    if (j >= n) {
      const completed = completeScalar(token)
      if (completed === null) break
      return `${src.slice(0, i)}${completed}${closersFor(stack)}`
    }
    if (completeScalar(token) !== token) break
    valueDone()
    if (stack.length === 0) return src.slice(0, j)
    markSafe(j)
    i = j
  }

  if (safeEnd < 0) return null
  return `${src.slice(0, safeEnd)}${safeClose}`
}

export function parsePartialJson(text: string): unknown {
  if (typeof text !== 'string') return undefined
  const trimmed = text.trim()
  if (!trimmed) return undefined
  try {
    return JSON.parse(trimmed)
  } catch {
    const repaired = completePartialJson(trimmed)
    if (repaired === null) return undefined
    try {
      return JSON.parse(repaired)
    } catch {
      return undefined
    }
  }
}
