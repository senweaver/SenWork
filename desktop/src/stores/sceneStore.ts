// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import { scenesApi, type SceneDescriptor, type SceneId } from '../api/scenes'

type SceneStore = {
  scenes: SceneDescriptor[]
  loaded: boolean
  error: boolean
  fetch: () => Promise<void>
  descriptor: (id: SceneId) => SceneDescriptor | undefined
}

let inflight: Promise<void> | null = null

export const useSceneStore = create<SceneStore>((set, get) => ({
  scenes: [],
  loaded: false,
  error: false,

  fetch: async () => {
    if (get().loaded) return
    if (inflight) return inflight
    set({ error: false })
    inflight = scenesApi
      .list()
      .then(({ scenes }) => set({ scenes, loaded: true }))
      .catch(() => set({ error: true }))
      .finally(() => {
        inflight = null
      })
    return inflight
  },

  descriptor: (id) => get().scenes.find((scene) => scene.id === id),
}))
