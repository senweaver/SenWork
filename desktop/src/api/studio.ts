// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api } from './client'

export type StudioSurface = 'image' | 'video' | 'audio'

export type StudioModel = {
  id: string
  label: string
  provider: string
  configured: boolean
  ready: boolean
  imageInput: boolean
  maxSeconds: number
}

export type StudioModels = {
  image: StudioModel[]
  video: StudioModel[]
  audio: StudioModel[]
  aspects: string[]
}

export type StudioJobStatus = 'running' | 'succeeded' | 'failed' | 'cancelled'

export type StudioJob = {
  id: string
  surface: StudioSurface
  prompt: string
  title: string | null
  model: string | null
  provider: string | null
  aspect: string
  count: number
  seconds: number
  audioKind: string
  sourceItemId: string | null
  status: StudioJobStatus
  error: string | null
  note: string | null
  itemIds: string[]
  createdAt: number
  finishedAt: number | null
}

export type StudioJobInput = {
  surface: StudioSurface
  prompt: string
  title?: string
  model?: string
  provider?: string
  aspect?: string
  count?: number
  seconds?: number
  audioKind?: 'speech' | 'sfx' | 'music'
  voice?: string
  resolution?: '2k' | '4k'
  sourceItemId?: string
}

export const studioApi = {
  models: () => api.get<StudioModels>('/api/studio/models'),
  jobs: () => api.get<{ jobs: StudioJob[] }>('/api/studio/jobs'),
  start: (input: StudioJobInput) => api.post<{ job: StudioJob }>('/api/studio/jobs', input),
  dismiss: (id: string) =>
    api.delete<{ ok: boolean; cancelled: boolean }>(`/api/studio/jobs/${encodeURIComponent(id)}`),
}
