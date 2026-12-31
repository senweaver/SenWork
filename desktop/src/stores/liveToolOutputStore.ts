// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'

const MAX_LIVE_OUTPUT_CHARS = 256 * 1024
const LINE_ALIGN_WINDOW_CHARS = 4096
const FLUSH_INTERVAL_MS = 50

type LiveToolOutputState = {
  outputs: Record<string, string>
  applyChunks: (chunks: ReadonlyMap<string, string>) => void
  clearTool: (sessionId: string, toolUseId: string) => void
  clearSession: (sessionId: string) => void
}

function outputKey(sessionId: string, toolUseId: string): string {
  return `${sessionId}\u0000${toolUseId}`
}

function sessionPrefix(sessionId: string): string {
  return `${sessionId}\u0000`
}

function capOutput(text: string): string {
  if (text.length <= MAX_LIVE_OUTPUT_CHARS) return text
  const cut = text.length - MAX_LIVE_OUTPUT_CHARS
  const nl = text.indexOf('\n', cut)
  if (nl >= 0 && nl - cut <= LINE_ALIGN_WINDOW_CHARS) return text.slice(nl + 1)
  return text.slice(cut)
}

const STDERR_TINT_OPEN = '\u001b[31m'
const STDERR_TINT_CLOSE = '\u001b[39m'
const SGR_SEQUENCE_RE = /\u001b\[([0-9;:]*)m/g
const LINE_BREAK_SPLIT_RE = /(\r\n|\n|\r)/
const INCOMPLETE_ESCAPE_TAIL_RE = /\u001b(?:\[[0-9;:]*)?$/

function sgrRestoresDefaultForeground(rawParams: string): boolean {
  const params =
    rawParams === '' ? [0] : rawParams.split(/[;:]/).map((p) => (p === '' ? 0 : Number(p)))
  let restored = false
  for (let i = 0; i < params.length; i++) {
    const code = params[i] ?? 0
    if (code === 0 || code === 39) {
      restored = true
    } else if ((code >= 30 && code <= 37) || (code >= 90 && code <= 97)) {
      restored = false
    } else if (code === 38 || code === 48) {
      if (code === 38) restored = false
      const mode = params[i + 1]
      i += mode === 5 ? 2 : mode === 2 ? 4 : 0
    }
  }
  return restored
}

export function tintStderrChunk(text: string): string {
  if (!text) return text
  return text
    .split(LINE_BREAK_SPLIT_RE)
    .map((part) => {
      if (part === '' || part === '\n' || part === '\r' || part === '\r\n') return part
      const body = part.includes('\u001b[')
        ? part.replace(SGR_SEQUENCE_RE, (sequence: string, params: string) =>
            sgrRestoresDefaultForeground(params) ? `${sequence}${STDERR_TINT_OPEN}` : sequence,
          )
        : part
      return `${STDERR_TINT_OPEN}${body}${STDERR_TINT_CLOSE}`
    })
    .join('')
}

const pendingChunks = new Map<string, string>()
const stderrEscapeCarry = new Map<string, string>()
let flushTimer: ReturnType<typeof setTimeout> | null = null

function flushPendingChunks(): void {
  flushTimer = null
  if (pendingChunks.size === 0) return
  const batch = new Map(pendingChunks)
  pendingChunks.clear()
  useLiveToolOutputStore.getState().applyChunks(batch)
}

function dropPending(predicate: (key: string) => boolean): void {
  for (const key of Array.from(pendingChunks.keys())) {
    if (predicate(key)) pendingChunks.delete(key)
  }
}

export const useLiveToolOutputStore = create<LiveToolOutputState>((set) => ({
  outputs: {},

  applyChunks: (chunks) => {
    set((s) => {
      const outputs = { ...s.outputs }
      for (const [key, text] of chunks) {
        outputs[key] = capOutput(`${outputs[key] ?? ''}${text}`)
      }
      return { outputs }
    })
  },

  clearTool: (sessionId, toolUseId) => {
    const key = outputKey(sessionId, toolUseId)
    pendingChunks.delete(key)
    stderrEscapeCarry.delete(key)
    set((s) => {
      if (!(key in s.outputs)) return s
      const outputs = { ...s.outputs }
      delete outputs[key]
      return { outputs }
    })
  },

  clearSession: (sessionId) => {
    const prefix = sessionPrefix(sessionId)
    dropPending((key) => key.startsWith(prefix))
    for (const key of Array.from(stderrEscapeCarry.keys())) {
      if (key.startsWith(prefix)) stderrEscapeCarry.delete(key)
    }
    set((s) => {
      const keys = Object.keys(s.outputs).filter((key) => key.startsWith(prefix))
      if (keys.length === 0) return s
      const outputs = { ...s.outputs }
      for (const key of keys) delete outputs[key]
      return { outputs }
    })
  },
}))

export function appendLiveToolOutput(sessionId: string, toolUseId: string, text: string): void {
  if (!sessionId || !toolUseId || !text) return
  const key = outputKey(sessionId, toolUseId)
  pendingChunks.set(key, capOutput(`${pendingChunks.get(key) ?? ''}${text}`))
  if (flushTimer === null) {
    flushTimer = setTimeout(flushPendingChunks, FLUSH_INTERVAL_MS)
  }
}

export function appendLiveToolStderr(sessionId: string, toolUseId: string, text: string): void {
  if (!sessionId || !toolUseId || !text) return
  const key = outputKey(sessionId, toolUseId)
  let chunk = `${stderrEscapeCarry.get(key) ?? ''}${text}`
  stderrEscapeCarry.delete(key)
  const tail = INCOMPLETE_ESCAPE_TAIL_RE.exec(chunk)
  if (tail) {
    stderrEscapeCarry.set(key, tail[0])
    chunk = chunk.slice(0, tail.index)
  }
  if (chunk) appendLiveToolOutput(sessionId, toolUseId, tintStderrChunk(chunk))
}

export function useLiveToolOutput(
  sessionId: string | null | undefined,
  toolUseId: string,
): string | undefined {
  return useLiveToolOutputStore((s) =>
    sessionId && toolUseId ? s.outputs[outputKey(sessionId, toolUseId)] : undefined,
  )
}
