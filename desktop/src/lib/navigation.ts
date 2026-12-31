// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useRef } from 'react'
import { create } from 'zustand'
import { t, type TranslationKey } from '../i18n'
import { useTabStore, type PageId } from '../stores/tabStore'

type FocusEntry = { id: string; nonce: number }

type PageFocusStore = {
  focus: Partial<Record<PageId, FocusEntry>>
  setFocus: (page: PageId, id: string) => void
  clearFocus: (page: PageId) => void
}

let nonce = 0

export const usePageFocusStore = create<PageFocusStore>((set) => ({
  focus: {},
  setFocus: (page, id) => set((s) => ({ focus: { ...s.focus, [page]: { id, nonce: ++nonce } } })),
  clearFocus: (page) =>
    set((s) => {
      if (!s.focus[page]) return s
      const next = { ...s.focus }
      delete next[page]
      return { focus: next }
    }),
}))

const PAGE_TITLE_KEYS: Record<PageId, TranslationKey> = {
  projects: 'nav.projects',
  experts: 'nav.experts',
  skills: 'nav.skills',
  knowledge: 'nav.knowledge',
  library: 'nav.library',
  studio: 'nav.studio',
  assistants: 'nav.assistants',
  resources: 'nav.resources',
  discover: 'nav.discover',
  plugins: 'nav.plugins',
}

export function openWorkCenter(detail: 'assistants' | 'resources' | 'discover', options?: { connectorsFor: string }): void {
  if (detail === 'resources') {
    const { activeTabId, tabs } = useTabStore.getState()
    const session = tabs.find((tab) => tab.sessionId === (options?.connectorsFor ?? activeTabId) && tab.type === 'session' && !tab.sessionId.startsWith('__') && !tab.sessionId.startsWith('team-member:'))
    if (session) {
      openPage(detail, `${options ? 'connectors' : 'session'}:${session.sessionId}`)
      return
    }
  }
  openPage(detail)
}

export function openPage(page: PageId, focusId?: string): void {
  if (page === 'knowledge') {
    usePageFocusStore.getState().setFocus('knowledge', focusId ?? '')
    page = 'library'
  } else if (focusId) {
    usePageFocusStore.getState().setFocus(page, focusId)
  }
  useTabStore.getState().openPage(page, t(PAGE_TITLE_KEYS[page]))
}

export function usePageFocus(page: PageId, apply: (id: string) => void, enabled = true): void {
  const entry = usePageFocusStore((s) => s.focus[page])
  const applyRef = useRef(apply)
  applyRef.current = apply
  useEffect(() => {
    if (!enabled || !entry) return
    applyRef.current(entry.id)
    usePageFocusStore.getState().clearFocus(page)
  }, [enabled, entry, page])
}
