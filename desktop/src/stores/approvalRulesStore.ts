// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import {
  approvalRulesApi,
  type ApprovalRule,
  type ApprovalRuleInput,
  type ApprovalRulePatch,
} from '../api/approvalRules'

type ApprovalRulesState = {
  rules: ApprovalRule[]
  workspace: string | null
  loaded: boolean
  loading: boolean
  error: string | null
  busyIds: Record<string, true>
  creating: boolean
  load: (workspace: string | null) => Promise<void>
  refresh: () => Promise<void>
  createRule: (input: ApprovalRuleInput) => Promise<boolean>
  updateRule: (id: string, patch: ApprovalRulePatch) => Promise<boolean>
  removeRule: (id: string) => Promise<boolean>
  clearError: () => void
}

let loadGeneration = 0

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

function withoutKey(record: Record<string, true>, key: string): Record<string, true> {
  const next = { ...record }
  delete next[key]
  return next
}

export const useApprovalRulesStore = create<ApprovalRulesState>((set, get) => ({
  rules: [],
  workspace: null,
  loaded: false,
  loading: false,
  error: null,
  busyIds: {},
  creating: false,

  load: async (workspace) => {
    const generation = ++loadGeneration
    const sameWorkspace = get().workspace === workspace
    set({
      workspace,
      loading: true,
      error: null,
      ...(sameWorkspace ? {} : { rules: [], loaded: false }),
    })
    try {
      const rules = await approvalRulesApi.list(workspace)
      if (generation !== loadGeneration) return
      set({ rules, loading: false, loaded: true })
    } catch (err) {
      if (generation !== loadGeneration) return
      set({ loading: false, loaded: true, error: errorText(err) })
    }
  },

  refresh: async () => {
    await get().load(get().workspace)
  },

  createRule: async (input) => {
    set({ creating: true, error: null })
    try {
      const created = await approvalRulesApi.create(input)
      if (created) {
        set((s) => ({
          rules: [...s.rules.filter((r) => r.id !== created.id), created],
          creating: false,
        }))
      } else {
        set({ creating: false })
        await get().refresh()
      }
      return true
    } catch (err) {
      set({ creating: false, error: errorText(err) })
      return false
    }
  },

  updateRule: async (id, patch) => {
    set((s) => ({ busyIds: { ...s.busyIds, [id]: true }, error: null }))
    const workspace = patch.workspace ?? get().workspace
    try {
      const updated = await approvalRulesApi.update(id, workspace ? { ...patch, workspace } : patch)
      set((s) => ({
        rules: s.rules.map((r) => {
          if (r.id !== id) return r
          if (updated) return updated
          return {
            ...r,
            ...(patch.pattern !== undefined ? { pattern: patch.pattern.trim() } : {}),
            ...(patch.decision !== undefined ? { decision: patch.decision } : {}),
          }
        }),
        busyIds: withoutKey(s.busyIds, id),
      }))
      return true
    } catch (err) {
      set((s) => ({ busyIds: withoutKey(s.busyIds, id), error: errorText(err) }))
      return false
    }
  },

  removeRule: async (id) => {
    set((s) => ({ busyIds: { ...s.busyIds, [id]: true }, error: null }))
    try {
      await approvalRulesApi.remove(id, get().workspace)
      set((s) => ({
        rules: s.rules.filter((r) => r.id !== id),
        busyIds: withoutKey(s.busyIds, id),
      }))
      return true
    } catch (err) {
      set((s) => ({ busyIds: withoutKey(s.busyIds, id), error: errorText(err) }))
      return false
    }
  },

  clearError: () => set({ error: null }),
}))
