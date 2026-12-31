// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import type { StudioSurface } from '../api/studio'

export type StudioPrefill = {
  surface: StudioSurface
  prompt: string
  model?: string | null
  aspect?: string | null
  sourceItemId?: string | null
  title?: string
  templateId?: string
  nonce: number
}

type StudioStore = {
  prefill: StudioPrefill | null
  setPrefill: (prefill: Omit<StudioPrefill, 'nonce'>) => void
  consumePrefill: () => StudioPrefill | null
}

let counter = 0

export const useStudioStore = create<StudioStore>((set, get) => ({
  prefill: null,
  setPrefill: (prefill) => set({ prefill: { ...prefill, nonce: ++counter } }),
  consumePrefill: () => {
    const current = get().prefill
    if (current) set({ prefill: null })
    return current
  },
}))
