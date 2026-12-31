// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { StateSnapshot } from 'react-virtuoso'

export type ChatScrollAnchor = {
  key: string
  stableKey: string | null
  index: number
  fromEnd: number
  offset: number
}

export type ChatScrollPosition = {
  atBottom: boolean
  firstKey: string | null
  firstStableKey: string | null
  count: number
  snapshot: StateSnapshot | null
  anchor: ChatScrollAnchor | null
  savedAt: number
}

export type ChatScrollRestore =
  | { kind: 'bottom' }
  | { kind: 'snapshot'; snapshot: StateSnapshot }
  | { kind: 'anchor'; index: number; offset: number }

export type StableKeyMatcher = (index: number, stableKey: string) => boolean

const STORAGE_KEY = 'sen.chat.scroll.v2'
const LEGACY_SESSION_STORAGE_KEY = 'sen.chat.scroll.v1'
const MAX_ENTRIES = 80
const MAX_PERSISTED_SNAPSHOT_RANGES = 600
const MAX_PERSISTED_CHARS = 600_000
const PERSIST_DEBOUNCE_MS = 500

const memory = new Map<string, ChatScrollPosition>()
let persistTimer: ReturnType<typeof setTimeout> | null = null
let dirty = false

function parseSnapshot(value: unknown): StateSnapshot | null {
  if (!value || typeof value !== 'object') return null
  const v = value as Record<string, unknown>
  if (typeof v.scrollTop !== 'number' || !Number.isFinite(v.scrollTop) || !Array.isArray(v.ranges)) {
    return null
  }
  const ranges: StateSnapshot['ranges'] = []
  for (const range of v.ranges) {
    if (!range || typeof range !== 'object') return null
    const r = range as Record<string, unknown>
    if (typeof r.startIndex !== 'number' || typeof r.size !== 'number') return null
    const endIndex =
      r.endIndex === null || r.endIndex === undefined
        ? Number.POSITIVE_INFINITY
        : typeof r.endIndex === 'number'
          ? r.endIndex
          : Number.NaN
    if (Number.isNaN(endIndex)) return null
    ranges.push({ startIndex: r.startIndex, endIndex, size: r.size })
  }
  return { ranges, scrollTop: v.scrollTop }
}

function parseAnchor(value: unknown): ChatScrollAnchor | null {
  if (!value || typeof value !== 'object') return null
  const v = value as Record<string, unknown>
  if (
    typeof v.key !== 'string' ||
    !v.key ||
    typeof v.index !== 'number' ||
    !Number.isInteger(v.index) ||
    v.index < 0 ||
    typeof v.offset !== 'number' ||
    !Number.isFinite(v.offset)
  ) {
    return null
  }
  return {
    key: v.key,
    stableKey: typeof v.stableKey === 'string' && v.stableKey ? v.stableKey : null,
    index: v.index,
    fromEnd:
      typeof v.fromEnd === 'number' && Number.isInteger(v.fromEnd) && v.fromEnd > 0 ? v.fromEnd : 0,
    offset: v.offset,
  }
}

function dropLegacySessionCopy(): void {
  try {
    window.sessionStorage.removeItem(LEGACY_SESSION_STORAGE_KEY)
  } catch {
    return
  }
}

function load(): void {
  if (typeof window === 'undefined') return
  dropLegacySessionCopy()
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return
    const parsed = JSON.parse(raw) as unknown
    if (!Array.isArray(parsed)) return
    const restored: Array<[string, ChatScrollPosition]> = []
    for (const item of parsed) {
      if (!Array.isArray(item) || item.length !== 2) continue
      const [key, value] = item as [unknown, unknown]
      if (typeof key !== 'string' || !value || typeof value !== 'object') continue
      const v = value as Record<string, unknown>
      restored.push([
        key,
        {
          atBottom: v.atBottom === true,
          firstKey: typeof v.firstKey === 'string' ? v.firstKey : null,
          firstStableKey:
            typeof v.firstStableKey === 'string' && v.firstStableKey ? v.firstStableKey : null,
          count: typeof v.count === 'number' && Number.isInteger(v.count) && v.count > 0 ? v.count : 0,
          snapshot: parseSnapshot(v.snapshot),
          anchor: parseAnchor(v.anchor),
          savedAt: typeof v.savedAt === 'number' ? v.savedAt : 0,
        },
      ])
    }
    restored.sort((a, b) => a[1].savedAt - b[1].savedAt)
    for (const [key, value] of restored.slice(-MAX_ENTRIES)) memory.set(key, value)
  } catch {
    memory.clear()
  }
}

function serializableEntry(
  position: ChatScrollPosition,
  keepSnapshot: boolean,
): ChatScrollPosition {
  const snapshot =
    keepSnapshot &&
    position.snapshot &&
    position.snapshot.ranges.length <= MAX_PERSISTED_SNAPSHOT_RANGES
      ? position.snapshot
      : null
  return { ...position, snapshot }
}

function persistNow(): void {
  if (persistTimer !== null) {
    clearTimeout(persistTimer)
    persistTimer = null
  }
  if (!dirty || typeof window === 'undefined') return
  dirty = false
  const newestFirst = Array.from(memory.entries())
    .sort((a, b) => b[1].savedAt - a[1].savedAt)
    .slice(0, MAX_ENTRIES)
  try {
    if (newestFirst.length === 0) {
      window.localStorage.removeItem(STORAGE_KEY)
      return
    }
    const kept: Array<[string, ChatScrollPosition]> = []
    let budget = MAX_PERSISTED_CHARS
    for (const [key, position] of newestFirst) {
      let entry: [string, ChatScrollPosition] = [key, serializableEntry(position, true)]
      let cost = JSON.stringify(entry).length
      if (cost > budget && entry[1].snapshot) {
        entry = [key, serializableEntry(position, false)]
        cost = JSON.stringify(entry).length
      }
      if (cost > budget) continue
      budget -= cost
      kept.push(entry)
    }
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(kept))
    } catch {
      const slim = kept
        .slice(0, Math.ceil(kept.length / 2))
        .map(([key, position]): [string, ChatScrollPosition] => [
          key,
          serializableEntry(position, false),
        ])
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(slim))
    }
  } catch {
    return
  }
}

function schedulePersist(): void {
  dirty = true
  if (persistTimer !== null) clearTimeout(persistTimer)
  persistTimer = setTimeout(persistNow, PERSIST_DEBOUNCE_MS)
}

load()

export function flushChatScrollMemory(): void {
  persistNow()
}

if (typeof window !== 'undefined') {
  window.addEventListener('pagehide', flushChatScrollMemory)
  window.addEventListener('beforeunload', flushChatScrollMemory)
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') flushChatScrollMemory()
    })
  }
}

function locateByStableKey(
  stableKey: string,
  count: number,
  hint: number,
  matchStable: StableKeyMatcher,
): number {
  const start = Math.min(count - 1, Math.max(0, hint))
  for (let radius = 0; radius < count; radius += 1) {
    const before = start - radius
    const after = start + radius
    if (before < 0 && after >= count) break
    if (before >= 0 && matchStable(before, stableKey)) return before
    if (radius > 0 && after < count && matchStable(after, stableKey)) return after
  }
  return -1
}

function locateAnchor(
  anchor: ChatScrollAnchor,
  keys: readonly string[],
  matchStable: StableKeyMatcher,
): number {
  const count = keys.length
  if (anchor.index < count && keys[anchor.index] === anchor.key) return anchor.index
  const byKey = keys.indexOf(anchor.key)
  if (byKey >= 0) return byKey
  if (!anchor.stableKey) return -1
  const hint = anchor.fromEnd > 0 ? count - anchor.fromEnd : anchor.index
  return locateByStableKey(anchor.stableKey, count, hint, matchStable)
}

export function planChatScrollRestore(
  position: ChatScrollPosition | undefined,
  keys: readonly string[],
  matchStable: StableKeyMatcher,
): ChatScrollRestore {
  const count = keys.length
  if (!position || position.atBottom || count === 0) return { kind: 'bottom' }
  const anchor = position.anchor
  const anchorIndex = anchor ? locateAnchor(anchor, keys, matchStable) : -1
  const sameStart =
    (position.firstKey !== null && position.firstKey === keys[0]) ||
    (position.firstStableKey !== null && matchStable(0, position.firstStableKey))
  const sameShape = sameStart && (position.count === 0 || count >= position.count)
  if (position.snapshot && sameShape && (!anchor || anchorIndex === anchor.index)) {
    return { kind: 'snapshot', snapshot: position.snapshot }
  }
  if (anchor && anchorIndex >= 0) {
    return { kind: 'anchor', index: anchorIndex, offset: anchor.offset }
  }
  if (anchor && anchor.fromEnd > 0 && anchor.fromEnd <= count) {
    return { kind: 'anchor', index: count - anchor.fromEnd, offset: 0 }
  }
  if (position.snapshot && sameShape) {
    return { kind: 'snapshot', snapshot: position.snapshot }
  }
  return { kind: 'bottom' }
}

export function rememberChatScroll(
  sessionId: string,
  position: Omit<ChatScrollPosition, 'savedAt'>,
): void {
  if (!sessionId) return
  memory.delete(sessionId)
  memory.set(sessionId, {
    atBottom: position.atBottom,
    firstKey: position.firstKey,
    firstStableKey: position.firstStableKey,
    count: position.count,
    snapshot: position.snapshot,
    anchor: position.anchor,
    savedAt: Date.now(),
  })
  while (memory.size > MAX_ENTRIES) {
    const oldest = memory.keys().next().value
    if (oldest === undefined) break
    memory.delete(oldest)
  }
  schedulePersist()
}

export function recallChatScroll(sessionId: string | null | undefined): ChatScrollPosition | undefined {
  if (!sessionId) return undefined
  return memory.get(sessionId)
}

export function forgetChatScroll(sessionId: string): void {
  if (!memory.delete(sessionId)) return
  schedulePersist()
}
