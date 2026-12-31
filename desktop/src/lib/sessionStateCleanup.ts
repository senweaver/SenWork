// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useSessionStore } from '../stores/sessionStore'
import { useExpansionStore } from '../stores/expansionStore'
import { clearInlineEditDrafts, useDraftStore } from '../stores/draftStore'
import { forgetChatScroll } from './chatScrollMemory'

type SessionEntry = { id: string }

function idsRemovedByFilter(
  previous: readonly SessionEntry[],
  next: readonly SessionEntry[],
): string[] {
  if (next.length >= previous.length) return []
  const removed: string[] = []
  let cursor = 0
  for (const entry of previous) {
    if (cursor < next.length && next[cursor] === entry) {
      cursor++
      continue
    }
    removed.push(entry.id)
  }
  return cursor === next.length ? removed : []
}

export function purgeSessionUiState(sessionId: string): void {
  if (!sessionId) return
  useExpansionStore.getState().clearScope(sessionId)
  useDraftStore.getState().clearDraft(sessionId)
  clearInlineEditDrafts(sessionId)
  forgetChatScroll(sessionId)
}

let installed = false

export function ensureSessionStateCleanup(): void {
  if (installed) return
  installed = true
  useSessionStore.subscribe((state, previous) => {
    if (state.sessions === previous.sessions) return
    const removed = idsRemovedByFilter(previous.sessions, state.sessions)
    for (const id of removed) purgeSessionUiState(id)
  })
}
