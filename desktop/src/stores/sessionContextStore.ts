// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import {
  EMPTY_BINDING,
  scenesApi,
  type InteractionId,
  type SceneId,
  type SessionContext,
  type SessionContextBinding,
} from '../api/scenes'
import { useUIStore } from './uiStore'
import { api } from '../api/client'
import { useTabStore } from './tabStore'
import { NEW_SESSION_DRAFT_KEY } from './draftStore'

type BindingPatch = Partial<SessionContextBinding>

export type SessionContextSeed = {
  binding: SessionContextBinding
  connectors: string[] | null
  skills: string[]
  consumeDraft?: () => void
}

type SessionContextState = {
  contexts: Record<string, SessionContext>
  draft: SessionContextBinding
  draftConnectors: string[] | null
  setDraftConnectors: (servers: string[] | null) => void
  saving: Record<string, boolean>
  loading: Record<string, boolean>
  errors: Record<string, string>
  replacing: Record<string, boolean>
  connectorSaving: Record<string, boolean>
  connectorErrors: Record<string, boolean>
  connectorSelections: Record<string, string[] | null>
  setConnectorSelection: (sessionId: string, servers: string[] | null) => void
  selectedSkills: Record<string, string[]>
  setSelectedSkills: (key: string, names: string[]) => void
  saveSessionConnectors: (sessionId: string, servers: string[] | null) => Promise<{ selected: string[] | null } | null>
  setConnectorSaving: (sessionId: string, saving: boolean, failed?: boolean) => void
  load: (sessionId: string) => Promise<SessionContext | null>
  update: (sessionId: string, patch: BindingPatch) => Promise<SessionContext | null>
  setDraft: (patch: BindingPatch) => void
  resetDraft: () => void
  initialize: (sessionId: string, seed: SessionContextSeed) => Promise<void>
  forget: (sessionId: string) => void
}

export function contentScene(scene: SceneId): SceneId {
  if (scene !== 'computer') return scene
  const previous = useUIStore.getState().previousScene
  return previous === 'computer' ? 'work' : previous
}

export function useActiveContentScene(sessionId?: string | null): SceneId {
  const activeTabId = useTabStore((s) => s.activeTabId)
  const id = sessionId === undefined ? activeTabId : sessionId
  const scene = useUIStore((s) => s.scene === 'computer' ? s.previousScene : s.scene)
  const binding = useSessionContextStore((s) => id ? s.contexts[id] : undefined)
  if (binding) return binding.scene === 'computer' ? 'work' : binding.scene ?? 'code'
  if (id && isSessionId(id)) return 'code'
  return contentScene(scene)
}

export function bindingOf(context: SessionContext | SessionContextBinding): SessionContextBinding {
  return {
    scene: context.scene ?? null,
    interaction: context.interaction ?? null,
    expertId: context.expertId ?? null,
    knowledgeBaseIds: [...(context.knowledgeBaseIds ?? [])],
  }
}

export function defaultInteraction(scene: SceneId | null): InteractionId | null {
  return scene === 'work' || scene === 'create' ? 'agent' : null
}

function sameIds(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((id, index) => id === b[index])
}

const pendingLoads = new Map<string, Promise<SessionContext | null>>()
const pendingUpdates = new Map<string, Promise<SessionContext>>()

function isSessionId(sessionId: string): boolean {
  return !!sessionId && !sessionId.startsWith('__') && !sessionId.startsWith('team-member:')
}

export function sessionContextReady(sessionId: string): boolean {
  const state = useSessionContextStore.getState()
  return !isSessionId(sessionId) || (!!state.contexts[sessionId] && !state.loading[sessionId] && !state.errors[sessionId] && !state.saving[sessionId] && !state.replacing[sessionId] && !state.connectorSaving[sessionId] && !state.connectorErrors[sessionId])
}

export function captureDraftContext(): SessionContextSeed {
  const store = useSessionContextStore.getState()
  const { draft, draftConnectors } = store
  const draftSkills = store.selectedSkills[NEW_SESSION_DRAFT_KEY]?.slice() ?? []
  const scene = contentScene(useUIStore.getState().scene)
  const binding: SessionContextBinding = {
    ...bindingOf(draft), scene,
    interaction: defaultInteraction(scene) ? draft.interaction ?? defaultInteraction(scene) : null,
  }
  if (binding.interaction === 'expert' && !binding.expertId) binding.interaction = 'agent'
  return {
    binding,
    connectors: draftConnectors?.slice() ?? null,
    skills: draftSkills,
    consumeDraft: () => {
      const current = useSessionContextStore.getState()
      if (current.draft === draft) current.resetDraft()
      if (current.draftConnectors === draftConnectors) current.setDraftConnectors(null)
      if (current.selectedSkills[NEW_SESSION_DRAFT_KEY]?.length) current.setSelectedSkills(NEW_SESSION_DRAFT_KEY, [])
    },
  }
}

async function refreshCodingMode(sessionId: string): Promise<void> {
  const { useChatStore } = await import('./chatStore')
  await useChatStore.getState().hydrateSessionCodingMode(sessionId)
}

function adoptExpertModel(sessionId: string | null, expertId: string): void {
  void import('../lib/expertRuntime')
    .then(({ applyExpertModel }) => applyExpertModel(sessionId, expertId))
    .catch((err) => console.warn('[sessionContext] failed to apply the expert model', err))
}

export const useSessionContextStore = create<SessionContextState>((set, get) => ({
  contexts: {},
  draft: { ...EMPTY_BINDING },
  draftConnectors: null,
  saving: {},
  loading: {},
  errors: {},
  replacing: {},
  connectorSaving: {},
  connectorErrors: {},
  connectorSelections: {},
  setConnectorSelection: (sessionId, servers) => set(s => ({ connectorSelections: { ...s.connectorSelections, [sessionId]: servers?.slice() ?? null } })),
  selectedSkills: {},
  setSelectedSkills: (key, names) => set((s) => {
    const unique = Array.from(new Set(names.map((name) => name.trim()).filter(Boolean)))
    return { selectedSkills: { ...s.selectedSkills, [key]: unique } }
  }),
  saveSessionConnectors: async (sessionId, servers) => {
    const store = get()
    if (store.replacing[sessionId] || store.connectorSaving[sessionId]) return null
    store.setConnectorSaving(sessionId, true)
    try {
      const saved = await api.put<{ selected: string[] | null }>(
        `/api/sessions/${encodeURIComponent(sessionId)}/connectors`,
        servers === null ? { mode: 'inherit' } : { mode: 'selected', servers },
      )
      get().setConnectorSelection(sessionId, saved.selected)
      get().setConnectorSaving(sessionId, false)
      return saved
    } catch {
      get().setConnectorSaving(sessionId, false, true)
      return null
    }
  },
  setConnectorSaving: (sessionId, saving, failed = false) => set((s) => ({
    connectorSaving: { ...s.connectorSaving, [sessionId]: saving },
    connectorErrors: { ...s.connectorErrors, [sessionId]: failed },
  })),
  setDraftConnectors: (servers) => set({ draftConnectors: servers?.slice() ?? null }),

  load: async (sessionId) => {
    if (!isSessionId(sessionId)) return null
    const pending = pendingLoads.get(sessionId)
    if (pending) return pending
    const cached = get().contexts[sessionId]
    if (cached && get().saving[sessionId] && !get().errors[sessionId]) return cached
    set((s) => ({ loading: { ...s.loading, [sessionId]: true } }))
    const request = scenesApi
      .getContext(sessionId)
      .then((context) => {
        set((s) => ({ contexts: { ...s.contexts, [sessionId]: context }, errors: { ...s.errors, [sessionId]: '' } }))
        return context
      })
      .catch((error) => {
        set((s) => ({ errors: { ...s.errors, [sessionId]: (error instanceof Error ? error.message : String(error)) || 'Unable to load session context' } }))
        return null
      })
      .finally(() => {
        pendingLoads.delete(sessionId)
        set((s) => ({ loading: { ...s.loading, [sessionId]: false } }))
      })
    pendingLoads.set(sessionId, request)
    return request
  },

  update: async (sessionId, patch) => {
    if (!isSessionId(sessionId)) return null
    if (get().replacing[sessionId]) throw new Error('Session directory is changing')
    const prior = pendingUpdates.get(sessionId)
    const task = (prior ?? Promise.resolve()).catch(() => {}).then(async () => {
      const loading = pendingLoads.get(sessionId)
      const cached = get().errors[sessionId] ? null : get().contexts[sessionId]
      const current = loading ? await loading : cached ?? await get().load(sessionId)
      if (!current) throw new Error('Unable to load session context')
      const base = bindingOf(current)
      const next = { ...base, ...patch }
      if (patch.scene === 'work' || patch.scene === 'create') {
        next.interaction ??= defaultInteraction(patch.scene)
        if (next.interaction === 'expert' && !next.expertId) next.interaction = 'agent'
      }
      if (
        next.scene === base.scene &&
        next.interaction === base.interaction &&
        next.expertId === base.expertId &&
        sameIds(next.knowledgeBaseIds, base.knowledgeBaseIds)
      ) return current
      const saved = await scenesApi.putContext(sessionId, next)
      set((s) => ({ contexts: { ...s.contexts, [sessionId]: saved }, errors: { ...s.errors, [sessionId]: '' } }))
      if (patch.interaction !== undefined || patch.scene !== undefined) {
        await refreshCodingMode(sessionId).catch(() => {})
      }
      if (next.expertId && next.expertId !== base.expertId) adoptExpertModel(sessionId, next.expertId)
      return saved
    })
    pendingUpdates.set(sessionId, task)
    set((s) => ({ saving: { ...s.saving, [sessionId]: true } }))
    try {
      return await task
    } catch (error) {
      set((s) => ({ errors: { ...s.errors, [sessionId]: error instanceof Error ? error.message : String(error) } }))
      throw error
    } finally {
      if (pendingUpdates.get(sessionId) === task) {
        pendingUpdates.delete(sessionId)
        set((s) => {
          const saving = { ...s.saving }
          delete saving[sessionId]
          return { saving }
        })
      }
    }
  },

  setDraft: (patch) => {
    const previous = get().draft.expertId
    set((s) => ({ draft: { ...s.draft, ...patch } }))
    if (patch.expertId && patch.expertId !== previous) adoptExpertModel(null, patch.expertId)
  },

  resetDraft: () =>
    set((s) => ({
      draft: {
        ...EMPTY_BINDING,
        interaction: s.draft.interaction,
      },
    })),

  initialize: async (sessionId, seed) => {
    if (!isSessionId(sessionId)) return
    const saved = await scenesApi.putContext(sessionId, seed.binding)
    if (seed.connectors !== null) {
      await api.put(`/api/sessions/${encodeURIComponent(sessionId)}/connectors`, {
        mode: 'selected', servers: seed.connectors,
      })
    }
    set((s) => {
      const selectedSkills = { ...s.selectedSkills }
      if (seed.skills.length > 0) selectedSkills[sessionId] = Array.from(new Set(seed.skills))
      else delete selectedSkills[sessionId]
      return { contexts: { ...s.contexts, [sessionId]: saved }, connectorSelections: { ...s.connectorSelections, [sessionId]: seed.connectors }, selectedSkills }
    })
    if (saved.interaction) await refreshCodingMode(sessionId).catch(() => {})
    seed.consumeDraft?.()
  },

  forget: (sessionId) =>
    set((s) => {
      const without = <T,>(values: Record<string, T>): Record<string, T> => {
        const next = { ...values }
        delete next[sessionId]
        return next
      }
      return {
        contexts: without(s.contexts), loading: without(s.loading), saving: without(s.saving),
        errors: without(s.errors), replacing: without(s.replacing), connectorSaving: without(s.connectorSaving),
        connectorErrors: without(s.connectorErrors), connectorSelections: without(s.connectorSelections),
        selectedSkills: without(s.selectedSkills),
      }
    }),
}))
