// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import {
  knowledgeBasesApi,
  type EmbeddingStatus,
  type KnowledgeBaseSummary,
} from '../api/knowledgeBases'

type KnowledgeBaseStore = {
  bases: KnowledgeBaseSummary[]
  embedding: EmbeddingStatus | null
  loaded: boolean
  loading: boolean
  error: string | null
  fetch: (force?: boolean) => Promise<void>
  upsert: (base: KnowledgeBaseSummary) => void
  drop: (id: string) => void
}

let inflight: Promise<void> | null = null

export const useKnowledgeBaseStore = create<KnowledgeBaseStore>((set, get) => ({
  bases: [],
  embedding: null,
  loaded: false,
  loading: false,
  error: null,

  fetch: async (force = false) => {
    if (inflight) return inflight
    if (get().loaded && !force) return
    set({ loading: true, error: null })
    inflight = knowledgeBasesApi
      .list()
      .then(({ knowledgeBases, embedding }) => {
        set({ bases: knowledgeBases, embedding, loaded: true, loading: false })
      })
      .catch((err) => {
        set({ loading: false, error: err instanceof Error ? err.message : String(err) })
      })
      .finally(() => {
        inflight = null
      })
    return inflight
  },

  upsert: (base) =>
    set((s) => {
      const index = s.bases.findIndex((b) => b.id === base.id)
      if (index < 0) return { bases: [base, ...s.bases] }
      const next = [...s.bases]
      next[index] = base
      return { bases: next }
    }),

  drop: (id) => set((s) => ({ bases: s.bases.filter((b) => b.id !== id) })),
}))
