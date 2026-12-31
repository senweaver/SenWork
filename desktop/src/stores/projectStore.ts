// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import { projectsApi, type ProjectListEntry } from '../api/projects'

type ProjectStore = {
  entries: ProjectListEntry[]
  loaded: boolean
  loading: boolean
  error: string | null
  fetch: () => Promise<void>
}

let inflight: Promise<void> | null = null

export function normalizeDir(raw: string | null | undefined): string {
  const unified = (raw ?? '').trim().replace(/\\/g, '/').replace(/\/+$/, '')
  return /^[a-zA-Z]:/.test(unified) || unified.startsWith('//') ? unified.toLowerCase() : unified
}

export function isWithinDir(child: string | null | undefined, parent: string | null | undefined): boolean {
  const c = normalizeDir(child)
  const p = normalizeDir(parent)
  if (!c || !p) return false
  return c === p || c.startsWith(`${p}/`)
}

export function projectForDir(
  entries: ProjectListEntry[],
  dir: string | null | undefined,
): ProjectListEntry | null {
  let best: ProjectListEntry | null = null
  for (const entry of entries) {
    if (entry.project.archived) continue
    if (!isWithinDir(dir, entry.project.workDir)) continue
    if (!best || entry.project.workDir.length > best.project.workDir.length) best = entry
  }
  return best
}

export const useProjectStore = create<ProjectStore>((set) => ({
  entries: [],
  loaded: false,
  loading: false,
  error: null,

  fetch: async () => {
    if (inflight) return inflight
    set({ loading: true, error: null })
    inflight = projectsApi
      .list()
      .then(({ projects }) => set({ entries: projects, loaded: true, loading: false }))
      .catch((err) =>
        set({ loading: false, error: err instanceof Error ? err.message : String(err) }),
      )
      .finally(() => {
        inflight = null
      })
    return inflight
  },
}))
