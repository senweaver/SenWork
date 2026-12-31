// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import { skillsApi } from '../api/skills'
import type { SkillMeta, SkillDetail } from '../types/skill'

type SkillStore = {
  skills: SkillMeta[]
  workspaceSkillsDir: string | null
  userSkillsDir: string | null
  disabledSkills: string[]
  promptInjectionMode: 'full' | 'compact'
  selectedSkill: SkillDetail | null
  isLoading: boolean
  isDetailLoading: boolean
  error: string | null

  fetchSkills: (cwd?: string) => Promise<void>
  fetchSkillDetail: (
    source: string,
    name: string,
    cwd?: string,
  ) => Promise<void>
  clearSelection: () => void
  setDisabledSkills: (disabledSkills: string[]) => Promise<void>
  toggleSkillEnabled: (name: string, enabled: boolean) => Promise<void>
  setPromptInjectionMode: (mode: 'full' | 'compact') => Promise<void>
  fetchUserSkillContent: (name: string) => Promise<string | null>
  upsertUserSkill: (name: string, content: string) => Promise<void>
  deleteUserSkill: (name: string) => Promise<void>
}

export const useSkillStore = create<SkillStore>((set, get) => ({
  skills: [],
  workspaceSkillsDir: null,
  userSkillsDir: null,
  disabledSkills: [],
  promptInjectionMode: 'compact',
  selectedSkill: null,
  isLoading: false,
  isDetailLoading: false,
  error: null,

  fetchSkills: async (cwd) => {
    set({ isLoading: true, error: null })
    try {
      const response = await skillsApi.list(cwd)
      set({
        skills: response.skills,
        workspaceSkillsDir: response.workspace_skills_dir ?? null,
        userSkillsDir: response.user_skills_dir ?? null,
        disabledSkills: response.disabled_skills ?? [],
        promptInjectionMode: response.prompt_injection_mode === 'full' ? 'full' : 'compact',
        isLoading: false,
      })
    } catch (err) {
      set({
        error: err instanceof Error ? err.message : String(err),
        isLoading: false,
      })
    }
  },

  fetchSkillDetail: async (source, name, cwd) => {
    set({ isDetailLoading: true, error: null })
    try {
      const { detail } = await skillsApi.detail(source, name, cwd)
      set({
        selectedSkill: detail,
        isDetailLoading: false,
      })
    } catch (err) {
      set({
        selectedSkill: null,
        error: err instanceof Error ? err.message : String(err),
        isDetailLoading: false,
      })
    }
  },

  clearSelection: () => set({ selectedSkill: null }),

  setDisabledSkills: async (disabledSkills) => {
    await skillsApi.setDisabledSkills(disabledSkills)
    set({ disabledSkills })
  },

  toggleSkillEnabled: async (name, enabled) => {
    const current = get().disabledSkills
    const next = enabled
      ? current.filter((entry) => entry !== name)
      : current.includes(name)
        ? current
        : [...current, name]
    await skillsApi.setDisabledSkills(next)
    set({ disabledSkills: next })
  },

  setPromptInjectionMode: async (mode) => {
    await skillsApi.setPromptInjectionMode(mode)
    set({ promptInjectionMode: mode })
  },

  fetchUserSkillContent: async (name) => {
    try {
      const res = await skillsApi.getUserSkill(name)
      return res.content
    } catch (err) {
      set({ error: err instanceof Error ? err.message : String(err) })
      return null
    }
  },

  upsertUserSkill: async (name, content) => {
    await skillsApi.upsertUserSkill(name, content)
    await get().fetchSkills()
  },

  deleteUserSkill: async (name) => {
    await skillsApi.deleteUserSkill(name)
    await get().fetchSkills()
  },
}))
