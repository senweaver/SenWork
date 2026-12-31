// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import { expertsApi, type ExpertSummary } from '../api/experts'

type ExpertStore = {
  experts: ExpertSummary[]
  categories: string[]
  loaded: boolean
  loading: boolean
  error: string | null
  fetch: (force?: boolean) => Promise<void>
  upsert: (expert: ExpertSummary) => void
  drop: (id: string) => void
  byId: (id: string | null | undefined) => ExpertSummary | undefined
}

let inflight: Promise<void> | null = null

export const useExpertStore = create<ExpertStore>((set, get) => ({
  experts: [],
  categories: [],
  loaded: false,
  loading: false,
  error: null,

  fetch: async (force = false) => {
    if (inflight) return inflight
    if (get().loaded && !force) return
    set({ loading: true, error: null })
    inflight = expertsApi
      .list()
      .then(({ experts, categories }) => {
        set({ experts, categories, loaded: true, loading: false })
      })
      .catch((err) => {
        set({ loading: false, error: err instanceof Error ? err.message : String(err) })
      })
      .finally(() => {
        inflight = null
      })
    return inflight
  },

  upsert: (expert) =>
    set((s) => {
      const index = s.experts.findIndex((e) => e.id === expert.id)
      if (index < 0) return { experts: [expert, ...s.experts] }
      const next = [...s.experts]
      next[index] = expert
      return { experts: next }
    }),

  drop: (id) => set((s) => ({ experts: s.experts.filter((e) => e.id !== id) })),

  byId: (id) => (id ? get().experts.find((e) => e.id === id) : undefined),
}))
