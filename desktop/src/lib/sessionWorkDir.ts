// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useSessionStore } from '../stores/sessionStore'
import { useTabStore } from '../stores/tabStore'
import { useChatStore } from '../stores/chatStore'
import { useSessionRuntimeStore } from '../stores/sessionRuntimeStore'
import { bindingOf, useSessionContextStore } from '../stores/sessionContextStore'
import { useDraftStore } from '../stores/draftStore'
import { useSessionRunStateStore } from '../stores/sessionRunStateStore'
import { api } from '../api/client'

const replacedSessionIds = new Map<string, string>()
const inFlightSwitches = new Map<string, Promise<string>>()

export function resolveReplacedSessionId(sessionId: string): string {
  let current = sessionId
  const visited = new Set<string>()
  while (!visited.has(current)) {
    visited.add(current)
    const next = replacedSessionIds.get(current)
    if (!next) break
    current = next
  }
  return current
}

export async function resolveReplacedSessionIdSettled(sessionId: string): Promise<string> {
  let current = resolveReplacedSessionId(sessionId)
  const visited = new Set<string>()
  while (!visited.has(current)) {
    visited.add(current)
    const pending = inFlightSwitches.get(current)
    if (!pending) break
    try {
      current = resolveReplacedSessionId(await pending)
    } catch {
      break
    }
  }
  return current
}

export function switchEmptySessionWorkDir(
  sessionId: string,
  newWorkDir: string,
): Promise<string> {
  const oldId = resolveReplacedSessionId(sessionId)
  const pending = inFlightSwitches.get(oldId)
  if (pending) {
    return pending.then((settledId) => switchEmptySessionWorkDir(settledId, newWorkDir))
  }
  const state = useSessionContextStore.getState()
  if (state.saving[oldId] || state.connectorSaving[oldId] || state.connectorErrors[oldId]) {
    return Promise.reject(new Error('Session context or connector selection is not settled'))
  }
  useSessionContextStore.setState(s => ({ replacing: { ...s.replacing, [oldId]: true } }))
  const task = performSwitch(oldId, newWorkDir)
  inFlightSwitches.set(oldId, task)
  void task
    .finally(() => {
      if (inFlightSwitches.get(oldId) === task) {
        inFlightSwitches.delete(oldId)
        useSessionContextStore.setState(s => ({ replacing: { ...s.replacing, [oldId]: false } }))
      }
    })
    .catch(() => {})
  return task
}

async function performSwitch(oldId: string, newWorkDir: string): Promise<string> {
  const sessionStore = useSessionStore.getState()
  const chatState = useChatStore.getState().sessions[oldId]
  if ((sessionStore.sessions.find(s => s.id === oldId)?.messageCount ?? 0) > 0 ||
      (chatState && (chatState.messages.length > 0 || chatState.chatState !== 'idle' || chatState.pendingPermission)) ||
      useSessionRunStateStore.getState().running.has(oldId)) {
    throw new Error('Only an empty session can change its directory')
  }
  const [context, connectors] = await Promise.all([
    useSessionContextStore.getState().load(oldId),
    api.get<{ selected: string[] | null }>(`/api/sessions/${encodeURIComponent(oldId)}/connectors`),
  ])
  if (!context) throw new Error('Unable to load session context')
  const skills = useSessionContextStore.getState().selectedSkills[oldId]?.slice() ?? []
  const newId = await sessionStore.createSession(newWorkDir, { binding: bindingOf(context), connectors: connectors.selected, skills })
  sessionStore.setUserPinnedSessionWorkDir(newWorkDir)
  const drafts = useDraftStore.getState()
  const draft = drafts.getDraft(oldId)
  if (draft) drafts.setDraft(newId, draft.text, draft.attachments)
  replacedSessionIds.set(oldId, newId)
  useSessionRuntimeStore.getState().moveSelection(oldId, newId)
  const chat = useChatStore.getState()
  chat.disconnectSession(oldId)
  useTabStore.getState().replaceTabSession(oldId, newId)
  chat.connectToSession(newId)
  useSessionStore
    .getState()
    .deleteSession(oldId)
    .catch(() => {})
  return newId
}
