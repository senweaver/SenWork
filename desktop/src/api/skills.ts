// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api, getBaseUrl, withAuthToken } from './client'
import type { SkillMeta, SkillDetail } from '../types/skill'
import type { ConflictMode, SkillAudit } from './packages'

export type SkillsListResponse = {
  skills: SkillMeta[]
  workspace_skills_dir?: string
  user_skills_dir?: string | null
  open_skills_enabled?: boolean
  allow_scripts?: boolean
  disabled_skills?: string[]
  prompt_injection_mode?: 'full' | 'compact'
}

export const skillsApi = {
  list: (cwd?: string) => {
    const query = cwd ? `?cwd=${encodeURIComponent(cwd)}` : ''
    return api.get<SkillsListResponse>(`/api/skills${query}`, { timeout: 120_000 })
  },

  detail: (source: string, name: string, cwd?: string) => {
    const query = new URLSearchParams({
      source,
      name,
    })
    if (cwd) query.set('cwd', cwd)

    return api.get<{ detail: SkillDetail }>(
      `/api/skills/detail?${query.toString()}`,
      { timeout: 120_000 },
    )
  },

  setDisabledSkills: (disabledSkills: string[]) =>
    api.put<{ status: string }>('/api/skills', { disabled_skills: disabledSkills }),

  setPromptInjectionMode: (mode: 'full' | 'compact') =>
    api.put<{ status: string }>('/api/skills', { prompt_injection_mode: mode }),

  getUserSkill: (name: string) =>
    api.get<{ name: string; path: string; content: string }>(
      `/api/skills/file?name=${encodeURIComponent(name)}`,
    ),

  upsertUserSkill: (name: string, content: string) =>
    api.put<{ status: string; name: string; path: string }>('/api/skills/file', {
      name,
      content,
    }),

  deleteUserSkill: (name: string) =>
    api.delete<{ status: string }>(
      `/api/skills/file?name=${encodeURIComponent(name)}`,
    ),

  stage: (source: { path?: string; url?: string }) =>
    api.post<SkillStageReport>('/api/skills/stage', source, { timeout: 300_000 }),

  stageArchive: (archive: Blob) =>
    api.upload<SkillStageReport>('POST', '/api/skills/stage-archive', archive, {
      timeout: 300_000,
    }),

  installStaged: (stagingId: string, skills: string[], conflict: ConflictMode) =>
    api.post<{ results: SkillStagedInstallResult[] }>('/api/skills/install-staged', {
      stagingId,
      skills,
      conflict,
    }),

  draftFromSession: (sessionId: string, focus?: string) =>
    api.post<{ draft: SkillDraft }>(
      '/api/skills/draft-from-session',
      { sessionId, focus: focus?.trim() || undefined },
      { timeout: 300_000 },
    ),

  market: (params?: { query?: string; category?: string; cursor?: string; sort?: string; limit?: number }) => {
    const query = new URLSearchParams()
    if (params?.query?.trim()) query.set('q', params.query.trim())
    if (params?.category) query.set('category', params.category)
    if (params?.cursor) query.set('cursor', params.cursor)
    if (params?.sort) query.set('sort', params.sort)
    if (params?.limit) query.set('limit', String(params.limit))
    const qs = query.toString()
    return api.get<SkillMarketResponse>(`/api/skills/market${qs ? `?${qs}` : ''}`, { timeout: 45_000 })
  },

  marketDetail: (slug: string, ownerHandle?: string) => {
    const query = new URLSearchParams({ slug })
    if (ownerHandle) query.set('ownerHandle', ownerHandle)
    return api.get<{ item: SkillMarketItem; detail: Record<string, unknown> }>(
      `/api/skills/market/detail?${query.toString()}`,
      { timeout: 45_000 },
    )
  },

  marketCategories: () => api.get<{ categories: Array<{ slug: string; name?: string }> }>('/api/skills/market/categories'),

  marketIcons: (items: Array<{ slug: string; ownerHandle?: string }>) =>
    api.post<{ icons: Record<string, SkillMarketIconMeta> }>(
      '/api/skills/market/icons',
      { items },
      { timeout: 45_000 },
    ),

  stageMarket: (slug: string, version?: string, ownerHandle?: string) =>
    api.post<SkillStageReport>(
      '/api/skills/market/stage',
      { slug, version: version?.trim() || undefined, ownerHandle: ownerHandle?.trim() || undefined },
      { timeout: 300_000 },
    ),
} 

export type SkillMarketIconMeta = {
  slug?: string
  ownerHandle?: string
  icon?: string | null
  iconProxy?: string | null
  iconName?: string | null
  ownerImage?: string | null
  ownerImageProxy?: string | null
}

export type SkillMarketItem = {
  slug: string
  displayName: string
  summary: string
  version?: string | null
  owner: string
  ownerHandle?: string
  icon?: string | null
  iconProxy?: string | null
  iconName?: string | null
  ownerImage?: string | null
  ownerImageProxy?: string | null
  score?: number | null
  downloads?: number | null
  stars?: number | null
  updatedAt?: string | number | null
  categories: string[]
  url: string
}

export function skillMarketIconSrc(item: Pick<SkillMarketItem, 'icon' | 'iconProxy'>): string | null {
  if (item.iconProxy) return withAuthToken(`${getBaseUrl()}${item.iconProxy}`)
  return item.icon ?? null
}

export function skillMarketOwnerImageSrc(item: Pick<SkillMarketItem, 'ownerImage' | 'ownerImageProxy'>): string | null {
  if (item.ownerImageProxy) return withAuthToken(`${getBaseUrl()}${item.ownerImageProxy}`)
  return item.ownerImage ?? null
}

export type SkillMarketResponse = {
  items: SkillMarketItem[]
  nextCursor?: string | null
  source: 'clawhub'
  offline?: boolean
}

export type SkillMarketCategory = { slug: string; name?: string }

export type SkillStageReport = {
  stagingId: string
  audits: SkillAudit[]
}

export type SkillStagedInstallResult = {
  source: string
  name: string
  path?: string
  status: 'installed' | 'overwritten' | 'renamed' | 'exists' | 'error' | string
  error?: string
}

export type SkillDraft = {
  name: string
  description: string
  content: string
}
