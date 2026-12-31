// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { UIMessage } from '../types/chat'
import { useChatStore } from './chatStore'

export type ToolEditState = 'none' | 'active' | 'reverted'

export type ToolEditUndoPlan = {
  files: string[]
  conflictingFiles: string[]
}

type IndexEntry = { active: number; reverted: number }

const indexCache = new WeakMap<readonly UIMessage[], Map<string, IndexEntry>>()

function buildIndex(messages: readonly UIMessage[]): Map<string, IndexEntry> {
  const cached = indexCache.get(messages)
  if (cached) return cached
  const index = new Map<string, IndexEntry>()
  for (const msg of messages) {
    if (msg.type !== 'file_edit' || !msg.toolUseId || !msg.editBatchId) continue
    const entry = index.get(msg.toolUseId) ?? { active: 0, reverted: 0 }
    if (msg.reverted) entry.reverted += 1
    else entry.active += 1
    index.set(msg.toolUseId, entry)
  }
  indexCache.set(messages, index)
  return index
}

export function toolEditState(
  messages: readonly UIMessage[] | undefined,
  toolUseId: string,
): ToolEditState {
  if (!messages || !toolUseId) return 'none'
  const entry = buildIndex(messages).get(toolUseId)
  if (!entry) return 'none'
  if (entry.active > 0) return 'active'
  return entry.reverted > 0 ? 'reverted' : 'none'
}

function editPathKey(path: string): string {
  return path.replace(/\\/g, '/').replace(/^\.\//, '').replace(/\/+$/, '').toLowerCase()
}

function sameEditedFile(a: string, b: string): boolean {
  if (!a || !b) return false
  return a === b || a.endsWith(`/${b}`) || b.endsWith(`/${a}`)
}

export function planToolEditUndo(
  messages: readonly UIMessage[] | undefined,
  toolUseId: string,
): ToolEditUndoPlan {
  const plan: ToolEditUndoPlan = { files: [], conflictingFiles: [] }
  if (!messages || !toolUseId) return plan
  const ownBatches = new Set<string>()
  const ownFiles = new Map<string, string>()
  let firstOwnIndex = -1
  for (let i = 0; i < messages.length; i += 1) {
    const m = messages[i]!
    if (m.type !== 'file_edit' || m.toolUseId !== toolUseId || !m.editBatchId || m.reverted) continue
    if (firstOwnIndex < 0) firstOwnIndex = i
    ownBatches.add(m.editBatchId)
    const key = editPathKey(m.path)
    if (key && !ownFiles.has(key)) ownFiles.set(key, m.path)
  }
  if (firstOwnIndex < 0) return plan
  plan.files = Array.from(ownFiles.values())
  const conflicts = new Map<string, string>()
  for (let i = firstOwnIndex + 1; i < messages.length; i += 1) {
    const m = messages[i]!
    if (m.type !== 'file_edit' || m.reverted) continue
    if (m.toolUseId === toolUseId) continue
    if (m.editBatchId && ownBatches.has(m.editBatchId)) continue
    const key = editPathKey(m.path)
    if (!key || conflicts.has(key)) continue
    for (const ownKey of ownFiles.keys()) {
      if (sameEditedFile(ownKey, key)) {
        conflicts.set(key, m.path)
        break
      }
    }
  }
  plan.conflictingFiles = Array.from(conflicts.values())
  return plan
}

export function useToolEditState(
  sessionId: string | null | undefined,
  toolUseId: string,
): ToolEditState {
  return useChatStore((s) =>
    sessionId ? toolEditState(s.sessions[sessionId]?.messages, toolUseId) : 'none',
  )
}
