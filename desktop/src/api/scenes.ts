// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api } from './client'
import type { ExpertSummary, LocalizedText } from './experts'
import type { Project } from './projects'

export type SceneId = 'work' | 'code' | 'create' | 'computer'

export type InteractionId = 'agent' | 'plan' | 'ask' | 'quick' | 'expert'

export const SCENE_IDS: SceneId[] = ['work', 'code', 'create', 'computer']

export type SceneQuickAction = {
  id: string
  icon: string
  title: LocalizedText
  prompt: LocalizedText
}

export type SceneDescriptor = {
  id: SceneId
  icon: string
  title: LocalizedText
  tagline: LocalizedText
  available: boolean
  codingModes: boolean
  defaultInteraction: InteractionId
  interactions: InteractionId[]
  tools: string[]
  quickActions: SceneQuickAction[]
}

export type SessionContextBinding = {
  scene: SceneId | null
  interaction: InteractionId | null
  expertId: string | null
  knowledgeBaseIds: string[]
}

export type SessionContext = SessionContextBinding & {
  sessionId: string
  expert: ExpertSummary | null
  project: Project | null
  workDir: string | null
}

export const EMPTY_BINDING: SessionContextBinding = {
  scene: null,
  interaction: null,
  expertId: null,
  knowledgeBaseIds: [],
}

function contextPath(sessionId: string): string {
  return `/api/sessions/${encodeURIComponent(sessionId)}/context`
}

export const scenesApi = {
  list: () => api.get<{ scenes: SceneDescriptor[] }>('/api/scenes'),
  getContext: (sessionId: string) => api.get<SessionContext>(contextPath(sessionId)),
  putContext: (sessionId: string, binding: SessionContextBinding) =>
    api.put<SessionContext>(contextPath(sessionId), binding),
}
