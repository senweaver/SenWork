// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useState } from 'react'
import { create } from 'zustand'

const STORAGE_KEY = 'sen.chat.expansion.v1'
const MAX_ENTRIES = 4000
const SAVE_DEBOUNCE_MS = 400

type PersistShape = {
  order: string[]
  values: Record<string, boolean>
}

function loadPersisted(): PersistShape {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return { order: [], values: {} }
    const parsed = JSON.parse(raw) as Partial<PersistShape>
    const values: Record<string, boolean> = {}
    const order: string[] = []
    if (parsed && Array.isArray(parsed.order) && parsed.values && typeof parsed.values === 'object') {
      for (const key of parsed.order) {
        if (typeof key !== 'string') continue
        const v = (parsed.values as Record<string, unknown>)[key]
        if (typeof v !== 'boolean') continue
        values[key] = v
        order.push(key)
      }
    }
    return { order: order.slice(-MAX_ENTRIES), values }
  } catch {
    return { order: [], values: {} }
  }
}

let saveTimer: ReturnType<typeof setTimeout> | null = null
let pendingSnapshot: (() => PersistShape) | null = null

function persistNow(): void {
  if (saveTimer !== null) {
    clearTimeout(saveTimer)
    saveTimer = null
  }
  const read = pendingSnapshot
  pendingSnapshot = null
  if (!read || typeof window === 'undefined') return
  try {
    const { order, values } = read()
    const trimmedValues: Record<string, boolean> = {}
    for (const key of order) {
      const v = values[key]
      if (typeof v === 'boolean') trimmedValues[key] = v
    }
    if (order.length === 0) {
      window.localStorage.removeItem(STORAGE_KEY)
    } else {
      window.localStorage.setItem(
        STORAGE_KEY,
        JSON.stringify({ order, values: trimmedValues }),
      )
    }
  } catch {
    return
  }
}

function schedulePersist(get: () => PersistShape) {
  pendingSnapshot = get
  if (saveTimer !== null) clearTimeout(saveTimer)
  saveTimer = setTimeout(persistNow, SAVE_DEBOUNCE_MS)
}

export function flushExpansionState(): void {
  if (pendingSnapshot === null) return
  persistNow()
}

if (typeof window !== 'undefined') {
  window.addEventListener('pagehide', flushExpansionState)
  window.addEventListener('beforeunload', flushExpansionState)
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') flushExpansionState()
    })
  }
}

type ExpansionState = PersistShape & {
  setExpanded: (key: string, expanded: boolean) => void
  clearScope: (scope: string) => void
}

const initial = typeof window === 'undefined' ? { order: [], values: {} } : loadPersisted()

export const useExpansionStore = create<ExpansionState>((set, get) => ({
  order: initial.order,
  values: initial.values,
  setExpanded: (key, expanded) => {
    if (!key) return
    const state = get()
    if (state.values[key] === expanded) return
    const order = state.order.filter((k) => k !== key)
    order.push(key)
    const values = { ...state.values, [key]: expanded }
    while (order.length > MAX_ENTRIES) {
      const dropped = order.shift()
      if (dropped !== undefined) delete values[dropped]
    }
    set({ order, values })
    schedulePersist(() => get())
  },
  clearScope: (scope) => {
    if (!scope) return
    const prefix = `${scope}::`
    const state = get()
    const order = state.order.filter((k) => !k.startsWith(prefix))
    if (order.length === state.order.length) return
    const values: Record<string, boolean> = {}
    for (const key of order) {
      const v = state.values[key]
      if (typeof v === 'boolean') values[key] = v
    }
    set({ order, values })
    schedulePersist(() => get())
  },
}))

export function expansionKey(scope: string | null | undefined, id: string): string {
  return `${scope && scope.length > 0 ? scope : 'global'}::${id}`
}

export function hashText(text: string): string {
  let h1 = 0x811c9dc5
  let h2 = 0x9e3779b1
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i)
    h1 = Math.imul(h1 ^ code, 0x01000193)
    h2 = Math.imul(h2 ^ code, 0x85ebca6b)
    h2 ^= h2 >>> 13
  }
  return `${(h1 >>> 0).toString(36)}-${(h2 >>> 0).toString(36)}-${text.length.toString(36)}`
}

export function contentExpansionId(kind: string, content: string): string {
  return `${kind}:${hashText(content.trim())}`
}

export function useExpansionState(
  scope: string | null | undefined,
  id: string | null | undefined,
  defaultValue: boolean,
): [boolean, (next: boolean | ((prev: boolean) => boolean)) => void] {
  const key = id ? expansionKey(scope, id) : ''
  const stored = useExpansionStore((s) => (key ? s.values[key] : undefined))
  const [unkeyedChoice, setUnkeyedChoice] = useState<boolean | undefined>(undefined)
  const choice = key ? stored : unkeyedChoice
  const value = typeof choice === 'boolean' ? choice : defaultValue
  const update = useCallback(
    (next: boolean | ((prev: boolean) => boolean)) => {
      if (!key) {
        setUnkeyedChoice((current) => {
          const prev = typeof current === 'boolean' ? current : defaultValue
          return typeof next === 'function' ? next(prev) : next
        })
        return
      }
      const current = useExpansionStore.getState().values[key]
      const prev = typeof current === 'boolean' ? current : defaultValue
      const resolved = typeof next === 'function' ? next(prev) : next
      useExpansionStore.getState().setExpanded(key, resolved)
    },
    [key, defaultValue],
  )
  return [value, update]
}
