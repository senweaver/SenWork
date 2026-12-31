// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import { hashText } from './expansionStore'

export type DraftAttachment = {
  type: 'image' | 'file'
  name: string
  path?: string
  mimeType?: string
  data?: string
}

export type ComposerDraft = {
  text: string
  attachments: DraftAttachment[]
  updatedAt: number
}

export const NEW_SESSION_DRAFT_KEY = '__new_session__'

const STORAGE_KEY = 'sen.composer.drafts.v1'
const MAX_DRAFTS = 120
const MAX_INLINE_DATA_CHARS = 512 * 1024
const MAX_TOTAL_INLINE_DATA_CHARS = 3 * 1024 * 1024
const PERSIST_DEBOUNCE_MS = 450

function isDraftAttachment(value: unknown): value is DraftAttachment {
  if (!value || typeof value !== 'object') return false
  const v = value as Record<string, unknown>
  return (
    (v.type === 'image' || v.type === 'file') &&
    typeof v.name === 'string' &&
    (v.path === undefined || typeof v.path === 'string') &&
    (v.mimeType === undefined || typeof v.mimeType === 'string') &&
    (v.data === undefined || typeof v.data === 'string')
  )
}

function isRestorable(attachment: DraftAttachment): boolean {
  return Boolean(attachment.data || attachment.path)
}

function isEmptyDraft(text: string, attachments: DraftAttachment[]): boolean {
  return text.length === 0 && attachments.length === 0
}

function mostRecentDraftEntries(
  drafts: Record<string, ComposerDraft>,
): Array<[string, ComposerDraft]> {
  return Object.entries(drafts)
    .sort((a, b) => b[1].updatedAt - a[1].updatedAt)
    .slice(0, MAX_DRAFTS)
}

function capDraftCount(drafts: Record<string, ComposerDraft>): Record<string, ComposerDraft> {
  if (Object.keys(drafts).length <= MAX_DRAFTS) return drafts
  const out: Record<string, ComposerDraft> = {}
  for (const [key, draft] of mostRecentDraftEntries(drafts)) out[key] = draft
  return out
}

function loadPersisted(): Record<string, ComposerDraft> {
  if (typeof window === 'undefined') return {}
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return {}
    const parsed = JSON.parse(raw) as unknown
    if (!parsed || typeof parsed !== 'object') return {}
    const out: Record<string, ComposerDraft> = {}
    for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
      if (!value || typeof value !== 'object') continue
      const v = value as Record<string, unknown>
      const text = typeof v.text === 'string' ? v.text : ''
      const attachments = Array.isArray(v.attachments)
        ? v.attachments.filter(isDraftAttachment).filter(isRestorable)
        : []
      if (isEmptyDraft(text, attachments)) continue
      out[key] = {
        text,
        attachments,
        updatedAt: typeof v.updatedAt === 'number' ? v.updatedAt : 0,
      }
    }
    return capDraftCount(out)
  } catch {
    return {}
  }
}

function compactForStorage(drafts: Record<string, ComposerDraft>): Record<string, ComposerDraft> {
  const entries = mostRecentDraftEntries(drafts)
  let inlineBudget = MAX_TOTAL_INLINE_DATA_CHARS
  const out: Record<string, ComposerDraft> = {}
  for (const [key, draft] of entries) {
    const attachments: DraftAttachment[] = []
    for (const attachment of draft.attachments) {
      const compact: DraftAttachment = { type: attachment.type, name: attachment.name }
      if (attachment.path) compact.path = attachment.path
      if (attachment.mimeType) compact.mimeType = attachment.mimeType
      const data = attachment.data
      if (data && data.length <= MAX_INLINE_DATA_CHARS && data.length <= inlineBudget) {
        compact.data = data
        inlineBudget -= data.length
      }
      if (isRestorable(compact)) attachments.push(compact)
    }
    if (isEmptyDraft(draft.text, attachments)) continue
    out[key] = { text: draft.text, attachments, updatedAt: draft.updatedAt }
  }
  return out
}

let persistTimer: ReturnType<typeof setTimeout> | null = null

function writeNow(drafts: Record<string, ComposerDraft>): void {
  if (typeof window === 'undefined') return
  try {
    const compact = compactForStorage(drafts)
    if (Object.keys(compact).length === 0) {
      window.localStorage.removeItem(STORAGE_KEY)
    } else {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(compact))
    }
  } catch {
    return
  }
}

type DraftState = {
  drafts: Record<string, ComposerDraft>
  setDraft: (key: string, text: string, attachments: DraftAttachment[]) => void
  clearDraft: (key: string) => void
  getDraft: (key: string) => ComposerDraft | undefined
  flush: () => void
}

export const useDraftStore = create<DraftState>((set, get) => {
  const schedulePersist = () => {
    if (persistTimer !== null) clearTimeout(persistTimer)
    persistTimer = setTimeout(() => {
      persistTimer = null
      writeNow(get().drafts)
    }, PERSIST_DEBOUNCE_MS)
  }

  return {
    drafts: loadPersisted(),
    setDraft: (key, text, attachments) => {
      if (!key) return
      const current = get().drafts[key]
      if (isEmptyDraft(text, attachments)) {
        if (!current) return
        const next = { ...get().drafts }
        delete next[key]
        set({ drafts: next })
        schedulePersist()
        return
      }
      if (
        current &&
        current.text === text &&
        current.attachments.length === attachments.length &&
        current.attachments.every((a, i) => {
          const b = attachments[i]
          return (
            !!b &&
            a.type === b.type &&
            a.name === b.name &&
            a.path === b.path &&
            a.data === b.data &&
            a.mimeType === b.mimeType
          )
        })
      ) {
        return
      }
      set({
        drafts: capDraftCount({
          ...get().drafts,
          [key]: { text, attachments, updatedAt: Date.now() },
        }),
      })
      schedulePersist()
    },
    clearDraft: (key) => {
      if (!key || !get().drafts[key]) return
      const next = { ...get().drafts }
      delete next[key]
      set({ drafts: next })
      schedulePersist()
    },
    getDraft: (key) => (key ? get().drafts[key] : undefined),
    flush: () => {
      if (persistTimer !== null) {
        clearTimeout(persistTimer)
        persistTimer = null
      }
      writeNow(get().drafts)
    },
  }
})

export type InlineEditDraft = {
  sessionId: string
  userMessageIndex: number
  originalSignature: string
  text: string
  updatedAt: number
}

const EDIT_STORAGE_KEY = 'sen.chat.inlineEditDrafts.v1'
const MAX_EDIT_DRAFTS = 60
const MAX_PERSISTED_EDIT_CHARS = 400_000
const EDIT_PERSIST_DEBOUNCE_MS = 350

const editDrafts = new Map<string, InlineEditDraft>()
let editPersistTimer: ReturnType<typeof setTimeout> | null = null
let editDraftsDirty = false

function editDraftKey(sessionId: string, userMessageIndex: number): string {
  return `${sessionId}\u0000${userMessageIndex}`
}

function loadEditDrafts(): void {
  if (typeof window === 'undefined') return
  try {
    const raw = window.localStorage.getItem(EDIT_STORAGE_KEY)
    if (!raw) return
    const parsed = JSON.parse(raw) as unknown
    if (!Array.isArray(parsed)) return
    const restored: InlineEditDraft[] = []
    for (const item of parsed) {
      if (!item || typeof item !== 'object') continue
      const v = item as Record<string, unknown>
      if (
        typeof v.sessionId !== 'string' ||
        !v.sessionId ||
        typeof v.userMessageIndex !== 'number' ||
        !Number.isInteger(v.userMessageIndex) ||
        v.userMessageIndex < 0 ||
        typeof v.originalSignature !== 'string' ||
        typeof v.text !== 'string'
      ) {
        continue
      }
      restored.push({
        sessionId: v.sessionId,
        userMessageIndex: v.userMessageIndex,
        originalSignature: v.originalSignature,
        text: v.text,
        updatedAt: typeof v.updatedAt === 'number' ? v.updatedAt : 0,
      })
    }
    restored.sort((a, b) => a.updatedAt - b.updatedAt)
    for (const draft of restored.slice(-MAX_EDIT_DRAFTS)) {
      editDrafts.set(editDraftKey(draft.sessionId, draft.userMessageIndex), draft)
    }
  } catch {
    editDrafts.clear()
  }
}

function writeEditDraftsNow(): void {
  if (editPersistTimer !== null) {
    clearTimeout(editPersistTimer)
    editPersistTimer = null
  }
  if (!editDraftsDirty || typeof window === 'undefined') return
  editDraftsDirty = false
  try {
    const newestFirst = Array.from(editDrafts.values()).sort((a, b) => b.updatedAt - a.updatedAt)
    const kept: InlineEditDraft[] = []
    let budget = MAX_PERSISTED_EDIT_CHARS
    for (const draft of newestFirst) {
      if (draft.text.length > budget) continue
      budget -= draft.text.length
      kept.push(draft)
    }
    if (kept.length === 0) {
      window.localStorage.removeItem(EDIT_STORAGE_KEY)
    } else {
      window.localStorage.setItem(EDIT_STORAGE_KEY, JSON.stringify(kept))
    }
  } catch {
    return
  }
}

function scheduleEditDraftPersist(): void {
  editDraftsDirty = true
  if (editPersistTimer !== null) clearTimeout(editPersistTimer)
  editPersistTimer = setTimeout(writeEditDraftsNow, EDIT_PERSIST_DEBOUNCE_MS)
}

loadEditDrafts()

export function saveInlineEditDraft(
  sessionId: string,
  userMessageIndex: number,
  original: string,
  text: string,
): void {
  if (!sessionId || userMessageIndex < 0) return
  const key = editDraftKey(sessionId, userMessageIndex)
  if (text === original) {
    if (editDrafts.delete(key)) scheduleEditDraftPersist()
    return
  }
  const previous = editDrafts.get(key)
  const originalSignature = hashText(original)
  if (previous && previous.text === text && previous.originalSignature === originalSignature) return
  editDrafts.delete(key)
  editDrafts.set(key, {
    sessionId,
    userMessageIndex,
    originalSignature,
    text,
    updatedAt: Date.now(),
  })
  while (editDrafts.size > MAX_EDIT_DRAFTS) {
    const oldest = editDrafts.keys().next().value
    if (oldest === undefined) break
    editDrafts.delete(oldest)
  }
  scheduleEditDraftPersist()
}

export function recallInlineEditDraft(
  sessionId: string,
  userMessageIndex: number,
  original: string,
): string | undefined {
  if (!sessionId || userMessageIndex < 0) return undefined
  const key = editDraftKey(sessionId, userMessageIndex)
  const draft = editDrafts.get(key)
  if (!draft) return undefined
  if (draft.originalSignature !== hashText(original)) {
    editDrafts.delete(key)
    scheduleEditDraftPersist()
    return undefined
  }
  return draft.text
}

export function clearInlineEditDraft(sessionId: string, userMessageIndex: number): void {
  if (!sessionId) return
  if (editDrafts.delete(editDraftKey(sessionId, userMessageIndex))) scheduleEditDraftPersist()
}

export function clearInlineEditDrafts(sessionId: string): void {
  if (!sessionId) return
  let removed = false
  for (const [key, draft] of Array.from(editDrafts.entries())) {
    if (draft.sessionId !== sessionId) continue
    editDrafts.delete(key)
    removed = true
  }
  if (removed) scheduleEditDraftPersist()
}

export function listInlineEditDrafts(sessionId: string): InlineEditDraft[] {
  if (!sessionId) return []
  const out: InlineEditDraft[] = []
  for (const draft of editDrafts.values()) {
    if (draft.sessionId === sessionId) out.push(draft)
  }
  return out.sort((a, b) => b.updatedAt - a.updatedAt)
}

export function inlineEditDraftMatches(draft: InlineEditDraft, original: string): boolean {
  return draft.originalSignature === hashText(original)
}

if (typeof window !== 'undefined') {
  const flushDrafts = () => {
    if (persistTimer !== null) useDraftStore.getState().flush()
    writeEditDraftsNow()
  }
  window.addEventListener('pagehide', flushDrafts)
  window.addEventListener('beforeunload', flushDrafts)
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') flushDrafts()
    })
  }
}
