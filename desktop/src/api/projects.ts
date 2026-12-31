// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api } from './client'
import type { ExpertSummary } from './experts'
import type { KnowledgeBaseSummary } from './knowledgeBases'
import type { LibraryItem } from './library'

export type Project = {
  id: string
  name: string
  description: string
  workDir: string
  instructions: string
  defaultExpertId: string | null
  knowledgeBaseIds: string[]
  pinnedItemIds: string[]
  color: string | null
  archived: boolean
  createdAt: number
  updatedAt: number
}

export type ProjectListEntry = {
  project: Project
  sessionCount: number
  lastActivity: string | null
}

export type ProjectSession = {
  id: string
  name: string | null
  workDir: string | null
  lastActivity: string
  messageCount: number
}

export type ProjectDetail = {
  project: Project
  sessions: ProjectSession[]
  knowledgeBases: KnowledgeBaseSummary[]
  pinnedItems: LibraryItem[]
  expert: ExpertSummary | null
}

export type ProjectInput = {
  name?: string
  description?: string
  workDir?: string
  instructions?: string
  defaultExpertId?: string
  clearDefaultExpert?: boolean
  knowledgeBaseIds?: string[]
  pinnedItemIds?: string[]
  color?: string
  archived?: boolean
}

function path(id: string): string {
  return `/api/projects/${encodeURIComponent(id)}`
}

export const projectsApi = {
  list: () => api.get<{ projects: ProjectListEntry[] }>('/api/projects'),
  get: (id: string) => api.get<ProjectDetail>(path(id)),
  create: (input: ProjectInput) => api.post<{ project: Project }>('/api/projects', input),
  update: (id: string, input: ProjectInput) => api.patch<{ project: Project }>(path(id), input),
  remove: (id: string) => api.delete<{ ok: boolean }>(path(id)),
}
