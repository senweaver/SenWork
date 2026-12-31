// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api } from './client'

export type LocalizedText = { zh: string; en: string }

export type ExpertKind = 'single' | 'team'

export type ExpertSource = 'builtin' | 'user'

export type ExpertMember = {
  id: string
  name: LocalizedText
  role: LocalizedText
}

export type ExpertSummary = {
  schemaVersion: number
  id: string
  version: string
  author: string
  kind: ExpertKind
  name: LocalizedText
  profession: LocalizedText
  description: LocalizedText
  avatar: string | null
  icon: string
  color: string
  category: string
  tags: LocalizedText[]
  quickPrompts: LocalizedText[]
  greeting: LocalizedText
  skills: string[]
  knowledgeBaseIds: string[]
  model: string | null
  tools: string[]
  scenes: string[]
  members: ExpertMember[]
  createdAt: number
  updatedAt: number
  source: ExpertSource
  editable: boolean
  hasAvatar: boolean
  bundledSkills: Array<{ name: string; description: string }>
}

export type ExpertDetail = ExpertSummary & {
  prompt: string
  memberPrompts: Array<{ id: string; prompt: string }>
}

export type ExpertMemberInput = {
  id: string
  name: LocalizedText
  role: LocalizedText
  prompt: string
}

export type ExpertInput = {
  id?: string
  version?: string
  author?: string
  kind?: ExpertKind
  name?: LocalizedText
  profession?: LocalizedText
  description?: LocalizedText
  icon?: string
  color?: string
  category?: string
  tags?: LocalizedText[]
  quickPrompts?: LocalizedText[]
  greeting?: LocalizedText
  skills?: string[]
  knowledgeBaseIds?: string[]
  model?: string
  clearModel?: boolean
  tools?: string[]
  scenes?: string[]
  prompt?: string
  members?: ExpertMemberInput[]
}

export type ExpertListResponse = {
  experts: ExpertSummary[]
  categories: string[]
}

function path(id: string): string {
  return `/api/experts/${encodeURIComponent(id)}`
}

export const expertsApi = {
  list: (params?: { scene?: string; category?: string }) => {
    const query = new URLSearchParams()
    if (params?.scene) query.set('scene', params.scene)
    if (params?.category) query.set('category', params.category)
    const qs = query.toString()
    return api.get<ExpertListResponse>(`/api/experts${qs ? `?${qs}` : ''}`)
  },
  get: (id: string) => api.get<{ expert: ExpertDetail }>(path(id)),
  create: (input: ExpertInput) => api.post<{ expert: ExpertDetail }>('/api/experts', input),
  update: (id: string, input: ExpertInput) =>
    api.put<{ expert: ExpertDetail }>(path(id), input),
  remove: (id: string) => api.delete<{ ok: boolean }>(path(id)),
  duplicate: (id: string) => api.post<{ expert: ExpertDetail }>(`${path(id)}/duplicate`),
  setAvatar: (id: string, image: Blob) =>
    api.upload<{ expert: ExpertDetail }>('PUT', `${path(id)}/avatar`, image),
  clearAvatar: (id: string) => api.delete<{ expert: ExpertDetail }>(`${path(id)}/avatar`),
  avatarPath: (id: string) => `${path(id)}/avatar`,
}

export function localized(text: LocalizedText | null | undefined, locale: string): string {
  if (!text) return ''
  const zh = text.zh?.trim() ?? ''
  const en = text.en?.trim() ?? ''
  if (locale === 'zh') return zh || en
  return en || zh
}
