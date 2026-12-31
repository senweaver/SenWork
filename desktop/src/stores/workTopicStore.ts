// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'

export type WorkTopicId = 'design_services' | 'perm_media' | 'other'

type WorkTopicState = {
  topic: WorkTopicId
  setTopic: (topic: WorkTopicId) => void
}

export const useWorkTopicStore = create<WorkTopicState>((set) => ({
  topic: 'other',
  setTopic: (topic) => set({ topic }),
}))
