// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import { wsManager } from '../api/websocket'
import { sessionsApi } from '../api/sessions'
import { useTeamStore } from './teamStore'
import { useSessionStore } from './sessionStore'
import {
  useWorkspaceQueueStore,
  workspaceKeyFor,
  tryDrainWorkspace,
  takeLastDrainedItem,
  requeueRejectedItem,
} from './workspaceQueueStore'
import { useSessionRunStateStore } from './sessionRunStateStore'
import { foldTodoItems, useCLITaskStore, type TodoItem } from './cliTaskStore'
import { useSessionRuntimeStore } from './sessionRuntimeStore'
import { useSettingsStore } from './settingsStore'
import { useTabStore } from './tabStore'
import { useUsageStore } from './usageStore'
import { useWorkersStore } from './workersStore'
import { useBrowserPanelStore } from './browserPanelStore'
import { useLspStore } from './lspStore'
import { useDebugStore } from './debugStore'
import { useUIStore } from './uiStore'
import { t } from '../i18n'
import { isWindowBusy, onWindowIdle } from '../lib/windowBusy'
import { waitForScrollQuiet } from '../lib/scrollActivity'
import type { LspBroadcastEvent } from '../types/lsp'
import { randomSpinnerVerb } from '../config/spinnerVerbs'
import {
  hasUsableModelForSession,
  isNoModelConfiguredError,
} from '../utils/modelAvailability'
import { ensureSessionRuntimeSynced, queueSessionRuntimeSync } from '../utils/runtimeSync'
import { AGENT_LIFECYCLE_TYPES } from '../types/team'
import type { MessageEntry, PendingRewindSummary } from '../types/session'
import type { PermissionMode } from '../types/settings'
import type { CodingModeId } from '../types/codingMode'
import type { RuntimeSelection } from '../types/runtime'
import {
  parsePlanMarkdown,
  parseSavedPlanResult,
  parseExitPlanModeResult,
  planFileNameFromPath,
  type PlanTodoStatus,
} from '../utils/parsePlanMd'
import {
  buildCuratorContinuationPrompt,
  extractCuratorTitle,
  hasCuratorEnvelope,
  isCuratorDocumentPath,
  parseCuratorEnvelope,
  parseCuratorSessionReport,
  type ParsedCurator,
} from '../utils/parseCuratorMd'
import { refreshCuratorDocxOnDelivery } from '../lib/mermaidToImage'
import { getToolCategory, isExploreCategory } from '../utils/toolCategory'
import { rewritePlanMarkdownTodos } from '../utils/planMdMutate'
import { parsePartialJson } from '../lib/partialJson'
import { codingModesApi } from '../api/codingModes'
import {
  appendLiveToolOutput,
  appendLiveToolStderr,
  useLiveToolOutputStore,
} from './liveToolOutputStore'
import type {
  AgentTaskNotification,
  AgentTimeline,
  AgentTimelineEntry,
  AttachmentRef,
  ChatState,
  PendingEdit,
  PermissionSuggestedRule,
  SubagentTimelineBucket,
  ToolResultImage,
  ToolRunMeta,
  UIAttachment,
  UIMessage,
  ServerMessage,
  TokenUsage,
} from '../types/chat'

type ConnectionState = 'disconnected' | 'connecting' | 'connected' | 'reconnecting'

export type PendingPermissionRequest = {
  requestId: string
  toolName: string
  toolUseId?: string
  input: unknown
  description?: string
  suggestedRules?: PermissionSuggestedRule[]
  preview?: unknown
}

export type InFlightTool = {
  toolName: string
  startedAt: number
}

export const NO_IN_FLIGHT_TOOLS: Readonly<Record<string, InFlightTool>> = Object.freeze({})
export const NO_AWAITING_APPROVAL_TOOLS: Readonly<Record<string, string>> = Object.freeze({})

export type PermissionResolution = 'approved' | 'denied' | 'timeout' | 'cancelled'

export type PermissionRuleScope = 'once' | 'session' | 'project' | 'global'

export type PerSessionState = {
  messages: UIMessage[]
  chatState: ChatState
  connectionState: ConnectionState
  streamingText: string
  activeToolUseId: string | null
  activeToolName: string | null
  activeThinkingId: string | null
  activeThinkingContent: string
  activeThinkingStartedAt: number | null
  activeThinkingLastChunkAt: number | null
  permissionMode?: PermissionMode
  pendingPermission: PendingPermissionRequest | null
  pendingPermissions?: PendingPermissionRequest[]
  permissionResolutions?: Record<string, PermissionResolution>
  inFlightTools?: Readonly<Record<string, InFlightTool>>
  awaitingApprovalTools?: Readonly<Record<string, string>>
  agentPlanResetNonce?: number
  tokenUsage: TokenUsage

  cumulativeTokens: number

  cumulativeCostUsd: number
  elapsedSeconds: number
  planningPhaseStartedAt?: number | null
  statusVerb: string
  planningPhaseAction: string
  planningPhaseDetail: string
  slashCommands: Array<{ name: string; description: string }>
  agentTaskNotifications: Record<string, AgentTaskNotification>
  composerPrefill?: {
    text: string
    attachments?: UIAttachment[]
    hiddenPrompt?: string
    skillTag?: string
    nonce: number
  } | null

  composerDraft?: {
    text: string
    attachments: UIAttachment[]
    slashMenuOpen: boolean
  }

  pendingRewind?: PendingRewindSummary | null

  pendingSendAfterRewind?: {
    content: string
    attachments?: AttachmentRef[]
    options?: { displayContent?: string; hiddenPrompt?: string; skillTag?: string }
  } | null

  pendingEdits: PendingEdit[]

  keptEdits: PendingEdit[]

  subagentTimelines: Record<string, SubagentTimelineBucket>

  activeTaskToolUseId: string | null

  stopRequested: boolean

  debugPiiStats: DebugPiiStats

  pendingResourceWaits: PendingResourceWait[]

  providerRetry: ProviderRetryNotice | null

  historyLoaded?: boolean

  historyHasMore?: boolean

  historyFirstIndex?: number

  historyLoadingOlder?: boolean

  historyReloadNonce?: number
}

export type ProviderRetryNotice = {
  attempt: number
  maxAttempts: number
  waitMs: number
  waitDeadlineAt: number
  class: string
  provider: string
  model: string
  message: string
  receivedAt: number
}

export type ResourceWaitKind = 'file' | 'shell' | 'browser'

export interface PendingResourceWait {
  id: string
  kind: ResourceWaitKind
  target: string
  holderSessionId: string
  holderTitle: string
  startedAt: number
}

export type DebugPiiKind =
  | 'id_card'
  | 'phone'
  | 'email'
  | 'bank_card'
  | 'jwt'
  | 'api_key'
  | 'bearer'
  | 'auth_header'
  | 'url_password'
  | 'kv_secret'
  | 'private_key'
  | 'ipv4'
  | 'mac'
  | string

export interface DebugPiiStats {
  total: number
  counts: Record<string, number>
  lastEventAt: number | null
}

const DEFAULT_SESSION_STATE: PerSessionState = {
  messages: [],
  chatState: 'idle',
  connectionState: 'disconnected',
  streamingText: '',
  activeToolUseId: null,
  activeToolName: null,
  activeThinkingId: null,
  activeThinkingContent: '',
  activeThinkingStartedAt: null,
  activeThinkingLastChunkAt: null,
  pendingPermission: null,
  tokenUsage: { input_tokens: 0, output_tokens: 0 },
  cumulativeTokens: 0,
  cumulativeCostUsd: 0,
  elapsedSeconds: 0,
  planningPhaseStartedAt: null,
  statusVerb: '',
  planningPhaseAction: '',
  planningPhaseDetail: '',
  slashCommands: [],
  agentTaskNotifications: {},
  composerPrefill: null,
  pendingRewind: null,
  pendingSendAfterRewind: null,
  pendingEdits: [],
  keptEdits: [],
  subagentTimelines: {},
  activeTaskToolUseId: null,
  stopRequested: false,
  debugPiiStats: { total: 0, counts: {}, lastEventAt: null },
  pendingResourceWaits: [],
  providerRetry: null,
}

function createDefaultSessionState(): PerSessionState {
  return {
    ...DEFAULT_SESSION_STATE,
    messages: [],
    tokenUsage: { input_tokens: 0, output_tokens: 0 },
    cumulativeTokens: 0,
    cumulativeCostUsd: 0,
    pendingRewind: null,
    pendingSendAfterRewind: null,
    pendingEdits: [],
    keptEdits: [],
    subagentTimelines: {},
    activeTaskToolUseId: null,
    pendingResourceWaits: [],
  }
}

function mergeKeptEdits(kept: PendingEdit[], incoming: PendingEdit[]): PendingEdit[] {
  if (incoming.length === 0) return kept
  const incomingPaths = new Set(incoming.map((e) => e.path))
  return [...kept.filter((e) => !incomingPaths.has(e.path)), ...incoming]
}

function mergePendingEdit(
  list: PendingEdit[],
  incoming: {
    path: string
    additions: number
    deletions: number
    editBatchId?: string | null
    timestamp: number
  },
): PendingEdit[] {
  const next = [...list]
  const idx = next.findIndex((e) => e.path === incoming.path)
  const batchId = incoming.editBatchId || ''
  const prev = idx >= 0 ? next[idx] : undefined
  if (prev) {
    const nextBatches = batchId && !prev.editBatchIds.includes(batchId)
      ? [...prev.editBatchIds, batchId]
      : prev.editBatchIds
    next[idx] = {
      path: prev.path,
      additions: prev.additions + incoming.additions,
      deletions: prev.deletions + incoming.deletions,
      editBatchIds: nextBatches,
      firstSeenAt: prev.firstSeenAt,
      lastSeenAt: incoming.timestamp,
    }
  } else {
    next.push({
      path: incoming.path,
      additions: incoming.additions,
      deletions: incoming.deletions,
      editBatchIds: batchId ? [batchId] : [],
      firstSeenAt: incoming.timestamp,
      lastSeenAt: incoming.timestamp,
    })
  }
  return next
}

type PendingSessionCodingMode = {
  sessionId: string
  mode: CodingModeId
  scope: 'session' | 'global'
  from?: string
}

type ChatStore = {
  sessions: Record<string, PerSessionState>
  sessionCodingMode: Record<string, CodingModeId>
  sessionAutoResolvedMode: Record<string, CodingModeId>
  sessionAutoRouteReason: Record<string, string>
  sessionPendingCodingMode: Record<string, CodingModeId>
  pendingSessionCodingMode: PendingSessionCodingMode | null

  getSession: (sessionId: string) => PerSessionState
  connectToSession: (sessionId: string, options?: { force?: boolean }) => void
  connectToWorker: (workerId: string) => void
  disconnectSession: (sessionId: string) => void
  suspendSession: (sessionId: string) => void
  sendMessage: (
    sessionId: string,
    content: string,
    attachments?: AttachmentRef[],
    options?: {
      displayContent?: string
      __internalDrain?: boolean
      hiddenPrompt?: string
      skillTag?: string
    },
  ) => void
  respondToPermission: (
    sessionId: string,
    requestId: string,
    allowed: boolean,
    options?: {
      rule?: PermissionRuleScope
      pattern?: string
      feedback?: string
      updatedInput?: Record<string, unknown>
    },
  ) => boolean
  setSessionRuntime: (sessionId: string, selection: RuntimeSelection, options?: { persist?: boolean }) => void

  setSessionPermissionMode: (sessionId: string, mode: PermissionMode) => void
  setSessionCodingMode: (
    sessionId: string,
    mode: CodingModeId,
    scope?: 'session' | 'global',
  ) => void
  resolveSessionCodingMode: (confirmed: boolean) => void
  hydrateSessionCodingMode: (sessionId: string) => Promise<void>
  setSessionDebugSubmode: (
    sessionId: string,
    submode: string,
    params: Record<string, unknown>,
  ) => void
  dismissAgentTaskNotification: (sessionId: string, toolUseId: string) => void
  stopGeneration: (sessionId: string) => void
  cancelTool: (sessionId: string, toolUseId?: string) => void
  reconcileStuckSession: (sessionId: string) => void
  loadHistory: (sessionId: string) => Promise<void>
  reloadHistory: (sessionId: string) => Promise<void>
  loadOlderHistory: (sessionId: string) => Promise<void>
  capMessageWindow: (sessionId: string) => void
  queueComposerPrefill: (
    sessionId: string,
    prefill: { text: string; attachments?: UIAttachment[]; hiddenPrompt?: string; skillTag?: string },
  ) => void

  setComposerDraft: (
    sessionId: string,
    draft: { text: string; attachments: UIAttachment[]; slashMenuOpen: boolean },
  ) => void

  clearComposerDraft: (sessionId: string) => void
  clearMessages: (sessionId: string) => void
  handleServerMessage: (sessionId: string, msg: ServerMessage) => void

  restoreRewind: (sessionId: string) => Promise<void>

  confirmSendAfterRewind: (sessionId: string) => Promise<void>

  cancelSendAfterRewind: (sessionId: string) => void

  requestModeSwitch: (sessionId: string, planPath: string) => void
  requestCuratorModeSwitch: (
    sessionId: string,
    implBlueprintPath: string,
    meta?: { slug?: string; template?: string; finalMdPath?: string },
  ) => void

  confirmModeSwitch: (sessionId: string, messageId: string) => void

  dismissModeSwitch: (sessionId: string, messageId: string) => void

  clearPendingEdits: (sessionId: string) => void

  clearKeptEdits: (sessionId: string) => void

  undoAllPendingEdits: (sessionId: string) => Promise<void>

  revertToTurnCheckpoint: (sessionId: string, suffixBatchIds: string[]) => Promise<void>

  undoToolEdits: (sessionId: string, toolUseId: string) => Promise<void>

  undoPendingEditFile: (sessionId: string, path: string) => Promise<void>

  keepPendingEditFile: (sessionId: string, path: string) => void

  resumePlanExecution: (sessionId: string, planPath: string) => void

  applyPlanCardDocument: (sessionId: string, messageId: string, markdown: string) => void

  resumeCuratorExecution: (sessionId: string, implBlueprintPath: string) => void

  continueCuratorWriting: (sessionId: string, slug?: string) => void

  resetDebugPiiStats: (sessionId: string) => void
}

export const ASK_QUESTION_TOOL_NAMES = new Set([
  'ask_question',
  'ask_user',
  'AskQuestion',
  'AskUserQuestion',
])
export function isAskQuestionToolName(name: string | undefined | null): boolean {
  if (!name) return false
  return (
    ASK_QUESTION_TOOL_NAMES.has(name) ||
    name.toLowerCase() === 'ask_question' ||
    name.toLowerCase() === 'ask_user'
  )
}

function isPlanSaveCall(toolName: string | undefined | null, input: unknown): boolean {
  if (toolName !== 'update_plan') return false
  if (!input || typeof input !== 'object') return false
  const action = (input as Record<string, unknown>).action
  return typeof action === 'string' && action === 'save'
}

function isExitPlanModeCall(toolName: string | undefined | null): boolean {
  return toolName === 'exit_plan_mode'
}

function isUpdatePlanSetCall(
  toolName: string | undefined | null,
  input: unknown,
): boolean {
  if (toolName !== 'update_plan') return false
  if (!input || typeof input !== 'object') return false
  return (input as Record<string, unknown>).action === 'set'
}

function isUpdatePlanUpdateCall(
  toolName: string | undefined | null,
  input: unknown,
): boolean {
  if (toolName !== 'update_plan') return false
  if (!input || typeof input !== 'object') return false
  return (input as Record<string, unknown>).action === 'update'
}

function normalizeUpdatePlanStatus(raw: string): PlanTodoStatus {
  const v = raw.trim().toLowerCase()
  if (v === 'completed' || v === 'complete' || v === 'done' || v === 'finished') return 'completed'
  if (v === 'in_progress') return 'in_progress'
  if (v === 'skipped' || v === 'cancelled' || v === 'canceled') return 'cancelled'
  return 'pending'
}

type PlanCardMessage = Extract<UIMessage, { type: 'plan_card' }>
type CuratorCardMessage = Extract<UIMessage, { type: 'curator_card' }>
type PlanCardTodo = PlanCardMessage['todos'][number]
type UpdatePlanTarget = { kind: 'plan' | 'curator'; idx: number }

function lastUserTextIdx(messages: UIMessage[]): number {
  for (let i = messages.length - 1; i >= 0; i--) {
    if (messages[i]!.type === 'user_text') return i
  }
  return -1
}

function findUpdatePlanTarget(messages: UIMessage[]): UpdatePlanTarget | null {
  const turnStart = lastUserTextIdx(messages)
  for (let j = messages.length - 1; j > turnStart; j--) {
    const sw = messages[j]!
    if (sw.type !== 'mode_switch_card' || sw.status !== 'switched' || sw.superseded) continue
    const curator = sw.handoffKind === 'curator'
    for (let i = j - 1; i >= 0; i--) {
      const m = messages[i]!
      if (!curator && m.type === 'plan_card' && m.planPath === sw.planPath) {
        return { kind: 'plan', idx: i }
      }
      if (
        curator &&
        m.type === 'curator_card' &&
        (m.implBlueprintPath === sw.planPath || m.finalMdPath === sw.planPath)
      ) {
        return { kind: 'curator', idx: i }
      }
    }
    break
  }
  for (let i = messages.length - 1; i > turnStart; i--) {
    const m = messages[i]!
    if (m.superseded) continue
    if (m.type === 'plan_card') return { kind: 'plan', idx: i }
    if (m.type === 'curator_card') return { kind: 'curator', idx: i }
  }
  return null
}

function planMatchKey(value: string): string {
  return value.replace(/[^\p{L}\p{N}]+/gu, '').toLowerCase()
}

function findPlanTodoIdx(
  todos: ReadonlyArray<{ id: string; content: string }>,
  stepId: string,
  titleHints: readonly string[],
): number {
  if (stepId) {
    const direct = todos.findIndex((t) => t.id === stepId)
    if (direct >= 0) return direct
    const idKey = planMatchKey(stepId)
    if (idKey) {
      const byKey = todos.findIndex((t) => planMatchKey(t.id) === idKey)
      if (byKey >= 0) return byKey
    }
  }
  for (const hint of titleHints) {
    const key = planMatchKey(hint)
    if (!key) continue
    const byTitle = todos.findIndex((t) => planMatchKey(t.content) === key)
    if (byTitle >= 0) return byTitle
  }
  return -1
}

function planTodosFromSetSteps(steps: unknown): PlanCardTodo[] {
  if (!Array.isArray(steps)) return []
  const todos: PlanCardTodo[] = []
  for (const s of steps) {
    if (!s || typeof s !== 'object') continue
    const o = s as Record<string, unknown>
    const id = typeof o.id === 'string' ? o.id.trim() : ''
    const content =
      (typeof o.title === 'string' && o.title) ||
      (typeof o.content === 'string' && o.content) ||
      ''
    if (!id || !content) continue
    const statusRaw = typeof o.status === 'string' ? o.status : ''
    const notes = typeof o.notes === 'string' && o.notes.trim() ? o.notes.trim() : null
    todos.push({
      id,
      content,
      status: statusRaw ? normalizeUpdatePlanStatus(statusRaw) : 'pending',
      ...(notes !== null ? { notes } : {}),
    })
  }
  return todos
}

function mergeSetTodosPreservingProgress(
  existing: readonly PlanCardTodo[],
  incoming: PlanCardTodo[],
): PlanCardTodo[] {
  return incoming.map((todo) => {
    if (todo.status !== 'pending') return todo
    const idx = findPlanTodoIdx(existing, todo.id, [todo.content])
    if (idx < 0) return todo
    const prev = existing[idx]!
    if (prev.status === 'pending') return todo
    const notes = todo.notes ?? prev.notes ?? null
    return { ...todo, status: prev.status, ...(notes !== null ? { notes } : {}) }
  })
}

const UPDATE_PLAN_RESULT_RE =
  /^(?:Updated step '([\s\S]*)': status=([a-z_]+)|Plan todo '([\s\S]*)' annotated \(status=([a-z_]+)\)\.?)$/

type PlanStepUpdate = {
  stepId: string
  titles: string[]
  status: PlanTodoStatus | null
  notes: string | null
}

function resolvePlanStepUpdate(input: unknown, resultText: string): PlanStepUpdate | null {
  if (!input || typeof input !== 'object') return null
  const obj = input as Record<string, unknown>
  const stepId = typeof obj.step_id === 'string' ? obj.step_id.trim() : ''
  const hint =
    (typeof obj.title === 'string' && obj.title.trim()) ||
    (typeof obj.content === 'string' && obj.content.trim()) ||
    ''
  const echoed = UPDATE_PLAN_RESULT_RE.exec(resultText.trim())
  const echoedTitle = echoed ? (echoed[1] ?? echoed[3] ?? '') : ''
  const echoedStatus = echoed ? (echoed[2] ?? echoed[4] ?? '') : ''
  const titles = [echoedTitle, hint].filter((v) => v.length > 0)
  if (!stepId && titles.length === 0) return null
  const statusRaw = echoedStatus || (typeof obj.status === 'string' ? obj.status : '')
  const notesRaw =
    typeof obj.notes === 'string' ? obj.notes : typeof obj.note === 'string' ? obj.note : null
  return {
    stepId,
    titles,
    status: statusRaw ? normalizeUpdatePlanStatus(statusRaw) : null,
    notes: notesRaw === null ? null : notesRaw.trim(),
  }
}

function applyPlanStepUpdate(
  todos: readonly PlanCardTodo[],
  update: PlanStepUpdate,
): PlanCardTodo[] | null {
  const idx = findPlanTodoIdx(todos, update.stepId, update.titles)
  if (idx < 0) return null
  const current = todos[idx]!
  const nextStatus = update.status ?? current.status
  const currentNotes = current.notes ?? null
  const notesChanged = update.notes !== null && update.notes !== currentNotes
  const next = [...todos]
  if (nextStatus === current.status && !notesChanged) return next
  next[idx] = {
    ...current,
    status: nextStatus,
    ...(notesChanged ? { notes: update.notes } : {}),
  }
  return next
}

function applyUpdatePlanToPlanCard(
  card: PlanCardMessage,
  action: 'set' | 'update',
  input: unknown,
  resultText: string,
): PlanCardMessage | null {
  let todos: PlanCardTodo[] | null
  if (action === 'set') {
    const incoming = planTodosFromSetSteps((input as Record<string, unknown> | null)?.steps)
    todos = incoming.length > 0 ? mergeSetTodosPreservingProgress(card.todos, incoming) : null
  } else {
    const update = resolvePlanStepUpdate(input, resultText)
    todos = update ? applyPlanStepUpdate(card.todos, update) : null
  }
  if (!todos) return null
  return {
    ...card,
    todos,
    markdown: card.markdown ? rewritePlanMarkdownTodos(card.markdown, todos) : card.markdown,
    pendingHydration: false,
    wasExecuted: true,
  }
}

function applyUpdatePlanToCuratorCard(
  card: CuratorCardMessage,
  action: 'set' | 'update',
  input: unknown,
  resultText: string,
): CuratorCardMessage | null {
  const existing = card.todos ?? []
  let todos: PlanCardTodo[] | null
  if (action === 'set') {
    const incoming = planTodosFromSetSteps((input as Record<string, unknown> | null)?.steps)
    todos = incoming.length > 0 ? mergeSetTodosPreservingProgress(existing, incoming) : null
  } else {
    const update = resolvePlanStepUpdate(input, resultText)
    todos = update ? applyPlanStepUpdate(existing, update) : null
  }
  if (!todos) return null
  return { ...card, todos, pendingHydration: false, wasExecuted: true }
}

function upgradedUpdatePlanCard(
  messages: UIMessage[],
  target: UpdatePlanTarget,
  action: 'set' | 'update',
  input: unknown,
  resultText: string,
): UIMessage | null {
  const card = messages[target.idx]
  if (!card) return null
  if (target.kind === 'plan' && card.type === 'plan_card') {
    return applyUpdatePlanToPlanCard(card, action, input, resultText)
  }
  if (target.kind === 'curator' && card.type === 'curator_card') {
    return applyUpdatePlanToCuratorCard(card, action, input, resultText)
  }
  return null
}

function locateUpdatePlanTarget(
  messages: UIMessage[],
  cardId: string,
  kind: 'plan' | 'curator',
): UpdatePlanTarget | null {
  const idx = messages.findIndex(
    (m) => m.id === cardId && m.type === (kind === 'plan' ? 'plan_card' : 'curator_card'),
  )
  if (idx >= 0) return { kind, idx }
  return findUpdatePlanTarget(messages)
}

function makePendingPlanCardFromUpdatePlan(
  input: unknown,
  sourceToolUseId: string,
): Extract<UIMessage, { type: 'plan_card' }> {
  const obj = input && typeof input === 'object' ? (input as Record<string, unknown>) : {}
  const planName =
    (typeof obj.plan_name === 'string' && (obj.plan_name as string)) ||
    (typeof obj.title === 'string' && (obj.title as string)) ||
    'plan'
  const fileName = planName.endsWith('.plan.md') ? planName : `${planName}.plan.md`
  const title =
    typeof obj.title === 'string' && (obj.title as string).trim()
      ? (obj.title as string).trim()
      : planName
  const overview =
    typeof obj.description === 'string' ? (obj.description as string) : ''
  return {
    id: nextId(),
    type: 'plan_card',
    timestamp: Date.now(),
    planPath: '',
    fileName,
    title,
    overview,
    todos: [],
    status: 'writing',
    sourceToolUseId,
    source: 'update_plan_save',
  }
}

function makePendingPlanCardFromExitPlanMode(
  input: unknown,
  sourceToolUseId: string,
): Extract<UIMessage, { type: 'plan_card' }> {
  const obj = input && typeof input === 'object' ? (input as Record<string, unknown>) : {}
  const planContent = typeof obj.plan_content === 'string' ? (obj.plan_content as string) : ''
  const parsed = parsePlanMarkdown(planContent)
  const todos = parsed.todos.map((t) => ({
    id: t.id,
    content: t.content,
    status: t.status as PlanTodoStatus,
  }))
  const fileName = parsed.name ? `${parsed.name}.plan.md` : 'plan.plan.md'
  return {
    id: nextId(),
    type: 'plan_card',
    timestamp: Date.now(),
    planPath: '',
    fileName,
    title: parsed.title || parsed.name || 'Plan',
    overview: parsed.overview,
    todos,
    markdown: planContent,
    status: 'writing',
    sourceToolUseId,
    source: 'exit_plan_mode',
  }
}

function upgradePlanCardFromResult(
  card: Extract<UIMessage, { type: 'plan_card' }>,
  rawContent: unknown,
  isError: boolean,
): Extract<UIMessage, { type: 'plan_card' }> {
  if (isError) {
    return {
      ...card,
      status: 'failed',
      error:
        (typeof rawContent === 'string'
          ? rawContent
          : extractTextFromRawContent(rawContent)) ||
        (t('plan.failedHint') || 'Plan generation did not finish.'),
    }
  }
  const text = typeof rawContent === 'string' ? rawContent : extractTextFromRawContent(rawContent)

  if (card.source === 'exit_plan_mode') {
    const exited = parseExitPlanModeResult(text)
    if (!exited) {
      return { ...card, status: 'completed' }
    }
    const wrappedMd = exited.markdown
    if (wrappedMd) {
      const parsed = parsePlanMarkdown(wrappedMd)
      const todos = parsed.todos.map((t) => ({
        id: t.id,
        content: t.content,
        status: t.status as PlanTodoStatus,
      }))
      return {
        ...card,
        status: 'completed',
        planPath: exited.planPath || card.planPath,
        fileName:
          planFileNameFromPath(exited.planPath) || card.fileName,
        title: parsed.title || parsed.name || card.title,
        overview: parsed.overview || card.overview,
        todos: todos.length > 0 ? todos : card.todos,
        markdown: wrappedMd,
      }
    }
    return {
      ...card,
      status: 'completed',
      planPath: exited.planPath,
      fileName: planFileNameFromPath(exited.planPath) || card.fileName,
    }
  }

  const saved = parseSavedPlanResult(text)
  if (!saved) return { ...card, status: 'completed', markdown: text }
  const parsed = parsePlanMarkdown(saved.markdown)
  const todos = parsed.todos.map((t) => ({
    id: t.id,
    content: t.content,
    status: t.status as PlanTodoStatus,
  }))
  return {
    ...card,
    status: 'completed',
    planPath: saved.planPath,
    fileName: planFileNameFromPath(saved.planPath) || card.fileName,
    title: parsed.title || card.title,
    overview: parsed.overview || card.overview,
    todos: todos.length > 0 ? todos : card.todos,
    markdown: saved.markdown,
  }
}

function findReplaceablePlanCardIdx(messages: UIMessage[]): number {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]!
    if (m.type === 'plan_card') {
      if (m.source === 'update_plan_save') return i
      if (m.source === 'exit_plan_mode' && m.status === 'writing') return i
      return -1
    }
    if (
      m.type === 'user_text' ||
      m.type === 'mode_switch_card' ||
      m.type === 'curator_card' ||
      m.type === 'plan_question_answers'
    ) {
      return -1
    }
  }
  return -1
}

function isExitCuratorModeCall(toolName: string | undefined | null): boolean {
  return toolName === 'exit_curator_mode'
}

const CURATOR_DELIVERY_LEAD_RE = /^(?:Error:\s*)?(?:Curator document delivered|Exited Curator mode)/

function isCuratorDeliveryText(text: string, toolName: string | null | undefined): boolean {
  if (!hasCuratorEnvelope(text)) return false
  if (toolName) return isExitCuratorModeCall(toolName)
  return CURATOR_DELIVERY_LEAD_RE.test(text.trimStart())
}

function curatorCardFromDelivery(
  parsed: ParsedCurator,
  input: unknown,
  sourceToolUseId: string,
  timestamp: number,
): CuratorCardMessage {
  const obj = input && typeof input === 'object' ? (input as Record<string, unknown>) : {}
  const inputBody = typeof obj.final_content === 'string' ? obj.final_content.trim() : ''
  const fallbackBody = inputBody || parsed.body
  return {
    id: nextId(),
    type: 'curator_card',
    timestamp,
    slug: parsed.slug,
    template: parsed.template,
    templateId: parsed.templateId || parsed.template,
    finalMdPath: parsed.finalMdPath,
    implBlueprintPath: parsed.implBlueprintPath,
    docxPath: parsed.docxPath,
    title: parsed.title || extractCuratorTitle(fallbackBody) || parsed.slug,
    summary: parsed.summary || undefined,
    finalChars: parsed.finalChars,
    fallbackBody,
    fallbackTruncated: !inputBody && parsed.bodyTruncated,
    sourceToolUseId,
  }
}

function latestCuratorSlug(messages: UIMessage[]): string {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]!
    if (m.type === 'curator_card' && m.slug) return m.slug
    if (m.type !== 'tool_use' || m.toolName !== 'enter_curator_mode') continue
    for (let j = i + 1; j < messages.length; j++) {
      const r = messages[j]!
      if (r.type !== 'tool_result' || r.toolUseId !== m.toolUseId) continue
      const report = parseCuratorSessionReport(extractTextFromRawContent(r.content))
      if (report?.slug) return report.slug
      break
    }
    const input = m.input && typeof m.input === 'object' ? (m.input as Record<string, unknown>) : {}
    if (typeof input.slug === 'string' && input.slug.trim()) return input.slug.trim()
  }
  return ''
}

function resolveDanglingPlanCards(messages: UIMessage[]): UIMessage[] {
  let changed = false
  const next = messages.map((m) => {
    if (m.type === 'plan_card' && m.status === 'writing') {
      changed = true
      return {
        ...m,
        status: 'failed' as const,
        error:
          m.error ||
          (t('plan.failedHint') ||
            'Plan generation did not finish. Ask the assistant to try again.'),
      }
    }
    return m
  })
  return changed ? next : messages
}

type PendingPlanStart = {
  planPath: string
  kind: 'plan' | 'curator'
  switchMessageId: string | null
}

const pendingPlanStartsBySession = new Map<string, PendingPlanStart>()

function matchesHandoffPath(
  m: UIMessage,
  planPath: string,
): m is PlanCardMessage | CuratorCardMessage {
  if (m.type === 'plan_card') return m.planPath === planPath
  if (m.type === 'curator_card') {
    return m.implBlueprintPath === planPath || m.finalMdPath === planPath
  }
  return false
}
function extractTextFromRawContent(content: unknown): string {
  if (typeof content === 'string') return content
  if (Array.isArray(content)) {
    return content
      .map((c) =>
        c && typeof c === 'object' && typeof (c as { text?: unknown }).text === 'string'
          ? ((c as { text: string }).text)
          : '',
      )
      .filter((s) => s.length > 0)
      .join('\n')
  }
  if (content && typeof content === 'object') {
    const t = (content as { text?: unknown }).text
    if (typeof t === 'string') return t
  }
  return ''
}

function normalizeAnswerValue(value: unknown): string | string[] {
  if (value == null) return ''
  if (typeof value === 'string') return value
  if (Array.isArray(value)) {
    const labels = value
      .map((entry) => {
        if (typeof entry === 'string') return entry.trim()
        if (entry && typeof entry === 'object') {
          const o = entry as Record<string, unknown>
          const candidate =
            (typeof o.label === 'string' && o.label) ||
            (typeof o.text === 'string' && o.text) ||
            (typeof o.id === 'string' && o.id) ||
            ''
          return typeof candidate === 'string' ? candidate.trim() : ''
        }
        return ''
      })
      .filter((s) => s.length > 0)
    if (labels.length === 0) return ''
    if (labels.length === 1) return labels[0] ?? ''
    return labels
  }
  return ''
}

function collectPlanAnswerItems(
  rawInput: unknown,
  updatedInput: Record<string, unknown>,
): Array<{ question: string; answer: string | string[] }> {
  const skipped = updatedInput.skipped === true
  const answers =
    updatedInput.answers && typeof updatedInput.answers === 'object'
      ? (updatedInput.answers as Record<string, unknown>)
      : {}
  const out: Array<{ question: string; answer: string | string[] }> = []
  const obj =
    rawInput && typeof rawInput === 'object' ? (rawInput as Record<string, unknown>) : {}
  const rawQs = Array.isArray(obj.questions)
    ? (obj.questions as unknown[])
    : typeof obj.question === 'string' || typeof obj.prompt === 'string'
      ? [obj]
      : []
  rawQs.forEach((q, idx) => {
    if (!q || typeof q !== 'object') return
    const o = q as Record<string, unknown>
    const prompt =
      typeof o.prompt === 'string'
        ? (o.prompt as string)
        : typeof o.question === 'string'
          ? (o.question as string)
          : ''
    if (!prompt.trim()) return
    const qid = typeof o.id === 'string' && o.id ? (o.id as string) : `q-${idx}`
    const answer = (() => {
      if (skipped) return ''
      const direct = answers[qid]
      if (direct !== undefined) {
        const normalized = normalizeAnswerValue(direct)
        if ((typeof normalized === 'string' && normalized) || Array.isArray(normalized)) {
          return normalized
        }
      }
      const byPrompt = answers[prompt]
      if (byPrompt !== undefined) {
        const normalized = normalizeAnswerValue(byPrompt)
        if ((typeof normalized === 'string' && normalized) || Array.isArray(normalized)) {
          return normalized
        }
      }
      return ''
    })()
    out.push({ question: prompt, answer })
  })
  return out
}

function syncTasksAfterTurnEnd(sessionId: string, stopped: boolean) {
  void useCLITaskStore
    .getState()
    .refreshTasks(sessionId)
    .finally(() => {
      useCLITaskStore.getState().finalizeTasksOnTurnEnd(sessionId, stopped)
    })
}

const TODO_TOOL_NAMES = new Set(['TodoWrite', 'todo_write'])
const TASK_TOOL_NAMES = new Set([
  'TaskCreate',
  'TaskUpdate',
  'TaskGet',
  'TaskList',
  'TodoWrite',
  'task_create',
  'task_update',
  'task_get',
  'task_list',
  'todo_write',
])
const pendingTaskToolUseIdsBySession = new Map<string, Set<string>>()

function getOrCreateSessionSet(
  bucket: Map<string, Set<string>>,
  sessionId: string,
): Set<string> {
  let set = bucket.get(sessionId)
  if (!set) {
    set = new Set<string>()
    bucket.set(sessionId, set)
  }
  return set
}

function deleteSessionToolUseId(
  bucket: Map<string, Set<string>>,
  sessionId: string,
  toolUseId: string,
): boolean {
  const set = bucket.get(sessionId)
  if (!set) return false
  const had = set.delete(toolUseId)
  if (set.size === 0) bucket.delete(sessionId)
  return had
}

const SUBAGENT_PARENT_TOOL_NAMES = new Set([
  'delegate',
  'delegate_parallel',
  'swarm',
  'llm_task',
  'task',
  'Task',
  'Agent',
  'spawn_workers',
])

function isSubagentParentTool(name: string): boolean {
  return SUBAGENT_PARENT_TOOL_NAMES.has(name)
}

const BROWSER_FAMILY_TOOLS = new Set([
  'browser',
  'browser_open',
  'browser_delegate',
  'text_browser',
])

function isBrowserFamilyTool(name: string): boolean {
  return BROWSER_FAMILY_TOOLS.has(name)
}

function extractBrowserToolUrl(input: unknown): string | null {
  if (!input || typeof input !== 'object') return null
  const obj = input as Record<string, unknown>
  for (const key of ['url', 'href', 'target_url', 'targetUrl']) {
    const v = obj[key]
    if (typeof v === 'string' && v.trim()) return v.trim()
  }
  return null
}

function subagentChunkToEntry(
  kind: string,
  delta: string,
): AgentTimelineEntry {
  const text = delta ?? ''
  switch (kind) {
    case 'Thinking':
      return { kind: 'thinking', text }
    case 'ToolCall': {
      const parts = text.split(/\s+/).filter(Boolean)
      const name = parts[0] ?? text
      const summary = parts.slice(1).join(' ')
      return { kind: 'tool_call', name, summary }
    }
    case 'ToolResult': {
      const isError = /^error:/i.test(text) || /^failed:/i.test(text)
      const parts = text.split(/\s+/).filter(Boolean)
      const name = parts[0] ?? ''
      const preview = parts.slice(1).join(' ') || text
      return { kind: 'tool_result', name, preview, isError }
    }
    case 'Status':
      return { kind: 'status', text }
    case 'Chunk':
    default:
      return { kind: 'text', text }
  }
}

type PendingWorkerTimelineEvent = {
  parentToolUseId: string
  workerId: string
  kind: string
  payload: Record<string, unknown>
  at: number
}

const pendingWorkerEventsBySession = new Map<string, PendingWorkerTimelineEvent[]>()
const workerEventFlushTimerBySession = new Map<string, ReturnType<typeof setTimeout>>()

function applyWorkerEventToTimeline(
  timeline: AgentTimeline,
  kind: string,
  payload: Record<string, unknown> | undefined,
  at: number,
): AgentTimeline {
  const detail = typeof payload?.detail === 'string' ? payload.detail : ''
  const action = typeof payload?.action === 'string' ? payload.action : kind
  const text = detail ? `${action}: ${detail}` : action
  const merged = appendTimelineEntry(timeline, subagentChunkToEntry('Status', text), at)
  if (kind === 'completed') {
    const summary = typeof payload?.summary === 'string' ? payload.summary : undefined
    return {
      ...merged,
      status: payload?.success !== false ? 'completed' : 'error',
      ...(summary ? { finalOutput: summary } : {}),
    }
  }
  if (kind === 'stopped') return { ...merged, status: 'error' }
  return merged
}

function flushWorkerTimelineEvents(sessionId: string): void {
  workerEventFlushTimerBySession.delete(sessionId)
  const events = pendingWorkerEventsBySession.get(sessionId)
  pendingWorkerEventsBySession.delete(sessionId)
  if (!events || events.length === 0) return
  useChatStore.setState((state) => ({
    sessions: updateSessionIn(state.sessions, sessionId, (s) => {
      let timelines = s.subagentTimelines
      for (const ev of events) {
        const bucket = timelines[ev.parentToolUseId] ?? {
          parentToolUseId: ev.parentToolUseId,
          parentToolName: 'spawn_workers',
          agents: {},
        }
        const prevTimeline: AgentTimeline = bucket.agents[ev.workerId] ?? {
          agentId: ev.workerId,
          status: 'running',
          entries: [],
          startedAt: ev.at,
          updatedAt: ev.at,
        }
        const nextTimeline = applyWorkerEventToTimeline(prevTimeline, ev.kind, ev.payload, ev.at)
        timelines = {
          ...timelines,
          [ev.parentToolUseId]: {
            ...bucket,
            agents: {
              ...bucket.agents,
              [ev.workerId]: nextTimeline,
            },
          },
        }
      }
      return { subagentTimelines: timelines }
    }),
  }))
}

function updateWorkerSubagentTimeline(
  sessionId: string,
  parentToolUseId: string,
  workerId: string,
  kind: string,
  payload: Record<string, unknown>,
) {
  const ev: PendingWorkerTimelineEvent = {
    parentToolUseId,
    workerId,
    kind,
    payload,
    at: Date.now(),
  }
  const list = pendingWorkerEventsBySession.get(sessionId)
  if (list) list.push(ev)
  else pendingWorkerEventsBySession.set(sessionId, [ev])
  if (workerEventFlushTimerBySession.has(sessionId)) return
  workerEventFlushTimerBySession.set(
    sessionId,
    setTimeout(() => flushWorkerTimelineEvents(sessionId), 80),
  )
}

const MAX_TIMELINE_ENTRY_CHARS = 100_000
const MAX_TIMELINE_ENTRIES = 800

function truncatedCharsNote(count: number): string {
  return t('chat.truncatedChars', { count })
}

function capTimelineText(text: string): string {
  if (text.length <= MAX_TIMELINE_ENTRY_CHARS) return text
  return `${t('chat.truncatedEarlier')}\n${text.slice(text.length - MAX_TIMELINE_ENTRY_CHARS)}`
}

function appendTimelineEntry(
  timeline: AgentTimeline,
  entry: AgentTimelineEntry,
  now: number,
): AgentTimeline {
  const entries = timeline.entries
  const last = entries[entries.length - 1]
  if (
    last &&
    (entry.kind === 'text' || entry.kind === 'thinking') &&
    last.kind === entry.kind
  ) {
    const merged: AgentTimelineEntry = {
      kind: entry.kind,
      text: capTimelineText(`${last.text}${entry.text}`),
    }
    return {
      ...timeline,
      entries: [...entries.slice(0, -1), merged],
      updatedAt: now,
    }
  }
  const appended = [...entries, entry]
  return {
    ...timeline,
    entries:
      appended.length > MAX_TIMELINE_ENTRIES
        ? appended.slice(appended.length - MAX_TIMELINE_ENTRIES)
        : appended,
    updatedAt: now,
  }
}

const MAX_TIMELINE_FINAL_OUTPUT_CHARS = 20_000

function capFinalOutputText(text: string | undefined): string | undefined {
  if (text === undefined) return undefined
  if (text.length <= MAX_TIMELINE_FINAL_OUTPUT_CHARS) return text
  return `${text.slice(0, MAX_TIMELINE_FINAL_OUTPUT_CHARS)}\n${truncatedCharsNote(text.length - MAX_TIMELINE_FINAL_OUTPUT_CHARS)}`
}

function extractToolResultText(content: unknown): string | undefined {
  if (typeof content === 'string') return capFinalOutputText(content)
  if (Array.isArray(content)) {
    return capFinalOutputText(
      content
        .map((chunk) => {
          if (typeof chunk === 'string') return chunk
          if (chunk && typeof chunk === 'object' && 'text' in chunk) {
            const t = (chunk as { text?: unknown }).text
            return typeof t === 'string' ? t : ''
          }
          return ''
        })
        .filter(Boolean)
        .join('\n') || undefined,
    )
  }
  if (content && typeof content === 'object') {
    try {
      return capFinalOutputText(JSON.stringify(content))
    } catch {
      return undefined
    }
  }
  return undefined
}

function markSubagentBucketStatus(
  timelines: Record<string, SubagentTimelineBucket>,
  parentId: string,
  status: AgentTimeline['status'],
  finalOutput?: string,
): Record<string, SubagentTimelineBucket> {
  const bucket = timelines[parentId]
  if (!bucket) return timelines
  const nextAgents: Record<string, AgentTimeline> = {}
  for (const [agentId, tl] of Object.entries(bucket.agents)) {
    nextAgents[agentId] = {
      ...tl,
      status: tl.status === 'error' ? tl.status : status,
      finalOutput: finalOutput ?? tl.finalOutput,
      updatedAt: Date.now(),
    }
  }
  return { ...timelines, [parentId]: { ...bucket, agents: nextAgents } }
}

const planModeBlockedToolUseIdsBySession = new Map<string, Set<string>>()

const updatePlanInlineToolUseIdsBySession = new Map<string, Set<string>>()

const completedToolUseIdsBySession = new Map<string, Set<string>>()

const resolvedPermissionIdsBySession = new Map<string, Set<string>>()

const MAX_TRACKED_IDS_PER_SESSION = 512

function rememberSessionId(
  bucket: Map<string, Set<string>>,
  sessionId: string,
  id: string,
): void {
  const set = getOrCreateSessionSet(bucket, sessionId)
  set.delete(id)
  set.add(id)
  if (set.size > MAX_TRACKED_IDS_PER_SESSION) {
    const oldest = set.values().next().value
    if (oldest !== undefined) set.delete(oldest)
  }
}

type PendingPlanUpdate = {
  kind: 'plan' | 'curator'
  cardId: string
  action: 'set' | 'update'
  toolName: string
  input: unknown
  timestamp: number
  parentToolUseId?: string
  codingMode?: string
  codingModeAuto?: boolean
  debugSubmode?: string
}

type ToolModeFields = {
  codingMode?: string
  codingModeAuto?: boolean
  debugSubmode?: string
}

function toolModeFields(
  codingMode: unknown,
  codingModeAuto: unknown,
  debugSubmode: unknown,
): ToolModeFields {
  const mode = typeof codingMode === 'string' ? codingMode.trim() : ''
  const submode = typeof debugSubmode === 'string' ? debugSubmode.trim() : ''
  return {
    ...(mode ? { codingMode: mode } : {}),
    ...(codingModeAuto === true ? { codingModeAuto: true } : {}),
    ...(submode ? { debugSubmode: submode } : {}),
  }
}

const pendingPlanUpdatesBySession = new Map<string, Map<string, PendingPlanUpdate>>()

function rememberPendingPlanUpdate(
  sessionId: string,
  toolUseId: string,
  entry: PendingPlanUpdate,
): void {
  let map = pendingPlanUpdatesBySession.get(sessionId)
  if (!map) {
    map = new Map()
    pendingPlanUpdatesBySession.set(sessionId, map)
  }
  map.set(toolUseId, entry)
}

function takePendingPlanUpdate(sessionId: string, toolUseId: string): PendingPlanUpdate | undefined {
  const map = pendingPlanUpdatesBySession.get(sessionId)
  if (!map) return undefined
  const entry = map.get(toolUseId)
  if (!entry) return undefined
  map.delete(toolUseId)
  if (map.size === 0) pendingPlanUpdatesBySession.delete(sessionId)
  return entry
}

const INTERRUPTED_RESULT_CONTENT = '[interrupted]'

type ToolUseMessage = Extract<UIMessage, { type: 'tool_use' }>
type ToolResultMessage = Extract<UIMessage, { type: 'tool_result' }>

function isSyntheticInterruptedResult(m: UIMessage): boolean {
  return (
    m.type === 'tool_result' &&
    m.meta?.interrupted === true &&
    m.content === INTERRUPTED_RESULT_CONTENT
  )
}

function stripPendingArgs(m: ToolUseMessage): ToolUseMessage {
  const { pendingArgs: _pendingArgs, ...rest } = m
  return rest
}

function normalizeToolRunMeta(raw: unknown): ToolRunMeta | undefined {
  if (!raw || typeof raw !== 'object') return undefined
  const o = raw as Record<string, unknown>
  const pickNumber = (a: unknown, b: unknown): number | undefined =>
    typeof a === 'number' && Number.isFinite(a)
      ? a
      : typeof b === 'number' && Number.isFinite(b)
        ? b
        : undefined
  const pickBool = (a: unknown, b: unknown): boolean | undefined =>
    typeof a === 'boolean' ? a : typeof b === 'boolean' ? b : undefined
  const meta: ToolRunMeta = {}
  const exitCode = pickNumber(o.exitCode, o.exit_code)
  if (exitCode !== undefined) meta.exitCode = exitCode
  const durationMs = pickNumber(o.durationMs, o.duration_ms)
  if (durationMs !== undefined) meta.durationMs = durationMs
  const truncated = pickBool(o.truncated, undefined)
  if (truncated !== undefined) meta.truncated = truncated
  const ref =
    typeof o.fullOutputRef === 'string'
      ? o.fullOutputRef
      : typeof o.full_output_ref === 'string'
        ? o.full_output_ref
        : ''
  if (ref) meta.fullOutputRef = ref
  if (typeof o.cwd === 'string' && o.cwd) meta.cwd = o.cwd
  const timedOut = pickBool(o.timedOut, o.timed_out)
  if (timedOut !== undefined) meta.timedOut = timedOut
  const interrupted = pickBool(o.interrupted, undefined)
  if (interrupted !== undefined) meta.interrupted = interrupted
  const images = normalizeToolResultImages(o.images)
  if (images) meta.images = images
  return Object.keys(meta).length > 0 ? meta : undefined
}

const MAX_TOOL_RESULT_IMAGES = 64

function normalizeToolResultImages(raw: unknown): ToolResultImage[] | undefined {
  if (!Array.isArray(raw) || raw.length === 0) return undefined
  const dimension = (value: unknown): number | undefined =>
    typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : undefined
  const images: ToolResultImage[] = []
  const seen = new Set<string>()
  for (const entry of raw) {
    if (!entry || typeof entry !== 'object') continue
    const o = entry as Record<string, unknown>
    const path = typeof o.path === 'string' ? o.path.trim() : ''
    if (!path || seen.has(path)) continue
    seen.add(path)
    const image: ToolResultImage = { path }
    const mimeRaw =
      typeof o.mime === 'string'
        ? o.mime
        : typeof o.mimeType === 'string'
          ? o.mimeType
          : typeof o.mime_type === 'string'
            ? o.mime_type
            : ''
    const mime = mimeRaw.trim().toLowerCase()
    if (mime) image.mime = mime
    const width = dimension(o.width)
    if (width !== undefined) image.width = width
    const height = dimension(o.height)
    if (height !== undefined) image.height = height
    const bytes =
      typeof o.bytes === 'number' && Number.isFinite(o.bytes) && o.bytes >= 0 ? o.bytes : undefined
    if (bytes !== undefined) image.bytes = bytes
    images.push(image)
    if (images.length >= MAX_TOOL_RESULT_IMAGES) break
  }
  return images.length > 0 ? images : undefined
}

function withInterruptedToolResults(sessionId: string, messages: UIMessage[]): UIMessage[] {
  const turnStart = lastUserTextIdx(messages)
  const resolved = new Set<string>()
  for (let i = turnStart + 1; i < messages.length; i++) {
    const m = messages[i]!
    if (m.type === 'tool_result') resolved.add(m.toolUseId)
  }
  const additions: ToolResultMessage[] = []
  const now = Date.now()
  for (let i = turnStart + 1; i < messages.length; i++) {
    const m = messages[i]!
    if (m.type !== 'tool_use' || !m.toolUseId || resolved.has(m.toolUseId)) continue
    resolved.add(m.toolUseId)
    rememberSessionId(completedToolUseIdsBySession, sessionId, m.toolUseId)
    additions.push({
      id: nextId(),
      type: 'tool_result',
      toolUseId: m.toolUseId,
      content: INTERRUPTED_RESULT_CONTENT,
      isError: true,
      timestamp: now,
      meta: { interrupted: true },
      ...(m.parentToolUseId ? { parentToolUseId: m.parentToolUseId } : {}),
    })
  }
  return additions.length > 0 ? [...messages, ...additions] : messages
}

type LiveToolCall = {
  messageId: string | null
  toolUseId: string
  realId: boolean
  toolName: string
  callIndex: number | null
  args: string
  dirty: boolean
  gap: boolean
}

const liveToolCallsBySession = new Map<string, LiveToolCall[]>()
const liveToolFlushTimerBySession = new Map<string, ReturnType<typeof setTimeout>>()
const liveToolFlushAtBySession = new Map<string, number>()
const LIVE_TOOL_ARGS_FLUSH_MS = 80
let liveToolSeq = 0

function isLiveCardTool(toolName: string): boolean {
  return (
    toolName !== 'update_plan' &&
    !isExitPlanModeCall(toolName) &&
    !isAskQuestionToolName(toolName)
  )
}

function temporaryToolUseId(callIndex: number | null): string {
  liveToolSeq += 1
  return `pending-${callIndex ?? 'tool'}-${liveToolSeq}`
}

function liveToolCallsOf(sessionId: string): LiveToolCall[] {
  let list = liveToolCallsBySession.get(sessionId)
  if (!list) {
    list = []
    liveToolCallsBySession.set(sessionId, list)
  }
  return list
}

function cancelLiveToolFlush(sessionId: string): void {
  const timer = liveToolFlushTimerBySession.get(sessionId)
  if (timer !== undefined) {
    clearTimeout(timer)
    liveToolFlushTimerBySession.delete(sessionId)
  }
}

function resetLiveToolCalls(sessionId: string): LiveToolCall[] {
  cancelLiveToolFlush(sessionId)
  liveToolFlushAtBySession.delete(sessionId)
  const list = liveToolCallsBySession.get(sessionId) ?? []
  liveToolCallsBySession.delete(sessionId)
  return list
}

function parsedLiveInput(args: string, fallback: unknown): unknown {
  const parsed = parsePartialJson(args)
  return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : fallback
}

function liveCallForDelta(
  sessionId: string,
  toolName: string,
  callIndex: number,
  toolUseId: string | undefined,
): { call: LiveToolCall; created: boolean } {
  const list = liveToolCallsOf(sessionId)
  const compatible = (c: LiveToolCall) => !toolUseId || !c.realId || c.toolUseId === toolUseId
  let call = toolUseId ? list.find((c) => c.toolUseId === toolUseId) : undefined
  if (!call) {
    call = list.find(
      (c) => c.callIndex === callIndex && c.toolName === toolName && compatible(c),
    )
  }
  if (!call) {
    call = list.find((c) => c.callIndex === null && c.toolName === toolName && compatible(c))
  }
  if (call) {
    if (call.callIndex === null) call.callIndex = callIndex
    if (toolUseId && !call.realId) {
      call.toolUseId = toolUseId
      call.realId = true
      call.dirty = true
    }
    return { call, created: false }
  }
  const fresh: LiveToolCall = {
    messageId: null,
    toolUseId: toolUseId ?? temporaryToolUseId(callIndex),
    realId: Boolean(toolUseId),
    toolName,
    callIndex,
    args: '',
    dirty: false,
    gap: false,
  }
  list.push(fresh)
  return { call: fresh, created: true }
}

function liveCallForContentStart(
  sessionId: string,
  toolUseId: string,
  toolName: string,
): { call: LiveToolCall; created: boolean } {
  const list = liveToolCallsOf(sessionId)
  const call =
    list.find((c) => c.toolUseId === toolUseId) ??
    list.find((c) => !c.realId && c.toolName === toolName)
  if (call) {
    if (!call.realId) {
      call.toolUseId = toolUseId
      call.realId = true
      call.dirty = true
    }
    return { call, created: false }
  }
  const fresh: LiveToolCall = {
    messageId: null,
    toolUseId,
    realId: true,
    toolName,
    callIndex: null,
    args: '',
    dirty: false,
    gap: false,
  }
  list.push(fresh)
  return { call: fresh, created: true }
}

function takeLiveToolCall(
  sessionId: string,
  toolUseId: string,
  toolName: string,
): LiveToolCall | null {
  const list = liveToolCallsBySession.get(sessionId)
  if (!list || list.length === 0) return null
  let idx = toolUseId ? list.findIndex((c) => c.toolUseId === toolUseId) : -1
  if (idx < 0) idx = list.findIndex((c) => !c.realId && c.toolName === toolName)
  if (idx < 0) return null
  const [call] = list.splice(idx, 1)
  if (list.length === 0) {
    liveToolCallsBySession.delete(sessionId)
    cancelLiveToolFlush(sessionId)
  }
  return call ?? null
}

function applyLiveToolArgsDelta(
  call: LiveToolCall,
  delta: { text?: string; offset?: number; argsSnapshot?: string; resync?: boolean },
): boolean {
  const snapshot = typeof delta.argsSnapshot === 'string' ? delta.argsSnapshot : null
  if (delta.resync === true && snapshot !== null) {
    call.gap = false
    if (snapshot === call.args) return false
    call.args = snapshot
    return true
  }
  if (typeof delta.text === 'string') {
    if (call.gap) return false
    const offset =
      typeof delta.offset === 'number' && delta.offset >= 0 ? delta.offset : call.args.length
    if (offset > call.args.length) {
      if (snapshot !== null) {
        call.args = snapshot
        return true
      }
      call.gap = true
      return false
    }
    const end = offset + delta.text.length
    if (end <= call.args.length && call.args.slice(offset, end) === delta.text) return false
    call.args = call.args.slice(0, offset) + delta.text
    return true
  }
  if (snapshot !== null && snapshot !== call.args) {
    call.args = snapshot
    return true
  }
  return false
}

function flushLiveToolCalls(sessionId: string): void {
  cancelLiveToolFlush(sessionId)
  liveToolFlushAtBySession.set(sessionId, Date.now())
  const list = liveToolCallsBySession.get(sessionId)
  if (!list) return
  const dirty = new Map<string, LiveToolCall>()
  for (const call of list) {
    if (call.dirty && call.messageId) {
      call.dirty = false
      dirty.set(call.messageId, call)
    }
  }
  if (dirty.size === 0) return
  useChatStore.setState((state) => ({
    sessions: updateSessionIn(state.sessions, sessionId, (s) => {
      let messages: UIMessage[] | null = null
      let inFlight = inFlightToolsOf(s)
      let remaining = dirty.size
      for (let i = s.messages.length - 1; i >= 0 && remaining > 0; i--) {
        const m = s.messages[i]!
        if (m.type !== 'tool_use') continue
        const call = dirty.get(m.id)
        if (!call) continue
        remaining -= 1
        if (!messages) messages = [...s.messages]
        inFlight = renameToolInFlight(inFlight, m.toolUseId, call.toolUseId)
        messages[i] = {
          ...m,
          toolUseId: call.toolUseId,
          pendingArgs: call.args,
          input: parsedLiveInput(call.args, m.input),
          ...(call.callIndex !== null ? { callIndex: call.callIndex } : {}),
        }
      }
      return messages ? { messages, ...inFlightToolsPatch(s, inFlight) } : {}
    }),
  }))
}

function scheduleLiveToolFlush(sessionId: string): void {
  if (liveToolFlushTimerBySession.has(sessionId)) return
  const lastAt = liveToolFlushAtBySession.get(sessionId) ?? 0
  const wait = Math.max(0, LIVE_TOOL_ARGS_FLUSH_MS - (Date.now() - lastAt))
  liveToolFlushTimerBySession.set(
    sessionId,
    setTimeout(() => {
      liveToolFlushTimerBySession.delete(sessionId)
      flushLiveToolCalls(sessionId)
    }, wait),
  )
}

function insertLiveToolCard(
  sessionId: string,
  call: LiveToolCall,
  parentToolUseId?: string,
): void {
  if (!isLiveCardTool(call.toolName)) return
  const messageId = nextId()
  call.messageId = messageId
  call.dirty = false
  continuationPrefixBySession.delete(sessionId)
  useChatStore.setState((state) => ({
    sessions: updateSessionIn(state.sessions, sessionId, (s) => {
      const pendingText = `${s.streamingText}${consumePendingDelta(sessionId)}`
      const flushText = pendingText.trim().length > 0
      const flushed = flushText
        ? appendAssistantTextMessage(
            s.messages,
            pendingText,
            Date.now(),
            undefined,
            echoDedupOptions(sessionId),
          )
        : s.messages
      noteAssistantTextFlush(sessionId, s.messages, flushed)
      const sealed = sealThinkingForSession(sessionId, { ...s, messages: flushed })
      const card: UIMessage = {
        id: messageId,
        type: 'tool_use',
        toolName: call.toolName,
        toolUseId: call.toolUseId,
        input: parsedLiveInput(call.args, {}),
        timestamp: Date.now(),
        pendingArgs: call.args,
        ...(call.callIndex !== null ? { callIndex: call.callIndex } : {}),
        ...(parentToolUseId ? { parentToolUseId } : {}),
      }
      return {
        messages: [...sealed, card],
        ...(flushText
          ? { streamingText: '' }
          : pendingText !== s.streamingText
            ? { streamingText: pendingText }
            : {}),
        chatState: 'tool_executing' as ChatState,
        activeToolUseId: call.toolUseId,
        activeToolName: call.toolName,
        ...NO_ACTIVE_THINKING,
        providerRetry: null,
        planningPhaseAction: '',
        planningPhaseDetail: '',
        ...inFlightToolsPatch(
          s,
          withToolInFlight(inFlightToolsOf(s), call.toolUseId, call.toolName, Date.now()),
        ),
      }
    }),
  }))
}

function discardLiveToolCards(
  sessionId: string,
  messages: UIMessage[],
  keepRealIdCards: boolean,
  droppedToolUseIds?: string[],
): UIMessage[] {
  const live = resetLiveToolCalls(sessionId)
  if (live.length === 0) return messages
  const drop = new Set<string>()
  const keep = new Map<string, LiveToolCall>()
  for (const call of live) {
    if (!call.messageId) continue
    if (keepRealIdCards && call.realId) keep.set(call.messageId, call)
    else {
      drop.add(call.messageId)
      droppedToolUseIds?.push(call.toolUseId)
    }
  }
  if (drop.size === 0 && keep.size === 0) return messages
  const out: UIMessage[] = []
  for (const m of messages) {
    if (drop.has(m.id)) {
      if (m.type === 'tool_use') droppedToolUseIds?.push(m.toolUseId)
      continue
    }
    const call = keep.get(m.id)
    if (call && m.type === 'tool_use') {
      out.push({ ...stripPendingArgs(m), input: parsedLiveInput(call.args, m.input) })
      continue
    }
    out.push(m)
  }
  return out
}

function settleInFlightTools(sessionId: string, messages: UIMessage[]): UIMessage[] {
  const live = resetLiveToolCalls(sessionId)
  pendingPlanUpdatesBySession.delete(sessionId)
  let next = messages
  if (live.length > 0) {
    const byMessageId = new Map<string, LiveToolCall>()
    for (const call of live) {
      if (call.messageId) byMessageId.set(call.messageId, call)
    }
    if (byMessageId.size > 0) {
      next = next.map((m) => {
        if (m.type !== 'tool_use') return m
        const call = byMessageId.get(m.id)
        if (!call) return m
        return {
          ...stripPendingArgs(m),
          toolUseId: call.toolUseId,
          input: parsedLiveInput(call.args, m.input),
        }
      })
    }
  }
  return withInterruptedToolResults(sessionId, next)
}

function currentTurnHasToolUse(messages: UIMessage[], toolUseId: string): boolean {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]!
    if (m.type === 'user_text') return false
    if (m.type === 'tool_use' && m.toolUseId === toolUseId && m.pendingArgs === undefined) {
      return true
    }
  }
  return false
}

function currentTurnHasToolResult(messages: UIMessage[], toolUseId: string): boolean {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]!
    if (m.type === 'user_text') return false
    if (m.type === 'tool_result' && m.toolUseId === toolUseId) return true
  }
  return false
}

function fullerToolInput(truncated: unknown, liveArgs: string | undefined): unknown {
  if (!liveArgs) return truncated ?? {}
  const parsed = parsedLiveInput(liveArgs, undefined)
  if (parsed === undefined) return truncated ?? {}
  if (truncated === undefined || truncated === null) return parsed
  return liveArgs.length >= stableJsonFingerprint(truncated).length ? parsed : truncated
}

type PermissionQueueFields = Pick<PerSessionState, 'pendingPermission' | 'pendingPermissions'>

function permissionQueueOf(s: PermissionQueueFields): PendingPermissionRequest[] {
  if (s.pendingPermissions) return s.pendingPermissions
  return s.pendingPermission ? [s.pendingPermission] : []
}

type InFlightToolMap = Readonly<Record<string, InFlightTool>>

function inFlightToolsOf(s: Pick<PerSessionState, 'inFlightTools'>): InFlightToolMap {
  return s.inFlightTools ?? NO_IN_FLIGHT_TOOLS
}

function withToolInFlight(
  tools: InFlightToolMap,
  toolUseId: string,
  toolName: string,
  startedAt: number,
  restart = false,
): InFlightToolMap {
  if (!toolUseId) return tools
  const previous = tools[toolUseId]
  if (previous && previous.toolName === toolName && !restart) return tools
  return {
    ...tools,
    [toolUseId]: { toolName, startedAt: previous && !restart ? previous.startedAt : startedAt },
  }
}

function withoutToolsInFlight(tools: InFlightToolMap, toolUseIds: Iterable<string>): InFlightToolMap {
  let next: Record<string, InFlightTool> | null = null
  for (const id of toolUseIds) {
    if (!id || !(id in (next ?? tools))) continue
    if (!next) next = { ...tools }
    delete next[id]
  }
  if (!next) return tools
  return Object.keys(next).length > 0 ? next : NO_IN_FLIGHT_TOOLS
}

function deriveAwaitingApprovalTools(
  queue: readonly PendingPermissionRequest[],
  inFlight: InFlightToolMap,
): Readonly<Record<string, string>> {
  if (queue.length === 0) return NO_AWAITING_APPROVAL_TOOLS
  const awaiting: Record<string, string> = {}
  for (const pending of queue) {
    if (pending.toolUseId && !(pending.toolUseId in awaiting)) {
      awaiting[pending.toolUseId] = pending.requestId
    }
  }
  for (const pending of queue) {
    if (pending.toolUseId) continue
    const candidates = Object.keys(inFlight).filter(
      (id) => inFlight[id]!.toolName === pending.toolName && !(id in awaiting),
    )
    if (candidates.length === 1) awaiting[candidates[0]!] = pending.requestId
  }
  return Object.keys(awaiting).length > 0 ? awaiting : NO_AWAITING_APPROVAL_TOOLS
}

function sameAwaitingApprovalTools(
  a: Readonly<Record<string, string>> | undefined,
  b: Readonly<Record<string, string>>,
): boolean {
  if (!a) return false
  if (a === b) return true
  const keys = Object.keys(a)
  if (keys.length !== Object.keys(b).length) return false
  return keys.every((key) => a[key] === b[key])
}

function permissionQueuePatch(
  queue: PendingPermissionRequest[],
  session: Pick<PerSessionState, 'inFlightTools' | 'awaitingApprovalTools'>,
  inFlightOverride?: InFlightToolMap,
): Pick<PerSessionState, 'pendingPermissions' | 'pendingPermission' | 'awaitingApprovalTools'> {
  const awaiting = deriveAwaitingApprovalTools(queue, inFlightOverride ?? inFlightToolsOf(session))
  return {
    pendingPermissions: queue,
    pendingPermission: queue[0] ?? null,
    awaitingApprovalTools: sameAwaitingApprovalTools(session.awaitingApprovalTools, awaiting)
      ? session.awaitingApprovalTools
      : awaiting,
  }
}

function restartApprovedToolClocks(
  session: Pick<PerSessionState, 'inFlightTools' | 'awaitingApprovalTools'>,
  requestIds: readonly string[],
  now: number,
): InFlightToolMap {
  const tools = inFlightToolsOf(session)
  const awaiting = session.awaitingApprovalTools
  if (!awaiting || requestIds.length === 0) return tools
  let next: Record<string, InFlightTool> | null = null
  for (const [toolUseId, requestId] of Object.entries(awaiting)) {
    if (!requestIds.includes(requestId)) continue
    const current = (next ?? tools)[toolUseId]
    if (!current) continue
    if (!next) next = { ...tools }
    next[toolUseId] = { ...current, startedAt: now }
  }
  return next ?? tools
}

function renameToolInFlight(tools: InFlightToolMap, fromId: string, toId: string): InFlightToolMap {
  const entry = tools[fromId]
  if (!entry || !toId || fromId === toId) return tools
  const next: Record<string, InFlightTool> = { ...tools }
  delete next[fromId]
  next[toId] = tools[toId] ?? entry
  return next
}

type InFlightSessionFields = PermissionQueueFields &
  Pick<PerSessionState, 'inFlightTools' | 'awaitingApprovalTools'>

function inFlightToolsPatch(
  session: InFlightSessionFields,
  next: InFlightToolMap,
): Partial<Pick<PerSessionState, 'inFlightTools' | 'awaitingApprovalTools'>> {
  const current = session.inFlightTools
  if (current === next) return {}
  if (current === undefined && next === NO_IN_FLIGHT_TOOLS) return {}
  const awaiting = deriveAwaitingApprovalTools(permissionQueueOf(session), next)
  return {
    inFlightTools: next,
    awaitingApprovalTools: sameAwaitingApprovalTools(session.awaitingApprovalTools, awaiting)
      ? session.awaitingApprovalTools
      : awaiting,
  }
}

function settledToolStatePatch(
  session: InFlightSessionFields,
): Partial<
  Pick<
    PerSessionState,
    'inFlightTools' | 'awaitingApprovalTools' | 'pendingPermissions' | 'pendingPermission'
  >
> {
  return {
    ...(session.inFlightTools ? { inFlightTools: NO_IN_FLIGHT_TOOLS } : {}),
    ...permissionQueuePatch([], session, NO_IN_FLIGHT_TOOLS),
  }
}

function adoptUnresolvedTools(tools: InFlightToolMap, messages: UIMessage[]): InFlightToolMap {
  const turnStart = lastUserTextIdx(messages)
  const resolved = new Set<string>()
  for (let i = turnStart + 1; i < messages.length; i++) {
    const m = messages[i]!
    if (m.type === 'tool_result') resolved.add(m.toolUseId)
  }
  let next = withoutToolsInFlight(
    tools,
    Object.keys(tools).filter((id) => resolved.has(id)),
  )
  for (let i = turnStart + 1; i < messages.length; i++) {
    const m = messages[i]!
    if (m.type !== 'tool_use' || !m.toolUseId || m.superseded || resolved.has(m.toolUseId)) continue
    next = withToolInFlight(next, m.toolUseId, m.toolName, m.timestamp)
  }
  return next
}

function normalizePermissionResolution(reason: string | undefined): PermissionResolution {
  const v = (reason ?? '').trim().toLowerCase()
  if (v === 'approved' || v === 'allowed' || v === 'allow') return 'approved'
  if (v === 'denied' || v === 'deny' || v === 'rejected') return 'denied'
  if (v === 'timeout' || v === 'timed_out' || v === 'expired') return 'timeout'
  return 'cancelled'
}

function withPermissionResolution(
  s: PerSessionState,
  requestIds: readonly string[],
  resolution: PermissionResolution,
): Record<string, PermissionResolution> {
  const next = { ...(s.permissionResolutions ?? {}) }
  for (const id of requestIds) next[id] = resolution
  return next
}

const MAX_SUGGESTED_PERMISSION_RULES = 32

function normalizeSuggestedRules(raw: unknown): PermissionSuggestedRule[] | undefined {
  if (!Array.isArray(raw) || raw.length === 0) return undefined
  const rules: PermissionSuggestedRule[] = []
  const seen = new Set<string>()
  for (const entry of raw) {
    if (!entry || typeof entry !== 'object') continue
    const o = entry as Record<string, unknown>
    const tool = typeof o.tool === 'string' ? o.tool.trim() : ''
    if (!tool) continue
    const pattern = typeof o.pattern === 'string' && o.pattern.trim() ? o.pattern : null
    const key = `${tool}\u0000${pattern ?? ''}`
    if (seen.has(key)) continue
    seen.add(key)
    rules.push({ tool, pattern })
    if (rules.length >= MAX_SUGGESTED_PERMISSION_RULES) break
  }
  return rules.length > 0 ? rules : undefined
}

function isBlankPermissionField(value: unknown): boolean {
  if (value === undefined || value === null || value === '') return true
  if (Array.isArray(value)) return value.length === 0
  return typeof value === 'object' && Object.keys(value as object).length === 0
}

function isUnknownPermissionTool(name: unknown): boolean {
  return isBlankPermissionField(name) || name === 'unknown'
}

function mergePermissionRequest(
  existing: PendingPermissionRequest,
  incoming: PendingPermissionRequest,
): PendingPermissionRequest {
  const patch: Partial<PendingPermissionRequest> = {}
  if (isUnknownPermissionTool(existing.toolName) && !isUnknownPermissionTool(incoming.toolName)) {
    patch.toolName = incoming.toolName
  }
  if (isBlankPermissionField(existing.toolUseId) && !isBlankPermissionField(incoming.toolUseId)) {
    patch.toolUseId = incoming.toolUseId
  }
  if (isBlankPermissionField(existing.input) && !isBlankPermissionField(incoming.input)) {
    patch.input = incoming.input
  }
  if (
    isBlankPermissionField(existing.description) &&
    !isBlankPermissionField(incoming.description)
  ) {
    patch.description = incoming.description
  }
  if (
    isBlankPermissionField(existing.suggestedRules) &&
    !isBlankPermissionField(incoming.suggestedRules)
  ) {
    patch.suggestedRules = incoming.suggestedRules
  }
  if (isBlankPermissionField(existing.preview) && !isBlankPermissionField(incoming.preview)) {
    patch.preview = incoming.preview
  }
  return Object.keys(patch).length > 0 ? { ...existing, ...patch } : existing
}

type PermissionRequestMessage = Extract<UIMessage, { type: 'permission_request' }>

function mergePermissionRow(
  row: PermissionRequestMessage,
  incoming: PendingPermissionRequest,
): PermissionRequestMessage {
  const patch: Partial<PermissionRequestMessage> = {}
  if (isUnknownPermissionTool(row.toolName) && !isUnknownPermissionTool(incoming.toolName)) {
    patch.toolName = incoming.toolName
  }
  if (isBlankPermissionField(row.toolUseId) && !isBlankPermissionField(incoming.toolUseId)) {
    patch.toolUseId = incoming.toolUseId
  }
  if (isBlankPermissionField(row.input) && !isBlankPermissionField(incoming.input)) {
    patch.input = incoming.input
  }
  if (isBlankPermissionField(row.description) && !isBlankPermissionField(incoming.description)) {
    patch.description = incoming.description
  }
  return Object.keys(patch).length > 0 ? { ...row, ...patch } : row
}

const workerSessionIds = new Set<string>()

function backendReportsRunning(sessionId: string): boolean {
  if (workerSessionIds.has(sessionId)) {
    const worker = useWorkersStore.getState().workersById[sessionId]
    return !worker || worker.status === 'running' || worker.status === 'pending'
  }
  const runState = useSessionRunStateStore.getState()
  return !runState.esConnected || runState.running.has(sessionId)
}

function ensureSessionReachable(sessionId: string): boolean {
  if (!wsManager.isAbandoned(sessionId)) return true
  useUIStore.getState().addToast({
    type: 'error',
    message: t('chat.connectionLost'),
    duration: 10000,
    sessionId,
    action: {
      label: t('chat.reconnect'),
      onClick: () => {
        useChatStore.getState().connectToSession(sessionId, { force: true })
      },
    },
  })
  return false
}

function normalizeBlockedReason(
  raw: string | undefined,
): 'plan' | 'read_only' | 'tool_not_allowed' | 'truncated' {
  return raw === 'plan' || raw === 'read_only' || raw === 'truncated' ? raw : 'tool_not_allowed'
}

function finiteTokenCount(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : undefined
}

function finiteTimestamp(value: unknown, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : fallback
}

function normalizeToolPath(p: string): string {
  return p.replace(/\\/g, '/').replace(/^\.\//, '').replace(/\/+$/, '').toLowerCase()
}

function toolPathsMatch(a: string, b: string): boolean {
  const x = normalizeToolPath(a)
  const y = normalizeToolPath(b)
  if (!x || !y) return false
  return x === y || x.endsWith(`/${y}`) || y.endsWith(`/${x}`)
}

const PATCH_FILE_HEADER_RE = /^(?:\*\*\* (?:Add|Update|Delete) File: (.+)|\+\+\+ (?:b\/)?(.+))$/gm

function toolTargetPaths(input: unknown): string[] {
  if (!input || typeof input !== 'object') return []
  const obj = input as Record<string, unknown>
  const out: string[] = []
  for (const key of ['path', 'file_path', 'target_file', 'notebook_path', 'source', 'destination']) {
    const v = obj[key]
    if (typeof v === 'string' && v.trim()) out.push(v.trim())
  }
  if (Array.isArray(obj.edits)) {
    for (const entry of obj.edits) {
      if (!entry || typeof entry !== 'object') continue
      const e = entry as Record<string, unknown>
      const p = typeof e.path === 'string' ? e.path : typeof e.file_path === 'string' ? e.file_path : ''
      if (p.trim()) out.push(p.trim())
    }
  }
  const patch =
    typeof obj.patch === 'string' ? obj.patch : typeof obj.diff === 'string' ? obj.diff : ''
  if (patch) {
    for (const match of patch.matchAll(PATCH_FILE_HEADER_RE)) {
      const p = (match[1] ?? match[2] ?? '').trim()
      if (p && p !== '/dev/null') out.push(p)
    }
  }
  return out
}

function resolveEditingToolUseId(messages: UIMessage[], path: string): string | undefined {
  const resolved = new Set<string>()
  const inFlight: ToolUseMessage[] = []
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]!
    if (m.type === 'user_text') break
    if (m.type === 'tool_result') {
      resolved.add(m.toolUseId)
      continue
    }
    if (
      m.type === 'tool_use' &&
      m.pendingArgs === undefined &&
      m.toolUseId &&
      !resolved.has(m.toolUseId)
    ) {
      inFlight.push(m)
    }
  }
  if (inFlight.length === 0) return undefined
  if (path) {
    const matched = inFlight.filter((m) =>
      toolTargetPaths(m.input).some((p) => toolPathsMatch(p, path)),
    )
    if (matched.length === 1) return matched[0]!.toolUseId
  }
  const writers = inFlight.filter((m) => !isExploreCategory(getToolCategory(m.toolName)))
  return writers.length === 1 ? writers[0]!.toolUseId : undefined
}

const pendingModeExpiryTimers = new Map<string, ReturnType<typeof setTimeout>>()
const PENDING_MODE_EXPIRY_MS = 5000

const sessionModeLoads = new Map<string, symbol>()

function parsePermissionMode(mode: unknown): PermissionMode | undefined {
  switch (mode) {
    case 'default':
    case 'acceptEdits':
    case 'plan':
    case 'bypassPermissions':
    case 'dontAsk':
    case 'askEveryTime':
      return mode
  }
}

function clearPendingSessionMode(sessionId: string): void {
  const timer = pendingModeExpiryTimers.get(sessionId)
  if (timer !== undefined) {
    clearTimeout(timer)
    pendingModeExpiryTimers.delete(sessionId)
  }
  useChatStore.setState((s) => {
    if (!(sessionId in s.sessionPendingCodingMode)) return s
    const next = { ...s.sessionPendingCodingMode }
    delete next[sessionId]
    return { sessionPendingCodingMode: next }
  })
}

function schedulePendingModeExpiry(sessionId: string): void {
  if (!useChatStore.getState().sessionPendingCodingMode[sessionId]) return
  const existing = pendingModeExpiryTimers.get(sessionId)
  if (existing !== undefined) clearTimeout(existing)
  pendingModeExpiryTimers.set(
    sessionId,
    setTimeout(() => {
      pendingModeExpiryTimers.delete(sessionId)
      const st = useChatStore.getState()
      if (!st.sessionPendingCodingMode[sessionId]) return
      const chat = st.sessions[sessionId]
      if (chat && isSessionUiBusy(chat.chatState)) return
      clearPendingSessionMode(sessionId)
    }, PENDING_MODE_EXPIRY_MS),
  )
}

const agentPlanModeCache = new WeakMap<UIMessage[], boolean>()

const resetPlanEntryToolUseIds = new Set<string>()
const resetPlanEntryIdsBySession = new Map<string, string[]>()
const MAX_RESET_PLAN_ENTRIES_PER_SESSION = 64

function rememberResetPlanEntries(sessionId: string, toolUseIds: string[]): void {
  if (toolUseIds.length === 0) return
  const known = resetPlanEntryIdsBySession.get(sessionId) ?? []
  for (const id of toolUseIds) {
    if (resetPlanEntryToolUseIds.has(id)) continue
    resetPlanEntryToolUseIds.add(id)
    known.push(id)
  }
  while (known.length > MAX_RESET_PLAN_ENTRIES_PER_SESSION) {
    const evicted = known.shift()
    if (evicted !== undefined) resetPlanEntryToolUseIds.delete(evicted)
  }
  resetPlanEntryIdsBySession.set(sessionId, known)
}

function forgetResetPlanEntries(sessionId: string): void {
  const known = resetPlanEntryIdsBySession.get(sessionId)
  if (!known) return
  for (const id of known) resetPlanEntryToolUseIds.delete(id)
  resetPlanEntryIdsBySession.delete(sessionId)
}

export function selectAgentEnteredPlanMode(messages: UIMessage[] | undefined): boolean {
  if (!messages || messages.length === 0) return false
  const cached = agentPlanModeCache.get(messages)
  if (cached !== undefined) return cached
  const results = new Map<string, boolean>()
  let exited = false
  let entered = false
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]!
    if (m.type === 'user_text') break
    if (m.type === 'tool_result') {
      results.set(m.toolUseId, m.isError)
      continue
    }
    if (m.type === 'plan_card' && m.source === 'exit_plan_mode' && m.status === 'completed') {
      exited = true
      continue
    }
    if (m.type === 'mode_switch_card' && m.status === 'switched' && !m.superseded) {
      exited = true
      continue
    }
    if (m.type !== 'tool_use' || results.get(m.toolUseId) !== false) continue
    if (m.toolName === 'exit_plan_mode') {
      exited = true
      continue
    }
    if (m.toolName === 'enter_plan_mode') {
      entered = !exited && !resetPlanEntryToolUseIds.has(m.toolUseId)
      break
    }
  }
  agentPlanModeCache.set(messages, entered)
  return entered
}

let msgCounter = 0
const nextId = () => `msg-${++msgCounter}-${Date.now()}`

const KNOWN_SYSTEM_NOTIFICATION_SUBTYPES = new Set<string>([
  'ws_reconnecting',
  'ws_unreachable',
  'ws_handler_error',
  'ws_frame_gap',
  'stream_lagged',
  'stream_replay_partial',
  'agent_plan_mode_reset',
  'runtime_config_updated',
  'runtime_config_persist_failed',
  'runtime_config_validation_failed',
  'runtime_config_apply_failed',
  'coding_mode_confirm_required',
  'coding_mode_updated',
  'coding_mode_auto_resolved',
  'permission_mode_updated',
  'pii_config_updated',
  'slash_commands',
  'slash_command_result',
  'resource_wait_started',
  'resource_wait_resolved',
  'mcp_servers_updated',
  'debug_pii_stats',
  'task_notification',
  'file_edit',
  'status_detail',
  'command_preview',
  'cancelling',
  'subagent_chunk',
  'debug_tab_bound',
  'debug_tab_unbound',
  'prototype_ref_bound',
  'prototype_ref_unbound',
  'worker_replay_only',
  'worker_cancel_requested',
])

function stripNoModelErrorMessages(messages: UIMessage[]): UIMessage[] {
  let mutated = false
  const next: UIMessage[] = []
  for (const m of messages) {
    if (m.type === 'error' && isNoModelConfiguredError(m.message, m.code)) {
      mutated = true
      continue
    }
    next.push(m)
  }
  return mutated ? next : messages
}

let lastNoModelToastAt = 0
function emitNoModelWarning(sessionId?: string): void {
  const now = Date.now()
  if (now - lastNoModelToastAt < 3000) return
  lastNoModelToastAt = now
  useUIStore.getState().addToast({
    type: 'warning',
    message: t('chat.noModel.warning'),
    duration: 8000,
    sessionId,
    action: {
      label: t('chat.noModel.openSettings'),
      onClick: () => useUIStore.getState().openSettingsOverlay('providers'),
    },
  })
}

const pendingDeltaBySession = new Map<string, string>()
const flushTimerBySession = new Map<string, ScheduledFlushHandle>()
const pendingThinkingBySession = new Map<string, string>()
const thinkingFlushTimerBySession = new Map<string, ScheduledFlushHandle>()
const pendingDeltaFirstAt = new Map<string, number>()
const pendingThinkingFirstAt = new Map<string, number>()
const lastStreamActivityAtBySession = new Map<string, number>()
const continuationPrefixBySession = new Map<string, string>()
const FLUSH_HIGH_WATER_CHARS = 96
const FLUSH_HIGH_WATER_MS = 80
const BUSY_FLUSH_MAX_DEFER_MS = 250
const lastBusyFlushAtBySession = new Map<string, number>()

const deferredDeltaFlush = new Map<string, () => void>()
const deferredThinkingFlush = new Map<string, () => void>()
let busyIdleUnsub: (() => void) | null = null

type QueuedServerFrame = { sessionId: string; msg: ServerMessage }
const serverFrameQueue: QueuedServerFrame[] = []
let serverFrameDrainRaf: number | null = null
let serverFrameDrainTimer: ReturnType<typeof setTimeout> | null = null
const SERVER_FRAME_DRAIN_FALLBACK_MS = 32

function drainServerFrameQueue(): void {
  if (serverFrameDrainRaf !== null) {
    if (typeof window !== 'undefined' && typeof window.cancelAnimationFrame === 'function') {
      window.cancelAnimationFrame(serverFrameDrainRaf)
    }
    serverFrameDrainRaf = null
  }
  if (serverFrameDrainTimer !== null) {
    clearTimeout(serverFrameDrainTimer)
    serverFrameDrainTimer = null
  }
  if (serverFrameQueue.length === 0) return
  const drained = serverFrameQueue.splice(0, serverFrameQueue.length)
  const store = useChatStore.getState()
  for (const frame of drained) {
    try {
      store.handleServerMessage(frame.sessionId, frame.msg)
    } catch (err) {
      console.warn('[chatStore] server frame handling failed', err)
      const session = useChatStore.getState().sessions[frame.sessionId]
      if (session && isSessionUiBusy(session.chatState)) {
        dirtyMidTurnSessions.add(frame.sessionId)
      } else {
        void useChatStore.getState().reloadHistory(frame.sessionId)
      }
    }
  }
}

function enqueueServerFrame(sessionId: string, msg: ServerMessage): void {
  serverFrameQueue.push({ sessionId, msg })
  if (serverFrameDrainRaf !== null || serverFrameDrainTimer !== null) return
  if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
    serverFrameDrainRaf = window.requestAnimationFrame(() => {
      serverFrameDrainRaf = null
      drainServerFrameQueue()
    })
  }
  serverFrameDrainTimer = setTimeout(() => {
    serverFrameDrainTimer = null
    drainServerFrameQueue()
  }, SERVER_FRAME_DRAIN_FALLBACK_MS)
}

function ensureBusyIdleFlush(): void {
  if (busyIdleUnsub) return
  busyIdleUnsub = onWindowIdle(() => {
    busyIdleUnsub?.()
    busyIdleUnsub = null
    const deltaFlushes = Array.from(deferredDeltaFlush.values())
    deferredDeltaFlush.clear()
    for (const fn of deltaFlushes) fn()
    const thinkingFlushes = Array.from(deferredThinkingFlush.values())
    deferredThinkingFlush.clear()
    for (const fn of thinkingFlushes) fn()
  })
}

const runtimeSyncFailureToastSessions = new Set<string>()
const runtimeSyncRetrySessions = new Set<string>()

const STUCK_RECONCILE_QUIET_MS = 2000
const stuckReconcileDeferTimers = new Map<string, ReturnType<typeof setTimeout>>()

const activeTurnSeqBySession = new Map<string, number>()

const resyncingSessions = new Set<string>()

const historyChangedReloadAt = new Map<string, number>()

const dirtyMidTurnSessions = new Set<string>()

const reloadOnTurnEndSessions = new Set<string>()

const historyGenerationBySession = new Map<string, number>()
const bumpHistoryGeneration = (sessionId: string) => {
  historyGenerationBySession.set(
    sessionId,
    (historyGenerationBySession.get(sessionId) ?? 0) + 1,
  )
}

const capReloadInFlight = new Set<string>()

function drainQueuedForSession(sessionId: string): void {
  const session =
    useSessionStore.getState().sessions.find((s) => s.id === sessionId) ?? null
  const wsKey = workspaceKeyFor(session, sessionId)
  const queueLen = useWorkspaceQueueStore.getState().queues[wsKey]?.length ?? 0
  if (queueLen === 0) return
  void tryDrainWorkspace(wsKey)
}

function handleRuntimeSyncFailure(sessionId: string, err: unknown): void {
  console.error(`[chatStore] runtime sync failed for session ${sessionId}`, err)
  runtimeSyncRetrySessions.add(sessionId)
  if (!runtimeSyncFailureToastSessions.has(sessionId)) {
    runtimeSyncFailureToastSessions.add(sessionId)
    useUIStore.getState().addToast({
      type: 'warning',
      message: t('runtime.syncFailed'),
      duration: 6000,
      sessionId,
    })
  }
}

const HISTORY_RETRY_DELAYS_MS = [2000, 5000]
const historyLoadRetryAttempts = new Map<string, number>()
const historyLoadRetryTimers = new Map<string, ReturnType<typeof setTimeout>>()

function scheduleHistoryLoadRetry(
  sessionId: string,
  retry: () => void | Promise<void>,
): void {
  const attempt = historyLoadRetryAttempts.get(sessionId) ?? 0
  if (attempt >= HISTORY_RETRY_DELAYS_MS.length) {
    historyLoadRetryAttempts.delete(sessionId)
    useUIStore.getState().addToast({
      type: 'error',
      message: t('chat.loadHistoryFailed'),
      duration: 5000,
    })
    return
  }
  historyLoadRetryAttempts.set(sessionId, attempt + 1)
  const existing = historyLoadRetryTimers.get(sessionId)
  if (existing) clearTimeout(existing)
  historyLoadRetryTimers.set(
    sessionId,
    setTimeout(() => {
      historyLoadRetryTimers.delete(sessionId)
      void retry()
    }, HISTORY_RETRY_DELAYS_MS[attempt]),
  )
}

function clearHistoryLoadRetry(sessionId: string): void {
  historyLoadRetryAttempts.delete(sessionId)
  const timer = historyLoadRetryTimers.get(sessionId)
  if (timer) {
    clearTimeout(timer)
    historyLoadRetryTimers.delete(sessionId)
  }
}

let elapsedTickerId: ReturnType<typeof setInterval> | null = null
const BACKGROUND_ELAPSED_TICK_SECONDS = 5
const elapsedLastTickAtBySession = new Map<string, number>()

function ensureElapsedTicker() {
  if (elapsedTickerId !== null) return
  elapsedTickerId = setInterval(() => {
    const activeTabId = useTabStore.getState().activeTabId
    const now = Date.now()
    useChatStore.setState((s) => {
      let changed = false
      let anyRunning = false
      const next: typeof s.sessions = { ...s.sessions }
      for (const [id, sess] of Object.entries(s.sessions)) {
        if (sess.chatState === 'idle') {
          elapsedLastTickAtBySession.delete(id)
          continue
        }
        anyRunning = true
        const lastAt = elapsedLastTickAtBySession.get(id)
        if (lastAt === undefined) {
          elapsedLastTickAtBySession.set(id, now)
          continue
        }
        const elapsedMs = now - lastAt
        if (id !== activeTabId && elapsedMs < BACKGROUND_ELAPSED_TICK_SECONDS * 1000) {
          continue
        }
        const deltaSeconds = Math.max(1, Math.round(elapsedMs / 1000))
        elapsedLastTickAtBySession.set(id, lastAt + deltaSeconds * 1000)
        next[id] = { ...sess, elapsedSeconds: sess.elapsedSeconds + deltaSeconds }
        changed = true
      }
      if (!anyRunning && elapsedTickerId !== null) {
        clearInterval(elapsedTickerId)
        elapsedTickerId = null
        elapsedLastTickAtBySession.clear()
      }
      return changed ? { sessions: next } : s
    })
  }, 1000)
}

function nowMs(): number {
  if (typeof performance !== 'undefined' && performance && typeof performance.now === 'function') {
    return performance.now()
  }
  return Date.now()
}

type ScheduledFlushHandle = { kind: 'raf' | 'timeout'; id: number }

function scheduleRafCallback(cb: () => void): ScheduledFlushHandle {
  if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
    return { kind: 'raf', id: window.requestAnimationFrame(cb) }
  }
  return { kind: 'timeout', id: setTimeout(cb, 16) as unknown as number }
}

function cancelScheduledFlush(handle: ScheduledFlushHandle): void {
  if (
    handle.kind === 'raf' &&
    typeof window !== 'undefined' &&
    typeof window.cancelAnimationFrame === 'function'
  ) {
    window.cancelAnimationFrame(handle.id)
  } else {
    clearTimeout(handle.id as unknown as ReturnType<typeof setTimeout>)
  }
}

const lastDirectSendBySession = new Map<
  string,
  {
    content: string
    attachments?: AttachmentRef[]
    displayContent?: string
    hiddenPrompt?: string
    skillTag?: string
    at: number
  }
>()
const DIRECT_SEND_REQUEUE_WINDOW_MS = 30_000

function takeLastDirectSend(sessionId: string) {
  const entry = lastDirectSendBySession.get(sessionId)
  if (!entry) return null
  lastDirectSendBySession.delete(sessionId)
  if (Date.now() - entry.at > DIRECT_SEND_REQUEUE_WINDOW_MS) return null
  return entry
}

function consumePendingDelta(sessionId: string): string {
  const timer = flushTimerBySession.get(sessionId)
  if (timer !== undefined) {
    cancelScheduledFlush(timer)
    flushTimerBySession.delete(sessionId)
  }
  deferredDeltaFlush.delete(sessionId)
  const text = pendingDeltaBySession.get(sessionId) ?? ''
  pendingDeltaBySession.delete(sessionId)
  pendingDeltaFirstAt.delete(sessionId)
  return text
}

function consumePendingThinking(sessionId: string): string {
  const timer = thinkingFlushTimerBySession.get(sessionId)
  if (timer !== undefined) {
    cancelScheduledFlush(timer)
    thinkingFlushTimerBySession.delete(sessionId)
  }
  deferredThinkingFlush.delete(sessionId)
  const text = pendingThinkingBySession.get(sessionId) ?? ''
  pendingThinkingBySession.delete(sessionId)
  pendingThinkingFirstAt.delete(sessionId)
  return text
}

type ThinkingActivePatch = {
  activeThinkingId: string | null
  activeThinkingContent: string
  activeThinkingStartedAt: number | null
  activeThinkingLastChunkAt: number | null
}

const NO_ACTIVE_THINKING: ThinkingActivePatch = Object.freeze({
  activeThinkingId: null,
  activeThinkingContent: '',
  activeThinkingStartedAt: null,
  activeThinkingLastChunkAt: null,
})

type TurnRollbackLedger = {
  turnSeq: number | null
  pendingThinkingIds: Set<string>
  absorbedThinkingIds: Set<string>
  textIds: Set<string>
  extendedText: { id: string; content: string } | null
  draftText: string
  draftCheckpointed: boolean
}

const rollbackLedgerBySession = new Map<string, TurnRollbackLedger>()

function rollbackLedgerOf(sessionId: string): TurnRollbackLedger {
  let ledger = rollbackLedgerBySession.get(sessionId)
  if (!ledger) {
    ledger = {
      turnSeq: null,
      pendingThinkingIds: new Set<string>(),
      absorbedThinkingIds: new Set<string>(),
      textIds: new Set<string>(),
      extendedText: null,
      draftText: '',
      draftCheckpointed: false,
    }
    rollbackLedgerBySession.set(sessionId, ledger)
  }
  return ledger
}

function noteThinkingCreated(sessionId: string, id: string): void {
  rollbackLedgerOf(sessionId).pendingThinkingIds.add(id)
}

function noteThinkingAbsorbed(sessionId: string): void {
  const ledger = rollbackLedgerBySession.get(sessionId)
  if (!ledger) return
  for (const id of ledger.pendingThinkingIds) ledger.absorbedThinkingIds.add(id)
  ledger.pendingThinkingIds.clear()
}

function noteAssistantTextFlush(sessionId: string, before: UIMessage[], after: UIMessage[]): void {
  if (after === before) return
  const last = after[after.length - 1]
  if (!last || last.type !== 'assistant_text') return
  const ledger = rollbackLedgerOf(sessionId)
  if (after.length > before.length) {
    ledger.textIds.add(last.id)
    return
  }
  const previous = before[before.length - 1]
  if (
    previous &&
    previous.type === 'assistant_text' &&
    previous.id === last.id &&
    previous.content !== last.content &&
    !ledger.textIds.has(last.id) &&
    !ledger.extendedText
  ) {
    ledger.extendedText = { id: last.id, content: previous.content }
  }
}

function clearUncommittedLedger(ledger: TurnRollbackLedger): void {
  ledger.pendingThinkingIds.clear()
  ledger.absorbedThinkingIds.clear()
  ledger.textIds.clear()
  ledger.extendedText = null
}

function residualStreamedText(sessionId: string): string {
  const session = useChatStore.getState().sessions[sessionId]
  if (!session) return ''
  return `${session.streamingText}${pendingDeltaBySession.get(sessionId) ?? ''}`
}

function commitRollbackLedger(sessionId: string): void {
  const residual = residualStreamedText(sessionId)
  const ledger = residual ? rollbackLedgerOf(sessionId) : rollbackLedgerBySession.get(sessionId)
  if (!ledger) return
  clearUncommittedLedger(ledger)
  ledger.draftText = residual
  ledger.draftCheckpointed = false
}

function checkpointRollbackLedger(sessionId: string, draftText: string): void {
  const ledger = rollbackLedgerOf(sessionId)
  ledger.absorbedThinkingIds.clear()
  ledger.textIds.clear()
  ledger.extendedText = null
  ledger.draftText = draftText
  ledger.draftCheckpointed = true
}

function trackLedgerTurn(sessionId: string, turnSeq: number): void {
  const ledger = rollbackLedgerBySession.get(sessionId)
  if (!ledger) return
  if (ledger.turnSeq !== null && ledger.turnSeq !== turnSeq) {
    rollbackLedgerBySession.delete(sessionId)
    return
  }
  ledger.turnSeq = turnSeq
}

function sealThinkingForCommit(sessionId: string): void {
  const session = useChatStore.getState().sessions[sessionId]
  if (!session) return
  if (!hasPendingThinking(sessionId) && !session.activeThinkingId) return
  useChatStore.setState((state) => ({
    sessions: updateSessionIn(state.sessions, sessionId, (s) => ({
      messages: sealThinkingForSession(sessionId, s),
      ...NO_ACTIVE_THINKING,
    })),
  }))
}

function commitsTurnTranscript(msg: ServerMessage): boolean {
  switch (msg.type) {
    case 'tool_use_complete':
    case 'tool_result':
    case 'tool_blocked':
    case 'context_compressed':
    case 'plan_progress':
    case 'worker_spawned':
    case 'worker_status':
    case 'worker_progress':
    case 'worker_completed':
    case 'worker_stopped':
      return true
    case 'system_notification':
      return (
        msg.subtype === 'file_edit' ||
        msg.subtype === 'command_preview' ||
        msg.subtype === 'subagent_chunk'
      )
    default:
      return false
  }
}

function endsTurnTranscript(msg: ServerMessage): boolean {
  switch (msg.type) {
    case 'message_complete':
    case 'error':
    case 'workspace_busy':
      return true
    case 'status':
      return msg.state === 'idle'
    case 'system_notification':
      return msg.subtype === 'ws_unreachable' || msg.subtype === 'slash_command_result'
    default:
      return false
  }
}

function mergePendingThinkingIntoActive(
  state: {
    activeThinkingId: string | null
    activeThinkingContent: string
    activeThinkingStartedAt: number | null
    activeThinkingLastChunkAt: number | null
  },
  sessionId: string,
): ThinkingActivePatch {
  const buffered = consumePendingThinking(sessionId)
  if (!buffered.trim()) {
    if (!state.activeThinkingId || !state.activeThinkingContent.trim()) {
      return { ...NO_ACTIVE_THINKING }
    }
    return {
      activeThinkingId: state.activeThinkingId,
      activeThinkingContent: state.activeThinkingContent,
      activeThinkingStartedAt: state.activeThinkingStartedAt,
      activeThinkingLastChunkAt: state.activeThinkingLastChunkAt,
    }
  }
  const hasActive = Boolean(state.activeThinkingId)
  const now = Date.now()
  const id = hasActive ? (state.activeThinkingId as string) : nextId()
  if (!hasActive) noteThinkingCreated(sessionId, id)
  const startedAt = hasActive
    ? (state.activeThinkingStartedAt ?? now)
    : now
  const prevContent = hasActive ? state.activeThinkingContent : ''
  return {
    activeThinkingId: id,
    activeThinkingContent: prevContent + buffered,
    activeThinkingStartedAt: startedAt,
    activeThinkingLastChunkAt: now,
  }
}

function sealThinkingForSession(
  sessionId: string,
  state: {
    messages: UIMessage[]
    activeThinkingId: string | null
    activeThinkingContent: string
    activeThinkingStartedAt: number | null
    activeThinkingLastChunkAt: number | null
  },
): UIMessage[] {
  const patch = mergePendingThinkingIntoActive(state, sessionId)
  return sealThinkingFromState({
    messages: state.messages,
    activeThinkingId: patch.activeThinkingId,
    activeThinkingContent: patch.activeThinkingContent,
    activeThinkingStartedAt: patch.activeThinkingStartedAt,
  })
}

function flushPendingDeltaIntoStreaming(
  sessionId: string,
  prevStreamingText: string,
): string {
  const buffered = consumePendingDelta(sessionId)
  if (!buffered) return prevStreamingText
  return prevStreamingText + buffered
}

function clearSessionStreamBuffers(sessionId: string): void {
  const deltaTimer = flushTimerBySession.get(sessionId)
  if (deltaTimer !== undefined) {
    cancelScheduledFlush(deltaTimer)
    flushTimerBySession.delete(sessionId)
  }
  deferredDeltaFlush.delete(sessionId)
  pendingDeltaBySession.delete(sessionId)
  pendingDeltaFirstAt.delete(sessionId)
  const thinkingTimer = thinkingFlushTimerBySession.get(sessionId)
  if (thinkingTimer !== undefined) {
    cancelScheduledFlush(thinkingTimer)
    thinkingFlushTimerBySession.delete(sessionId)
  }
  deferredThinkingFlush.delete(sessionId)
  pendingThinkingBySession.delete(sessionId)
  pendingThinkingFirstAt.delete(sessionId)
  lastStreamActivityAtBySession.delete(sessionId)
  continuationPrefixBySession.delete(sessionId)
}

type PendingSubagentChunk = {
  agentId: string
  chunkKind: string
  taskId?: string
  parentFromFrame?: string
  delta: string
}
const pendingSubagentChunksBySession = new Map<string, PendingSubagentChunk[]>()
const subagentChunkFlushTimerBySession = new Map<string, ReturnType<typeof setTimeout>>()
const SUBAGENT_CHUNK_FLUSH_MS = 80

function applySubagentChunkNow(sessionId: string, chunk: PendingSubagentChunk): void {
  const now = Date.now()
  useChatStore.setState((s) => {
    const session = s.sessions[sessionId]
    if (!session) return s
    const parentId = chunk.parentFromFrame ?? session.activeTaskToolUseId
    const bucketExists = parentId
      ? Boolean(session.subagentTimelines[parentId])
      : false

    let nextTimelines = session.subagentTimelines
    if (parentId && bucketExists) {
      const bucket = session.subagentTimelines[parentId]!
      const prevTimeline: AgentTimeline = bucket.agents[chunk.agentId] ?? {
        agentId: chunk.agentId,
        taskId: chunk.taskId,
        status: 'running',
        entries: [],
        startedAt: now,
        updatedAt: now,
      }
      const entry = subagentChunkToEntry(chunk.chunkKind, chunk.delta)
      const nextTimeline = appendTimelineEntry(prevTimeline, entry, now)
      nextTimelines = {
        ...session.subagentTimelines,
        [parentId]: {
          ...bucket,
          agents: {
            ...bucket.agents,
            [chunk.agentId]: {
              ...nextTimeline,
              taskId: chunk.taskId ?? prevTimeline.taskId,
            },
          },
        },
      }
    }
    const sealed = sealThinkingForSession(sessionId, session)
    let nextMessages: UIMessage[]
    if (parentId && bucketExists) {
      nextMessages = sealed
    } else {
      const last = sealed[sealed.length - 1]
      if (
        last &&
        last.type === 'subagent_chunk' &&
        last.agentId === chunk.agentId &&
        last.parentToolUseId === (parentId ?? undefined) &&
        last.chunkKind === chunk.chunkKind
      ) {
        const merged: UIMessage = {
          ...last,
          delta: `${last.delta}${chunk.delta}`,
          timestamp: now,
        }
        nextMessages = [...sealed.slice(0, -1), merged]
      } else {
        nextMessages = [
          ...sealed,
          {
            id: nextId(),
            type: 'subagent_chunk' as const,
            agentId: chunk.agentId,
            delta: chunk.delta,
            chunkKind: chunk.chunkKind,
            taskId: chunk.taskId,
            parentToolUseId: parentId ?? undefined,
            timestamp: now,
          },
        ]
      }
    }
    return {
      sessions: updateSessionIn(s.sessions, sessionId, () => ({
        messages: nextMessages,
        subagentTimelines: nextTimelines,
      })),
    }
  })
}

function flushPendingSubagentChunks(sessionId: string): void {
  const timer = subagentChunkFlushTimerBySession.get(sessionId)
  if (timer !== undefined) {
    clearTimeout(timer)
    subagentChunkFlushTimerBySession.delete(sessionId)
  }
  const chunks = pendingSubagentChunksBySession.get(sessionId)
  pendingSubagentChunksBySession.delete(sessionId)
  if (!chunks || chunks.length === 0) return
  for (const chunk of chunks) {
    applySubagentChunkNow(sessionId, chunk)
  }
}

function enqueueSubagentChunk(sessionId: string, chunk: PendingSubagentChunk): void {
  const list = pendingSubagentChunksBySession.get(sessionId) ?? []
  const last = list[list.length - 1]
  if (
    last &&
    last.agentId === chunk.agentId &&
    last.chunkKind === chunk.chunkKind &&
    last.parentFromFrame === chunk.parentFromFrame &&
    last.taskId === chunk.taskId
  ) {
    last.delta += chunk.delta
  } else {
    list.push(chunk)
  }
  pendingSubagentChunksBySession.set(sessionId, list)
  if (!subagentChunkFlushTimerBySession.has(sessionId)) {
    subagentChunkFlushTimerBySession.set(
      sessionId,
      setTimeout(() => {
        subagentChunkFlushTimerBySession.delete(sessionId)
        flushPendingSubagentChunks(sessionId)
      }, SUBAGENT_CHUNK_FLUSH_MS),
    )
  }
}

function purgeSessionEphemera(sessionId: string): void {
  pendingTaskToolUseIdsBySession.delete(sessionId)
  planModeBlockedToolUseIdsBySession.delete(sessionId)
  updatePlanInlineToolUseIdsBySession.delete(sessionId)
  completedToolUseIdsBySession.delete(sessionId)
  resolvedPermissionIdsBySession.delete(sessionId)
  pendingPlanUpdatesBySession.delete(sessionId)
  resetLiveToolCalls(sessionId)
  useLiveToolOutputStore.getState().clearSession(sessionId)
  sessionModeLoads.delete(sessionId)
  {
    const modeTimer = pendingModeExpiryTimers.get(sessionId)
    if (modeTimer !== undefined) {
      clearTimeout(modeTimer)
      pendingModeExpiryTimers.delete(sessionId)
    }
  }
  lastDirectSendBySession.delete(sessionId)
  runtimeSyncFailureToastSessions.delete(sessionId)
  runtimeSyncRetrySessions.delete(sessionId)
  elapsedLastTickAtBySession.delete(sessionId)
  historyChangedReloadAt.delete(sessionId)
  historyGenerationBySession.delete(sessionId)
  capReloadInFlight.delete(sessionId)
  dirtyMidTurnSessions.delete(sessionId)
  reloadOnTurnEndSessions.delete(sessionId)
  rollbackLedgerBySession.delete(sessionId)
  forgetResetPlanEntries(sessionId)
  activeTurnSeqBySession.delete(sessionId)
  lastBusyFlushAtBySession.delete(sessionId)
  clearHistoryLoadRetry(sessionId)
  pendingSubagentChunksBySession.delete(sessionId)
  const subagentTimer = subagentChunkFlushTimerBySession.get(sessionId)
  if (subagentTimer !== undefined) {
    clearTimeout(subagentTimer)
    subagentChunkFlushTimerBySession.delete(sessionId)
  }
  pendingWorkerEventsBySession.delete(sessionId)
  const workerEventTimer = workerEventFlushTimerBySession.get(sessionId)
  if (workerEventTimer !== undefined) {
    clearTimeout(workerEventTimer)
    workerEventFlushTimerBySession.delete(sessionId)
  }
  void import('./reviewPanelStore').then((m) => {
    m.useReviewPanelStore.getState().purgeSession(sessionId)
  })
}

function hasPendingThinking(sessionId: string): boolean {
  const buf = pendingThinkingBySession.get(sessionId)
  return buf !== undefined && buf.length > 0
}

function hasPendingDelta(sessionId: string): boolean {
  const buf = pendingDeltaBySession.get(sessionId)
  return buf !== undefined && buf.length > 0
}

function sealThinking(
  messages: UIMessage[],
  activeThinkingId: string | null,
  options?: { content?: string; startedAt?: number | null },
): UIMessage[] {
  const content = options?.content ?? ''
  const startedAt = options?.startedAt ?? null
  if (content.trim()) {
    if (activeThinkingId) {
      return commitActiveThinking(messages, activeThinkingId, content, startedAt, true)
    }
    for (let i = messages.length - 1; i >= 0; i--) {
      const m = messages[i]
      if (!m || m.type !== 'thinking') continue
      if (m.completedAt) break
      const next = [...messages]
      next[i] = {
        ...m,
        content: m.content === content ? m.content : content,
        completedAt: Date.now(),
      }
      return next
    }
    return commitActiveThinking(messages, nextId(), content, startedAt, true)
  }
  if (!activeThinkingId) return messages
  const idx = messages.findIndex(
    (m) => m.id === activeThinkingId && m.type === 'thinking',
  )
  if (idx < 0) return messages
  const target = messages[idx] as Extract<UIMessage, { type: 'thinking' }>
  if (target.completedAt) return messages
  const sealed: UIMessage = { ...target, completedAt: Date.now() }
  const next = [...messages]
  next[idx] = sealed
  return next
}

function sealThinkingFromState(state: {
  messages: UIMessage[]
  activeThinkingId: string | null
  activeThinkingContent: string
  activeThinkingStartedAt: number | null
}): UIMessage[] {
  return sealThinking(state.messages, state.activeThinkingId, {
    content: state.activeThinkingContent,
    startedAt: state.activeThinkingStartedAt,
  })
}

function commitActiveThinking(
  messages: UIMessage[],
  activeThinkingId: string | null,
  content: string,
  startedAt: number | null,
  seal: boolean,
): UIMessage[] {
  if (!activeThinkingId || !content.trim()) {
    return seal ? sealThinking(messages, activeThinkingId) : messages
  }
  const idx = messages.findIndex(
    (m) => m.id === activeThinkingId && m.type === 'thinking',
  )
  const now = Date.now()
  if (idx < 0) {
    const next = [...messages]
    next.push({
      id: activeThinkingId,
      type: 'thinking',
      content,
      timestamp: startedAt ?? now,
      startedAt: startedAt ?? now,
      ...(seal ? { completedAt: now } : {}),
    })
    return next
  }
  const target = messages[idx] as Extract<UIMessage, { type: 'thinking' }>
  if (target.completedAt && !seal) return messages
  const merged: UIMessage = {
    ...target,
    content: target.content === content ? target.content : content,
    ...(seal ? { completedAt: target.completedAt ?? now } : {}),
  }
  const next = [...messages]
  next[idx] = merged
  return next
}

function collapseRepeatedAssistantTextOnce(body: string): string {
  if (body.length < 16) return body
  const maxN = Math.min(40, Math.floor(body.length / 8))
  for (let n = maxN; n >= 2; n--) {
    if (body.length % n !== 0) continue
    const unitLen = body.length / n
    if (unitLen < 8) continue
    let tiled = true
    for (let i = 1; i < n && tiled; i++) {
      const base = i * unitLen
      for (let j = 0; j < unitLen; j++) {
        if (body.charCodeAt(j) !== body.charCodeAt(base + j)) {
          tiled = false
          break
        }
      }
    }
    if (tiled) return body.slice(0, unitLen)
  }
  const firstNl = body.indexOf('\n')
  if (firstNl >= 8) {
    const unit = body.slice(0, firstNl)
    const parts = body.split('\n')
    if (parts.length >= 2 && parts.every((p) => p === unit)) return unit
  }
  return body
}

function collapseRepeatedAssistantText(text: string): string {
  if (text.length < 16) return text
  const trailing = text.match(/\n+$/)?.[0] ?? ''
  let body = trailing ? text.slice(0, -trailing.length) : text
  for (;;) {
    const next = collapseRepeatedAssistantTextOnce(body)
    if (next === body) break
    body = next
  }
  return body + trailing
}

function assistantTextAlreadyIncludes(prev: string, next: string): boolean {
  if (!next) return true
  if (prev === next) return true
  if (prev.endsWith(next)) return true
  const a = prev.trimEnd()
  const b = next.trimEnd()
  if (!b) return true
  if (a === b) return true
  if (a.endsWith(b)) return true
  return false
}

function mergeAssistantTextContent(
  prev: string,
  next: string,
  dedupEcho: boolean,
): string | null {
  if (!dedupEcho) {
    return next ? prev + next : null
  }
  const collapsedPrev = collapseRepeatedAssistantText(prev)
  const collapsedNext = collapseRepeatedAssistantText(next)
  if (assistantTextAlreadyIncludes(collapsedPrev, collapsedNext)) {
    return collapsedPrev === prev ? null : collapsedPrev
  }
  if (collapsedPrev.length > 0 && collapsedNext.startsWith(collapsedPrev)) {
    return collapsedNext
  }
  const a = collapsedPrev.trimEnd()
  const b = collapsedNext.trimEnd()
  if (a.length > 0 && b.startsWith(a)) return collapsedNext
  return collapseRepeatedAssistantText(collapsedPrev + collapsedNext)
}

const MARKDOWN_SYNC_PARSE_MAX_CHARS = 3072

function warmAssistantMarkdownCache(content: string): void {
  if (content.length <= MARKDOWN_SYNC_PARSE_MAX_CHARS) return
  void Promise.all([
    import('../utils/sanitizeNarration'),
    import('../lib/markdownWorkerClient'),
  ])
    .then(([{ sanitizeNarration }, { parseMarkdownAsync }]) =>
      parseMarkdownAsync(sanitizeNarration(content), { cacheWrite: true }),
    )
    .catch(() => {})
}

function appendAssistantTextMessage(
  messages: UIMessage[],
  content: string,
  timestamp: number,
  model?: string,
  options?: { dedupEcho?: boolean },
): UIMessage[] {
  if (!content.trim()) return messages
  const dedupEcho = options?.dedupEcho === true

  const last = messages[messages.length - 1]
  if (last?.type === 'assistant_text') {
    const mergedContent = mergeAssistantTextContent(last.content, content, dedupEcho)
    if (mergedContent === null) {
      if (!(model ?? last.model)) return messages
      const touched: UIMessage = {
        ...last,
        ...(model ?? last.model ? { model: model ?? last.model } : {}),
      }
      return [...messages.slice(0, -1), touched]
    }
    warmAssistantMarkdownCache(mergedContent)
    const merged: UIMessage = {
      ...last,
      content: mergedContent,
      ...(model ?? last.model ? { model: model ?? last.model } : {}),
    }
    return [...messages.slice(0, -1), merged]
  }

  const storedContent = dedupEcho ? collapseRepeatedAssistantText(content) : content
  warmAssistantMarkdownCache(storedContent)
  return [
    ...messages,
    {
      id: nextId(),
      type: 'assistant_text',
      content: storedContent,
      timestamp,
      ...(model ? { model } : {}),
    },
  ]
}

function echoDedupOptions(sessionId: string): { dedupEcho: boolean } {
  return { dedupEcho: dirtyMidTurnSessions.has(sessionId) }
}

function isSessionUiBusy(chatState: ChatState): boolean {
  return (
    chatState === 'streaming' ||
    chatState === 'thinking' ||
    chatState === 'tool_executing' ||
    chatState === 'permission_pending' ||
    chatState === 'awaiting_workers'
  )
}

const RETRY_STATUS_VERB_RE = /retry|backoff|rate[_\s-]?limit/i

function statusEndsProviderRetry(state: ChatState, verb: string | undefined): boolean {
  if (state === 'idle') return true
  const action = (verb ?? '').trim()
  return action.length > 0 && !RETRY_STATUS_VERB_RE.test(action)
}

function clearProviderRetryBanner(sessionId: string): void {
  const session = useChatStore.getState().sessions[sessionId]
  if (!session || session.providerRetry === null) return
  useChatStore.setState((state) => ({
    sessions: updateSessionIn(state.sessions, sessionId, () => ({ providerRetry: null })),
  }))
}

function resolvePlanningPhaseAction(verb: string | undefined, previous: string): string {
  const raw = (verb ?? '').trim()
  if (!raw || raw.toLowerCase().startsWith('iter ')) {
    return previous.trim() || 'waiting_model'
  }
  return raw
}

function resumeParentAfterWorkers(session: PerSessionState): Partial<PerSessionState> {
  if (session.chatState !== 'awaiting_workers') return {}
  return { chatState: 'thinking', planningPhaseStartedAt: Date.now() }
}

function absorbPendingStreamIntoSession(
  sessionId: string,
  session: {
    messages: UIMessage[]
    streamingText: string
    activeThinkingId: string | null
    activeThinkingContent: string
    activeThinkingStartedAt: number | null
    activeThinkingLastChunkAt: number | null
  },
): {
  messages: UIMessage[]
  streamingText: string
  activeThinkingId: string | null
  activeThinkingContent: string
  activeThinkingStartedAt: number | null
  activeThinkingLastChunkAt: number | null
} {
  const streamingText = flushPendingDeltaIntoStreaming(sessionId, session.streamingText)
  const patch = mergePendingThinkingIntoActive(session, sessionId)
  return {
    messages: commitActiveThinking(
      session.messages,
      patch.activeThinkingId,
      patch.activeThinkingContent,
      patch.activeThinkingStartedAt,
      false,
    ),
    streamingText,
    activeThinkingId: patch.activeThinkingId,
    activeThinkingContent: patch.activeThinkingContent,
    activeThinkingStartedAt: patch.activeThinkingStartedAt,
    activeThinkingLastChunkAt: patch.activeThinkingLastChunkAt,
  }
}

function commitIdleEphemeralTranscript(
  sessionId: string,
  session: {
    messages: UIMessage[]
    streamingText: string
    activeThinkingId: string | null
    activeThinkingContent: string
    activeThinkingStartedAt: number | null
    activeThinkingLastChunkAt: number | null
  },
): UIMessage[] {
  const pendingText = `${session.streamingText}${consumePendingDelta(sessionId)}`
  let messages = sealThinkingForSession(sessionId, session)
  if (pendingText.trim()) {
    messages = appendAssistantTextMessage(
      messages,
      pendingText,
      Date.now(),
      undefined,
      echoDedupOptions(sessionId),
    )
  }
  return messages
}

function stableJsonFingerprint(value: unknown): string {
  try {
    return JSON.stringify(value ?? null) ?? ''
  } catch {
    return ''
  }
}

function transcriptFingerprint(m: UIMessage): string | null {
  switch (m.type) {
    case 'thinking':
      return `thinking:${m.content.trim()}`
    case 'assistant_text':
      return `assistant:${m.content.trim()}`
    case 'user_text':
      return `user:${typeof m.userMessageIndex === 'number' ? m.userMessageIndex : ''}:${m.content.trim()}`
    case 'tool_use':
      return m.toolUseId
        ? `tool_use:${m.toolUseId}`
        : `tool_use:${m.toolName}:${stableJsonFingerprint(m.input)}`
    case 'tool_result':
      return m.toolUseId ? `tool_result:${m.toolUseId}` : null
    case 'file_edit':
      return m.editBatchId
        ? `file_edit:${m.editBatchId}`
        : `file_edit:${m.path}:${m.additions}:${m.deletions}`
    case 'command_preview':
      return `command_preview:${m.toolName}:${stableJsonFingerprint(m.input)}`
    case 'error':
      return `error:${m.code}:${m.message}`
    case 'plan_card':
      return `plan_card:${m.sourceToolUseId || m.planPath || m.title || m.id}`
    case 'curator_card':
      return `curator_card:${m.sourceToolUseId || m.implBlueprintPath || m.title || m.id}`
    case 'mode_switch_card':
      return `mode_switch:${m.planPath}:${m.status}:${m.handoffKind ?? ''}`
    case 'plan_progress':
      return `plan_progress:${m.planPath}`
    case 'permission_request':
      return `permission:${m.requestId}`
    case 'plan_mode_blocked': {
      const blockedToolUseId = m.tools.find((tool) => tool.toolUseId)?.toolUseId
      return blockedToolUseId
        ? `plan_mode_blocked:${blockedToolUseId}`
        : `plan_mode_blocked:${m.reason ?? ''}:${m.mode ?? ''}`
    }
    case 'context_compressed':
      return `context_compressed:${m.tokensBefore ?? ''}:${m.tokensAfter ?? ''}`
    case 'plan_question_answers':
      return `plan_qa:${m.items.map((item) => item.question).join('|')}`
    case 'task_summary':
      return `task_summary:${m.tasks.map((task) => task.id).join('|')}`
    case 'system':
      return `system:${m.content}`
    case 'subagent_chunk':
      return `subagent:${m.parentToolUseId ?? ''}:${m.agentId}:${m.chunkKind}:${m.delta}`
  }
}

function transcriptTextsOverlap(a: string, b: string): boolean {
  const x = a.trim()
  const y = b.trim()
  if (!x || !y) return false
  if (x === y) return true
  if (x.startsWith(y) || y.startsWith(x)) return true
  return assistantTextAlreadyIncludes(x, y) || assistantTextAlreadyIncludes(y, x)
}

function pickThinkingTimes(
  hydrated: Extract<UIMessage, { type: 'thinking' }>,
  live: Extract<UIMessage, { type: 'thinking' }>,
): { startedAt?: number; completedAt?: number } {
  const liveDur = (live.completedAt ?? 0) - (live.startedAt ?? 0)
  const hydDur = (hydrated.completedAt ?? 0) - (hydrated.startedAt ?? 0)
  if (liveDur > hydDur) {
    return {
      startedAt: live.startedAt ?? hydrated.startedAt,
      completedAt: live.completedAt ?? hydrated.completedAt,
    }
  }
  return {
    startedAt: hydrated.startedAt ?? live.startedAt,
    completedAt: hydrated.completedAt ?? live.completedAt,
  }
}

function mergeMatchedLiveMessage(hydrated: UIMessage, live: UIMessage): UIMessage {
  const stableId = live.id
  const rawId = hydrated.rawId ?? hydrated.id
  if (hydrated.type === 'thinking' && live.type === 'thinking') {
    const content =
      live.content.trim().length > hydrated.content.trim().length ? live.content : hydrated.content
    return {
      ...hydrated,
      id: stableId,
      rawId,
      content,
      ...pickThinkingTimes(hydrated, live),
    }
  }
  if (hydrated.type === 'assistant_text' && live.type === 'assistant_text') {
    const model = hydrated.model ?? live.model
    if (live.content.trim().length > hydrated.content.trim().length) {
      return {
        ...hydrated,
        id: stableId,
        rawId,
        content: live.content,
        ...(model ? { model } : {}),
      }
    }
    return { ...hydrated, id: stableId, rawId, ...(model ? { model } : {}) }
  }
  if (hydrated.type === 'file_edit' && live.type === 'file_edit') {
    return {
      ...hydrated,
      id: stableId,
      rawId,
      additions: Math.max(hydrated.additions, live.additions),
      deletions: Math.max(hydrated.deletions, live.deletions),
      diff: live.diff || hydrated.diff,
      ...(live.reverted === true ? { reverted: true } : {}),
      ...(!hydrated.toolUseId && live.toolUseId ? { toolUseId: live.toolUseId } : {}),
    }
  }
  if (hydrated.type === 'tool_use' && live.type === 'tool_use') {
    return {
      ...hydrated,
      id: stableId,
      rawId,
      ...(!hydrated.codingMode && live.codingMode
        ? toolModeFields(live.codingMode, live.codingModeAuto, live.debugSubmode)
        : {}),
      ...(hydrated.callIndex === undefined && live.callIndex !== undefined
        ? { callIndex: live.callIndex }
        : {}),
    }
  }
  if (hydrated.type === 'plan_card' && live.type === 'plan_card') {
    return live.status === 'completed' || live.todos.length >= hydrated.todos.length
      ? { ...live, rawId }
      : { ...hydrated, id: stableId, rawId }
  }
  if (hydrated.type === 'curator_card' && live.type === 'curator_card') {
    return (live.todos?.length ?? 0) >= (hydrated.todos?.length ?? 0)
      ? { ...live, rawId }
      : { ...hydrated, id: stableId, rawId }
  }
  if (hydrated.type === 'user_text' && live.type === 'user_text') {
    return {
      ...hydrated,
      id: stableId,
      rawId,
      ...(live.attachments && live.attachments.length > 0
        ? { attachments: live.attachments }
        : {}),
      ...(live.clientMsgId && !hydrated.clientMsgId
        ? { clientMsgId: live.clientMsgId }
        : {}),
    }
  }
  if (hydrated.type === 'tool_result') {
    const liveMeta =
      live.type === 'tool_result' && !isSyntheticInterruptedResult(live) ? live.meta : undefined
    return {
      ...hydrated,
      id: stableId,
      rawId,
      content: capToolResultContent(hydrated.content),
      ...(!hydrated.meta && liveMeta ? { meta: liveMeta } : {}),
    }
  }
  return { ...hydrated, id: stableId, rawId }
}

function isPendingUserText(m: UIMessage): boolean {
  return m.type === 'user_text' && m.pending === true
}

function mergeHydratedHistoryWithLiveUi(hydrated: UIMessage[], live: UIMessage[]): UIMessage[] {
  if (live.length === 0) return hydrated
  if (hydrated.length === 0) {
    return live.filter((m) => !isPendingUserText(m) || m.type === 'user_text')
  }
  const result = hydrated.slice()
  const used = new Set<UIMessage>()
  const findHydrated = (pred: (m: UIMessage) => boolean): UIMessage | undefined =>
    result.find((m) => !used.has(m) && pred(m))
  const fpIndex = new Map<string, UIMessage[]>()
  const hydratedBlockedToolUseIds = new Set<string>()
  for (const h of hydrated) {
    if (h.type === 'plan_mode_blocked') {
      for (const tool of h.tools) {
        if (tool.toolUseId) hydratedBlockedToolUseIds.add(tool.toolUseId)
      }
    }
    const hfp = transcriptFingerprint(h)
    if (!hfp) continue
    const bucket = fpIndex.get(hfp)
    if (bucket) bucket.push(h)
    else fpIndex.set(hfp, [h])
  }
  const takeByFingerprint = (fp: string): UIMessage | undefined => {
    const bucket = fpIndex.get(fp)
    if (!bucket) return undefined
    while (bucket.length > 0) {
      const candidate = bucket[0]!
      if (used.has(candidate)) {
        bucket.shift()
        continue
      }
      return candidate
    }
    return undefined
  }
  let lastPlaceIdx = -1

  for (const liveMsg of live) {
    const fp = transcriptFingerprint(liveMsg)
    let match: UIMessage | undefined
    if (fp) {
      match = takeByFingerprint(fp)
    }
    if (!match && liveMsg.type === 'assistant_text') {
      match = findHydrated(
        (h) => h.type === 'assistant_text' && transcriptTextsOverlap(h.content, liveMsg.content),
      )
    }
    if (!match && liveMsg.type === 'thinking') {
      match = findHydrated(
        (h) => h.type === 'thinking' && transcriptTextsOverlap(h.content, liveMsg.content),
      )
    }
    if (!match && liveMsg.type === 'user_text') {
      if (liveMsg.clientMsgId) {
        match = findHydrated(
          (h) => h.type === 'user_text' && h.clientMsgId === liveMsg.clientMsgId,
        )
      }
      if (!match && typeof liveMsg.userMessageIndex === 'number') {
        match = findHydrated(
          (h) =>
            h.type === 'user_text' &&
            h.userMessageIndex === liveMsg.userMessageIndex,
        )
      }
      if (!match) {
        const fromIdx = lastPlaceIdx + 1
        match = result.find(
          (m, idx) =>
            idx >= fromIdx &&
            !used.has(m) &&
            m.type === 'user_text' &&
            m.content.trim() === liveMsg.content.trim(),
        )
      }
    }
    if (match) {
      used.add(match)
      const idx = result.indexOf(match)
      if (idx >= 0) {
        result[idx] = mergeMatchedLiveMessage(match, liveMsg)
        lastPlaceIdx = idx
      }
      continue
    }
    if (
      liveMsg.type === 'plan_mode_blocked' &&
      liveMsg.tools.length > 0 &&
      liveMsg.tools.every(
        (tool) => !!tool.toolUseId && hydratedBlockedToolUseIds.has(tool.toolUseId),
      )
    ) {
      continue
    }
    let insertAt: number
    if (lastPlaceIdx >= 0) {
      insertAt = Math.min(lastPlaceIdx + 1, result.length)
    } else if (liveMsg.type === 'user_text') {
      insertAt = result.length
    } else {
      let hydUserIdx = -1
      for (let i = result.length - 1; i >= 0; i--) {
        if (result[i]?.type === 'user_text') {
          hydUserIdx = i
          break
        }
      }
      insertAt = hydUserIdx >= 0 ? hydUserIdx + 1 : result.length
    }
    result.splice(insertAt, 0, liveMsg)
    used.add(liveMsg)
    lastPlaceIdx = insertAt
  }
  return result
}

function dropHydratedBlockedToolUses(sessionId: string, messages: UIMessage[]): UIMessage[] {
  const blocked = planModeBlockedToolUseIdsBySession.get(sessionId)
  const inlined = updatePlanInlineToolUseIdsBySession.get(sessionId)
  if ((!blocked || blocked.size === 0) && (!inlined || inlined.size === 0)) return messages
  return messages.filter((m) => {
    if (m.type !== 'tool_use' && m.type !== 'tool_result') return true
    if (blocked && blocked.has(m.toolUseId)) return false
    if (inlined && inlined.has(m.toolUseId)) return false
    return true
  })
}

function mergeSubagentTimelineRecords(
  live: Record<string, SubagentTimelineBucket>,
  restored: Record<string, SubagentTimelineBucket>,
): Record<string, SubagentTimelineBucket> {
  const out: Record<string, SubagentTimelineBucket> = { ...restored }
  for (const [parentId, liveBucket] of Object.entries(live)) {
    const rest = out[parentId]
    if (!rest) {
      out[parentId] = liveBucket
      continue
    }
    const agents = { ...rest.agents }
    for (const [agentId, liveTl] of Object.entries(liveBucket.agents)) {
      const r = agents[agentId]
      if (!r) {
        agents[agentId] = liveTl
        continue
      }
      const liveRicher =
        (liveTl.entries?.length ?? 0) > (r.entries?.length ?? 0) || liveTl.updatedAt > r.updatedAt
      agents[agentId] = liveRicher
        ? {
            ...r,
            ...liveTl,
            finalOutput: liveTl.finalOutput || r.finalOutput,
          }
        : {
            ...liveTl,
            ...r,
            finalOutput: r.finalOutput || liveTl.finalOutput,
          }
    }
    out[parentId] = {
      ...rest,
      parentToolName: rest.parentToolName || liveBucket.parentToolName,
      agents,
    }
  }
  return out
}

function mergeAgentNotifications(
  live: Record<string, AgentTaskNotification>,
  restored: Record<string, AgentTaskNotification>,
): Record<string, AgentTaskNotification> {
  const out: Record<string, AgentTaskNotification> = { ...restored }
  for (const [id, n] of Object.entries(live)) {
    const r = out[id]
    if (!r) {
      out[id] = n
      continue
    }
    const summary =
      (r.summary?.length ?? 0) >= (n.summary?.length ?? 0) ? r.summary : n.summary
    out[id] = {
      ...r,
      ...n,
      summary: summary || r.summary || n.summary,
      status: r.status === 'completed' || n.status === 'completed' ? 'completed' : n.status,
    }
  }
  return out
}

function remapActiveThinkingId(
  messages: UIMessage[],
  prevId: string | null,
  prevContent: string,
): string | null {
  if (!prevId) return null
  if (messages.some((m) => m.id === prevId && m.type === 'thinking')) return prevId
  const needle = prevContent.trim()
  if (!needle) return null
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]
    if (m && m.type === 'thinking' && transcriptTextsOverlap(m.content, needle)) {
      return m.id
    }
  }
  return prevId
}

function updateSessionIn(
  sessions: Record<string, PerSessionState>,
  sessionId: string,
  updater: (s: PerSessionState) => Partial<PerSessionState>,
): Record<string, PerSessionState> {
  const session = sessions[sessionId]
  if (!session) return sessions
  return { ...sessions, [sessionId]: { ...session, ...updater(session) } }
}

const PII_KIND_ALIAS_FRONTEND: Record<string, string> = {
  authorization_header: 'auth_header',
  mac_address: 'mac',
}

function applyDebugPiiStatsDelta(
  update: (updater: (s: PerSessionState) => Partial<PerSessionState>) => void,
  payload: Record<string, unknown>,
) {
  const totalDelta =
    typeof payload.total === 'number' && Number.isFinite(payload.total)
      ? Math.max(0, Math.floor(payload.total as number))
      : 0
  const rawCounts =
    payload.counts && typeof payload.counts === 'object'
      ? (payload.counts as Record<string, unknown>)
      : {}
  const countsDelta: Record<string, number> = {}
  for (const [rawKey, value] of Object.entries(rawCounts)) {
    if (typeof rawKey !== 'string' || rawKey.length === 0) continue
    const num = typeof value === 'number' ? value : Number(value)
    if (!Number.isFinite(num) || num <= 0) continue
    const key = PII_KIND_ALIAS_FRONTEND[rawKey] ?? rawKey
    countsDelta[key] = (countsDelta[key] ?? 0) + Math.floor(num)
  }
  if (totalDelta <= 0 && Object.keys(countsDelta).length === 0) return
  update((session) => {
    const prev = session.debugPiiStats ?? {
      total: 0,
      counts: {},
      lastEventAt: null,
    }
    const mergedCounts: Record<string, number> = { ...prev.counts }
    for (const [key, value] of Object.entries(countsDelta)) {
      mergedCounts[key] = (mergedCounts[key] ?? 0) + value
    }
    return {
      debugPiiStats: {
        total: prev.total + totalDelta,
        counts: mergedCounts,
        lastEventAt: Date.now(),
      },
    }
  })
}

async function hydrateCumulativeTokensFromUsage(sessionId: string): Promise<void> {
  try {
    await useUsageStore.getState().fetch()
    const persisted = useUsageStore.getState().summary?.bySession?.[sessionId]?.totalTokens ?? 0
    if (!Number.isFinite(persisted) || persisted <= 0) return
    useChatStore.setState((state) => {
      const session = state.sessions[sessionId]
      if (!session) return state
      const nextValue = Math.max(session.cumulativeTokens ?? 0, Math.floor(persisted))
      if (nextValue === session.cumulativeTokens) return state
      return {
        sessions: {
          ...state.sessions,
          [sessionId]: { ...session, cumulativeTokens: nextValue },
        },
      }
    })
  } catch {

  }
}

const HISTORY_PAGE_SIZE = 200

export const MAX_IN_MEMORY_MESSAGES = 2500
const MESSAGE_TRIM_CHUNK = 500

const MAX_TOOL_RESULT_CHARS = 200_000

function capToolResultContent(content: unknown): unknown {
  if (typeof content === 'string' && content.length > MAX_TOOL_RESULT_CHARS) {
    const dropped = content.length - MAX_TOOL_RESULT_CHARS
    return `${content.slice(0, MAX_TOOL_RESULT_CHARS)}\n${truncatedCharsNote(dropped)}`
  }
  if (Array.isArray(content)) {
    let mutated = false
    const capped = content.map((item) => {
      if (
        item &&
        typeof item === 'object' &&
        typeof (item as { text?: unknown }).text === 'string' &&
        ((item as { text: string }).text.length > MAX_TOOL_RESULT_CHARS)
      ) {
        mutated = true
        const text = (item as { text: string }).text
        const dropped = text.length - MAX_TOOL_RESULT_CHARS
        return {
          ...(item as Record<string, unknown>),
          text: `${text.slice(0, MAX_TOOL_RESULT_CHARS)}\n${truncatedCharsNote(dropped)}`,
        }
      }
      return item
    })
    return mutated ? capped : content
  }
  if (
    content &&
    typeof content === 'object' &&
    typeof (content as { text?: unknown }).text === 'string' &&
    ((content as { text: string }).text.length > MAX_TOOL_RESULT_CHARS)
  ) {
    const text = (content as { text: string }).text
    const dropped = text.length - MAX_TOOL_RESULT_CHARS
    return {
      ...(content as Record<string, unknown>),
      text: `${text.slice(0, MAX_TOOL_RESULT_CHARS)}\n${truncatedCharsNote(dropped)}`,
    }
  }
  return content
}

function stripAttachmentMarkersForDisplay(content: string, allowEmpty = false): string {
  if (!content.includes('[IMAGE:') && !content.includes('[Attached file:')) return content
  const kept = content.split('\n').filter((line) => {
    const t = line.trim()
    if (t.startsWith('[IMAGE:') && t.endsWith(']')) return false
    if (t.startsWith('[Attached file:') && t.endsWith(']')) return false
    return true
  })
  const result = kept.join('\n').replace(/\n{3,}/g, '\n\n').trim()
  if (result.length > 0) return result
  return allowEmpty ? '' : content
}

function mapPersistedAttachments(entry: MessageEntry): UIAttachment[] | undefined {
  if (!Array.isArray(entry.attachments) || entry.attachments.length === 0) return undefined
  const mapped: UIAttachment[] = []
  for (const att of entry.attachments) {
    if (!att) continue
    const type = att.type === 'image' ? 'image' : 'file'
    const rawName = att.name || att.path || type
    mapped.push({
      type,
      name: rawName.replace(/^[0-9a-f]{8}-(?=.)/i, ''),
      ...(att.path ? { path: att.path } : {}),
      data: att.data,
      mimeType: att.mimeType,
    })
  }
  return mapped.length > 0 ? mapped : undefined
}

function extractDisplayBriefFromTaskEnvelope(content: string): string | null {
  const trimmed = content.trimStart()
  if (!trimmed.startsWith('[Design task')) return null
  if (!trimmed.includes('EXCLUSIVE TASK FOR THIS TURN]')) return null
  const briefIdx = trimmed.indexOf('\nBrief:')
  if (briefIdx < 0) return null
  const after = trimmed.slice(briefIdx + '\nBrief:'.length)
  const terminators = [
    '\n\nSelected parameters',
    '\n\nSubject fidelity',
    '\n\nWrite every produced asset',
    '\n\nOutput',
  ]
  let end = after.length
  for (const term of terminators) {
    const idx = after.indexOf(term)
    if (idx >= 0 && idx < end) end = idx
  }
  const brief = after.slice(0, end).trim()
  return brief.length > 0 ? brief : null
}

const yieldToMainThread = () => new Promise<void>((resolve) => setTimeout(resolve, 0))

async function fetchAndMapSessionHistory(sessionId: string) {
  const { messages, pendingRewind, firstIndex, hasMore } = await sessionsApi.getMessages(
    sessionId,
    { limit: HISTORY_PAGE_SIZE },
  )
  const large = messages.length > 60
  const uiMessages = await mapHistoryMessagesToUiMessages(messages)
  for (const m of uiMessages) {
    if (m.type === 'user_text' && m.clientMsgId) {
      wsManager.confirmUserMessage(sessionId, m.clientMsgId)
    }
  }
  rememberHydratedBlockedTools(sessionId, uiMessages)
  if (large) await yieldToMainThread()
  const restoredNotifications = reconstructAgentNotifications(messages)
  const lastTodos = extractLastTodoWriteFromHistory(messages)
  if (large) await yieldToMainThread()
  const hasMessagesAfterTaskCompletion = hasUserMessagesAfterTaskCompletion(messages)
  const restoredSubagentTimelines = reconstructSubagentTimelines(messages)
  return {
    rawMessages: messages,
    uiMessages,
    restoredNotifications,
    lastTodos,
    hasMessagesAfterTaskCompletion,
    restoredSubagentTimelines,
    pendingRewind: pendingRewind ?? null,
    historyFirstIndex: firstIndex ?? 0,
    historyHasMore: hasMore === true,
  }
}

const ASK_ANSWER_TEXT_MARKER = 'Here are my answers to your clarifying questions:'

function tryParseAskResponseUserText(
  text: string,
): { items: Array<{ question: string; answer: string | string[] }>; details?: string } | null {
  const idx = text.indexOf(ASK_ANSWER_TEXT_MARKER)
  if (idx < 0) return null
  const body = text.slice(idx + ASK_ANSWER_TEXT_MARKER.length)
  const items: Array<{ question: string; answer: string | string[] }> = []
  const lines = body.split('\n')
  let i = 0
  let detailsBuf: string[] | null = null
  while (i < lines.length) {
    const line = lines[i] ?? ''
    if (line.startsWith('Additional details from the user:') || line.startsWith('Additional details:')) {
      detailsBuf = []
      i++
      continue
    }
    if (detailsBuf) {
      detailsBuf.push(line)
      i++
      continue
    }
    const m = /^\s*(\d+)\.\s+(.+?)\s*$/.exec(line)
    if (m && m[2]) {
      const question = m[2]
      const answers: string[] = []
      i++
      while (i < lines.length) {
        const next = lines[i] ?? ''
        const am = /^\s+->\s+(.+?)\s*$/.exec(next)
        if (!am) break
        if (am[1] && am[1] !== '(no answer)' && am[1] !== '(skipped)') answers.push(am[1])
        i++
      }
      items.push({
        question,
        answer: answers.length === 0 ? '' : answers.length === 1 ? answers[0]! : answers,
      })
      continue
    }
    i++
  }
  const details = detailsBuf ? detailsBuf.join('\n').trim() : undefined
  if (items.length === 0 && !details) return null
  return details ? { items, details } : { items }
}

function reconstructSubagentTimelines(
  messages: MessageEntry[],
): Record<string, SubagentTimelineBucket> {
  const buckets: Record<string, SubagentTimelineBucket> = {}
  const ensureAgentTimeline = (
    bucket: SubagentTimelineBucket,
    agentId: string,
    when: number,
    taskId?: string,
  ): AgentTimeline => {
    const prev = bucket.agents[agentId]
    if (prev) {
      if (taskId && !prev.taskId) prev.taskId = taskId
      return prev
    }
    const fresh: AgentTimeline = {
      agentId,
      taskId,
      status: 'running',
      entries: [],
      startedAt: when,
      updatedAt: when,
    }
    bucket.agents[agentId] = fresh
    return fresh
  }

  for (const msg of messages) {
    const baseTs = new Date(msg.timestamp).getTime()
    const historyBlocks = assistantBlocksFromMessage(msg)
    if (historyBlocks.length > 0) {
      for (const rawBlock of historyBlocks) {
        if (rawBlock.type === 'tool_use' && typeof rawBlock.name === 'string' && rawBlock.id) {
          if (isSubagentParentTool(rawBlock.name)) {
            if (!buckets[rawBlock.id]) {
              buckets[rawBlock.id] = {
                parentToolUseId: rawBlock.id,
                parentToolName: rawBlock.name,
                agents: {},
              }
            }
          }
        }
        if (rawBlock.type === 'subagent_chunk' && typeof rawBlock.agent_id === 'string') {
          const parentId = typeof rawBlock.parent_tool_use_id === 'string' ? rawBlock.parent_tool_use_id : ''
          if (!parentId) continue
          const bucket =
            buckets[parentId] ?? {
              parentToolUseId: parentId,
              parentToolName: 'Task',
              agents: {},
            }
          buckets[parentId] = bucket
          const when = typeof rawBlock.timestamp_ms === 'number' && Number.isFinite(rawBlock.timestamp_ms)
            ? rawBlock.timestamp_ms
            : baseTs
          const timeline = ensureAgentTimeline(
            bucket,
            rawBlock.agent_id,
            when,
            typeof rawBlock.task_id === 'string' ? rawBlock.task_id : undefined,
          )
          const entry = subagentChunkToEntry(
            typeof rawBlock.kind === 'string' ? rawBlock.kind : 'Chunk',
            typeof rawBlock.delta === 'string' ? rawBlock.delta : '',
          )
          const merged = appendTimelineEntry(timeline, entry, when)
          bucket.agents[rawBlock.agent_id] = merged
        }
        if (rawBlock.type === 'worker_event' && typeof rawBlock.worker_id === 'string') {
          const parentId = typeof rawBlock.parent_tool_use_id === 'string' ? rawBlock.parent_tool_use_id : ''
          if (!parentId) continue
          const bucket =
            buckets[parentId] ?? {
              parentToolUseId: parentId,
              parentToolName: 'spawn_workers',
              agents: {},
            }
          buckets[parentId] = bucket
          const when = typeof rawBlock.timestamp_ms === 'number' && Number.isFinite(rawBlock.timestamp_ms)
            ? rawBlock.timestamp_ms
            : baseTs
          const timeline = ensureAgentTimeline(bucket, rawBlock.worker_id, when)
          const payload =
            rawBlock.payload && typeof rawBlock.payload === 'object'
              ? (rawBlock.payload as Record<string, unknown>)
              : undefined
          const kindStr = typeof rawBlock.kind === 'string' ? rawBlock.kind : 'status'
          bucket.agents[rawBlock.worker_id] = applyWorkerEventToTimeline(
            timeline,
            kindStr,
            payload,
            when,
          )
        }
      }
    }
    const userBlocks = userHistoryBlocksFromContent(msg.content)
    if ((msg.type === 'user' || msg.type === 'tool_result') && userBlocks) {
      for (const rawBlock of userBlocks) {
        if (rawBlock.type === 'tool_result' && typeof rawBlock.tool_use_id === 'string') {
          const bucket = buckets[rawBlock.tool_use_id]
          if (!bucket) continue
          const finalText =
            typeof rawBlock.content === 'string'
              ? rawBlock.content
              : extractTextFromRawContent(rawBlock.content)
          const isError = !!rawBlock.is_error
          for (const agentId of Object.keys(bucket.agents)) {
            const t = bucket.agents[agentId]!
            t.status = isError ? 'error' : 'completed'
            if (finalText && !t.finalOutput) t.finalOutput = finalText
          }
        }
      }
    }
  }
  return buckets
}

export const useChatStore = create<ChatStore>((set, get) => ({
  sessions: {},
  sessionCodingMode: {},
  sessionAutoResolvedMode: {},
  sessionAutoRouteReason: {},
  sessionPendingCodingMode: {},
  pendingSessionCodingMode: null,

  getSession: (sessionId) => get().sessions[sessionId] ?? createDefaultSessionState(),

  connectToSession: (sessionId, options) => {
    void useCLITaskStore.getState().fetchSessionTasks(sessionId)

    const existing = get().sessions[sessionId]
    if (existing && existing.connectionState !== 'disconnected' && !options?.force) {
      void useWorkersStore.getState().fetchByParent(sessionId)
      return
    }
    if (options?.force) {
      wsManager.clearHandlers(sessionId)
      wsManager.disconnect(sessionId)
    }
    if (hasPendingDelta(sessionId) || hasPendingThinking(sessionId)) {
      set((s) => {
        const cur = s.sessions[sessionId]
        if (!cur) return s
        const absorbed = absorbPendingStreamIntoSession(sessionId, cur)
        return {
          sessions: updateSessionIn(s.sessions, sessionId, () => absorbed),
        }
      })
    }

    clearSessionStreamBuffers(sessionId)

    const tracksToolRuns = !useTeamStore.getState().getMemberBySessionId(sessionId)
    set((s) => {
      const prev = s.sessions[sessionId]
      const base = prev ?? createDefaultSessionState()
      return {
        sessions: {
          ...s.sessions,
          [sessionId]: {
            ...base,
            connectionState: 'connecting',
            ...(tracksToolRuns
              ? {
                  inFlightTools: base.inFlightTools ?? NO_IN_FLIGHT_TOOLS,
                  awaitingApprovalTools: base.awaitingApprovalTools ?? NO_AWAITING_APPROVAL_TOOLS,
                }
              : {}),
          },
        },
      }
    })

    wsManager.clearHandlers(sessionId)
    wsManager.connect(sessionId)
    useSessionStore.getState().recordBrowseSessionWorkDir(sessionId)
    wsManager.onMessage(sessionId, (msg) => {
      if (msg.type === 'connected') {
        const prevSession = get().sessions[sessionId]
        const isReconnect =
          prevSession?.connectionState === 'reconnecting' ||
          (prevSession?.connectionState === 'connecting' &&
            prevSession?.historyLoaded === true)
        set((s) => ({
          sessions: updateSessionIn(s.sessions, sessionId, () => ({
            connectionState: 'connected',
          })),
        }))
        if (isReconnect) {
          const cur = get().sessions[sessionId]
          const uiActive =
            cur?.chatState === 'thinking' ||
            cur?.chatState === 'tool_executing' ||
            cur?.chatState === 'streaming' ||
            cur?.chatState === 'permission_pending'
          if (!uiActive) {
            void get().reloadHistory(sessionId)
          } else {
            const stillRunning = useSessionRunStateStore
              .getState()
              .running.has(sessionId)
            if (stillRunning) {
              dirtyMidTurnSessions.add(sessionId)
              void get().reloadHistory(sessionId)
              get().reconcileStuckSession(sessionId)
            } else {
              resyncingSessions.add(sessionId)
              void get()
                .reloadHistory(sessionId)
                .finally(() => {
                  resyncingSessions.delete(sessionId)
                  if (!backendReportsRunning(sessionId)) {
                    get().reconcileStuckSession(sessionId)
                  }
                  drainQueuedForSession(sessionId)
                })
            }
          }
        }
      }
      enqueueServerFrame(sessionId, msg)
    })

    const runtimeSelection = useSessionRuntimeStore.getState().selections[sessionId]
    void ensureSessionRuntimeSynced(sessionId, { persist: false })
      .then(() => {
        runtimeSyncFailureToastSessions.delete(sessionId)
        runtimeSyncRetrySessions.delete(sessionId)
      })
      .catch((err) => {
        handleRuntimeSyncFailure(sessionId, err)
        if (runtimeSelection) {
          wsManager.send(sessionId, {
            type: 'set_runtime_config',
            persist: false,
            ...runtimeSelection,
          })
        }
      })
    get().loadHistory(sessionId)
    sessionsApi.getSlashCommands(sessionId)
      .then(({ commands }) => {
        if (get().sessions[sessionId]) {
          set((s) => ({ sessions: updateSessionIn(s.sessions, sessionId, () => ({ slashCommands: commands })) }))
        }
      })
      .catch(() => {
        if (get().sessions[sessionId]) {
          set((s) => ({ sessions: updateSessionIn(s.sessions, sessionId, () => ({ slashCommands: [] })) }))
        }
      })
  },

  connectToWorker: (workerId) => {
    const existing = get().sessions[workerId]
    if (existing && existing.connectionState !== 'disconnected') return

    consumePendingDelta(workerId)
    consumePendingThinking(workerId)
    clearSessionStreamBuffers(workerId)
    purgeSessionEphemera(workerId)
    workerSessionIds.add(workerId)

    set((s) => ({
      sessions: {
        ...s.sessions,
        [workerId]: {
          ...createDefaultSessionState(),
          connectionState: 'connecting',
          messages: [],
          historyLoaded: true,
          inFlightTools: NO_IN_FLIGHT_TOOLS,
          awaitingApprovalTools: NO_AWAITING_APPROVAL_TOOLS,
        },
      },
    }))

    wsManager.clearHandlers(workerId)
    wsManager.resetFeedCursor(workerId)
    wsManager.connect(workerId, { pathPrefix: '/ws/worker', force: true })
    wsManager.onMessage(workerId, (msg) => {
      if (msg.type === 'connected') {
        set((s) => ({
          sessions: updateSessionIn(s.sessions, workerId, () => ({
            connectionState: 'connected',
          })),
        }))
      }
      enqueueServerFrame(workerId, msg)
    })
  },

  disconnectSession: (sessionId) => {
    const session = get().sessions[sessionId]
    if (hasPendingDelta(sessionId)) {
      const text = consumePendingDelta(sessionId)
      set((s) => ({ sessions: updateSessionIn(s.sessions, sessionId, (sess) => ({ streamingText: sess.streamingText + text })) }))
    } else {
      consumePendingDelta(sessionId)
    }
    if (session) {
      const sealedMessages = sealThinkingForSession(sessionId, session)
      set((s) => ({
        sessions: updateSessionIn(s.sessions, sessionId, () => ({
          messages: sealedMessages,
          activeThinkingId: null,
          activeThinkingContent: '',
          activeThinkingStartedAt: null,
          activeThinkingLastChunkAt: null,
        })),
      }))
    } else {
      consumePendingThinking(sessionId)
    }
    clearSessionStreamBuffers(sessionId)
    purgeSessionEphemera(sessionId)
    workerSessionIds.delete(sessionId)
    void import('./workspaceQueueStore').then((m) =>
      m.purgeQueueEphemeraForSession(sessionId),
    )
    wsManager.disconnect(sessionId)
    wsManager.resetFeedCursor(sessionId)
    set((s) => {
      const { [sessionId]: _, ...sessions } = s.sessions
      const sessionCodingMode = { ...s.sessionCodingMode }
      const sessionAutoResolvedMode = { ...s.sessionAutoResolvedMode }
      const sessionAutoRouteReason = { ...s.sessionAutoRouteReason }
      const sessionPendingCodingMode = { ...s.sessionPendingCodingMode }
      delete sessionCodingMode[sessionId]
      delete sessionAutoResolvedMode[sessionId]
      delete sessionAutoRouteReason[sessionId]
      delete sessionPendingCodingMode[sessionId]
      return {
        sessions,
        sessionCodingMode,
        sessionAutoResolvedMode,
        sessionAutoRouteReason,
        sessionPendingCodingMode,
        pendingSessionCodingMode: s.pendingSessionCodingMode?.sessionId === sessionId
          ? null
          : s.pendingSessionCodingMode,
      }
    })
  },

  suspendSession: (sessionId) => {
    const session = get().sessions[sessionId]
    if (!session) return
    if (hasPendingDelta(sessionId)) {
      const text = consumePendingDelta(sessionId)
      set((s) => ({ sessions: updateSessionIn(s.sessions, sessionId, (sess) => ({ streamingText: sess.streamingText + text })) }))
    } else {
      consumePendingDelta(sessionId)
    }
    const current = get().sessions[sessionId]
    if (!current) return
    const sealedMessages = discardLiveToolCards(
      sessionId,
      sealThinkingForSession(sessionId, current),
      true,
    )
    pendingPlanUpdatesBySession.delete(sessionId)
    clearSessionStreamBuffers(sessionId)
    wsManager.disconnect(sessionId)
    const SUSPENDED_MESSAGE_WINDOW = 200
    let trimmed = sealedMessages
    if (sealedMessages.length > SUSPENDED_MESSAGE_WINDOW) {
      const cut = sealedMessages.length - SUSPENDED_MESSAGE_WINDOW
      const unackedHead = sealedMessages
        .slice(0, cut)
        .filter((m) => m.type === 'user_text' && m.pending === true && !!m.clientMsgId)
      trimmed = [...unackedHead, ...sealedMessages.slice(cut)]
    }
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, (sess) => ({
        messages: trimmed,
        ...(trimmed !== sealedMessages ? { historyLoaded: false } : {}),
        connectionState: 'disconnected',
        chatState: 'idle',
        ...NO_ACTIVE_THINKING,
        ...inFlightToolsPatch(sess, NO_IN_FLIGHT_TOOLS),
        statusVerb: '',
        planningPhaseAction: '',
        planningPhaseDetail: '',
      })),
    }))
  },

  sendMessage: (sessionId, content, attachments, options) => {

    {
      const session = get().sessions[sessionId]
      if (session?.pendingRewind) {
        set((s) => ({
          sessions: updateSessionIn(s.sessions, sessionId, () => ({
            pendingSendAfterRewind: { content, attachments, options },
          })),
        }))
        return
      }
    }
    const userFacingContent =
      options?.displayContent?.trim() || content.trim()
    const isMemberSession = !!useTeamStore.getState().getMemberBySessionId(sessionId)

    if (!isMemberSession && !options?.__internalDrain) {
      if (!hasUsableModelForSession(sessionId)) {
        emitNoModelWarning(sessionId)
        set((s) => {
          const session = s.sessions[sessionId]
          if (!session) return s
          const cleaned = stripNoModelErrorMessages(session.messages)
          if (cleaned === session.messages) return s
          return {
            sessions: {
              ...s.sessions,
              [sessionId]: { ...session, messages: cleaned },
            },
          }
        })
        return
      }
    }

    const uiAttachments: UIAttachment[] | undefined =
      attachments && attachments.length > 0
        ? attachments.map((a) => ({
            type: a.type,
            name: a.name || a.path || a.mimeType || a.type,
            ...(a.path ? { path: a.path } : {}),
            data: a.data,
            mimeType: a.mimeType,
          }))
        : undefined

    if (!isMemberSession && !options?.__internalDrain) {
      const queueState = useWorkspaceQueueStore.getState()
      const sameSessionRunning = useSessionRunStateStore
        .getState()
        .running.has(sessionId)
      const ownQueueLen = queueState.getQueueForSession(sessionId).length
      const approvalPending = !!get().sessions[sessionId]?.pendingPermission
      if (
        sameSessionRunning ||
        approvalPending ||
        ownQueueLen > 0 ||
        resyncingSessions.has(sessionId)
      ) {
        const passthroughOptions = options
          ? {
              displayContent: options.displayContent,
              hiddenPrompt: options.hiddenPrompt,
              skillTag: options.skillTag,
            }
          : undefined
        queueState.enqueue(sessionId, content, attachments, passthroughOptions)
        return
      }
    }
    if (!isMemberSession && !options?.__internalDrain && wsManager.isAbandoned(sessionId)) {
      useUIStore.getState().addToast({
        type: 'error',
        message: t('chat.connectionLost'),
        duration: 10000,
        sessionId,
        action: {
          label: t('chat.reconnect'),
          onClick: () => {
            get().connectToSession(sessionId, { force: true })
          },
        },
      })
      return
    }

    consumePendingThinking(sessionId)
    const taskStore = useCLITaskStore.getState()
    const sessionTasks = taskStore.tasksBySessionId[sessionId] ?? []
    const allTasksDone = sessionTasks.length > 0 && sessionTasks.every((t) => t.status === 'completed')
    const completedTaskSummary = allTasksDone
      ? sessionTasks.map((t) => ({ id: t.id, subject: t.subject, status: t.status, activeForm: t.activeForm }))
      : []

    if (!isMemberSession && allTasksDone) {
      void taskStore.resetCompletedTasks(sessionId)
    }

    const clientMsgId = !isMemberSession ? crypto.randomUUID() : null

    continuationPrefixBySession.delete(sessionId)
    rollbackLedgerBySession.delete(sessionId)
    set((s) => {
      const session = s.sessions[sessionId] ?? createDefaultSessionState()
      const bufferedDelta = consumePendingDelta(sessionId)
      const pendingAssistantText = `${session.streamingText}${bufferedDelta}`

      const newMessages = pendingAssistantText.trim()
        ? appendAssistantTextMessage(session.messages, pendingAssistantText, Date.now(), undefined, echoDedupOptions(sessionId))
        : [...session.messages]
      if (!isMemberSession && allTasksDone) {
        newMessages.push({
          id: nextId(),
          type: 'task_summary',
          tasks: completedTaskSummary,
          timestamp: Date.now(),
        })
      }
      const userMessage: UIMessage = {
        id: nextId(),
        type: 'user_text',
        content: userFacingContent,
        attachments: isMemberSession ? undefined : uiAttachments,
        timestamp: Date.now(),
        ...(isMemberSession ? { pending: true } : {}),
        ...(clientMsgId ? { pending: true, clientMsgId } : {}),
      }
      newMessages.push(userMessage)

      return {
        sessions: {
          ...s.sessions,
          [sessionId]: {
            ...session,
            messages: newMessages,
            chatState: 'thinking',
            stopRequested: false,
            elapsedSeconds: 0,
            planningPhaseStartedAt: Date.now(),
            streamingText: '',
            statusVerb: isMemberSession ? '' : randomSpinnerVerb(),
            planningPhaseAction: 'waiting_model',
            planningPhaseDetail: '',
            ...NO_ACTIVE_THINKING,
            ...settledToolStatePatch(session),
            providerRetry: null,
            connectionState: isMemberSession ? 'connected' : session.connectionState,
          },
        },
      }
    })

    if (!isMemberSession) {
      elapsedLastTickAtBySession.set(sessionId, Date.now())
      ensureElapsedTicker()
    }

    if (isMemberSession) {
      void useTeamStore.getState().sendMessageToMember(sessionId, userFacingContent)
        .catch((err) => {
          set((s) => ({
            sessions: updateSessionIn(s.sessions, sessionId, (session) => ({
              chatState: 'idle',
              messages: [
                ...session.messages,
                {
                  id: nextId(),
                  type: 'error',
                  message: err instanceof Error ? err.message : String(err),
                  code: 'TEAM_MEMBER_MESSAGE_FAILED',
                  timestamp: Date.now(),
                },
              ],
            })),
          }))
        })
      return
    }

    if (runtimeSyncRetrySessions.has(sessionId)) {
      runtimeSyncRetrySessions.delete(sessionId)
      void ensureSessionRuntimeSynced(sessionId, { persist: false })
        .then(() => {
          runtimeSyncFailureToastSessions.delete(sessionId)
        })
        .catch((err) => {
          handleRuntimeSyncFailure(sessionId, err)
        })
    }
    queueSessionRuntimeSync(sessionId, { persist: false })
    if (!options?.__internalDrain) {
      lastDirectSendBySession.set(sessionId, {
        content,
        attachments,
        displayContent: options?.displayContent,
        hiddenPrompt: options?.hiddenPrompt,
        skillTag: options?.skillTag,
        at: Date.now(),
      })
    }
    wsManager.send(sessionId, {
      type: 'user_message',
      content,
      attachments,
      ...(clientMsgId ? { clientMsgId } : {}),
      ...(options?.displayContent?.trim()
        ? { displayContent: options.displayContent.trim() }
        : {}),
    })
  },

  respondToPermission: (sessionId, requestId, allowed, options) => {
    if (wsManager.isAbandoned(sessionId)) {
      useUIStore.getState().addToast({
        type: 'error',
        message: t('chat.connectionLost'),
        duration: 10000,
        sessionId,
        action: {
          label: t('chat.reconnect'),
          onClick: () => {
            get().connectToSession(sessionId, { force: true })
          },
        },
      })
      return false
    }
    const currentSession = get().sessions[sessionId]
    const queuedRequest = currentSession
      ? permissionQueueOf(currentSession).find((p) => p.requestId === requestId) ?? null
      : null
    const feedback = options?.feedback?.trim()
    const pattern = options?.pattern?.trim()
    wsManager.send(sessionId, {
      type: 'permission_response',
      requestId,
      allowed,
      ...(options?.rule ? { rule: options.rule } : {}),
      ...(pattern && options?.rule && options.rule !== 'once' ? { pattern } : {}),
      ...(feedback ? { feedback } : {}),
      ...(options?.updatedInput ? { updatedInput: options.updatedInput } : {}),
      ...(queuedRequest?.toolName ? { toolName: queuedRequest.toolName } : {}),
    })
    rememberSessionId(resolvedPermissionIdsBySession, sessionId, requestId)
    if (options?.rule && options.rule !== 'once') {
      void import('./approvalRulesStore').then((m) => {
        const rulesStore = m.useApprovalRulesStore.getState()
        if (rulesStore.loaded) void rulesStore.refresh()
      })
    }
    set((s) => {
      const session = s.sessions[sessionId]
      if (!session) return s
      const queue = permissionQueueOf(session)
      const pending = queue.find((p) => p.requestId === requestId) ?? queuedRequest
      const nextQueue = queue.filter((p) => p.requestId !== requestId)
      const isQuestion = isAskQuestionToolName(pending?.toolName)
      let messages = session.messages
      if (
        allowed &&
        isQuestion &&
        pending &&
        options?.updatedInput &&
        typeof options.updatedInput === 'object'
      ) {
        const items = collectPlanAnswerItems(pending.input, options.updatedInput)
        const detailsRaw = (options.updatedInput as Record<string, unknown>).details
        const details =
          typeof detailsRaw === 'string' && detailsRaw.trim() ? detailsRaw.trim() : undefined
        if (items.length > 0 || details) {
          messages = [
            ...messages,
            {
              id: nextId(),
              type: 'plan_question_answers',
              timestamp: Date.now(),
              items,
              ...(details ? { details } : {}),
            },
          ]
        }
      }
      return {
        sessions: updateSessionIn(s.sessions, sessionId, (sess) => {
          const clocks = allowed
            ? restartApprovedToolClocks(sess, [requestId], Date.now())
            : inFlightToolsOf(sess)
          return {
            ...inFlightToolsPatch(sess, clocks),
            ...permissionQueuePatch(nextQueue, sess, clocks),
            permissionResolutions: withPermissionResolution(
              sess,
              [requestId],
              allowed ? 'approved' : 'denied',
            ),
            chatState:
              nextQueue.length > 0
                ? 'permission_pending'
                : allowed
                  ? 'tool_executing'
                  : 'thinking',
            planningPhaseStartedAt: Date.now(),
            messages: allowed ? messages : resolveDanglingPlanCards(messages),
          }
        }),
      }
    })
    return true
  },

  setSessionRuntime: (sessionId, selection, options) => {
    wsManager.send(sessionId, {
      type: 'set_runtime_config',
      persist: options?.persist ?? true,
      ...selection,
    })
  },

  setSessionPermissionMode: (sessionId, mode) => {
    wsManager.send(sessionId, { type: 'set_permission_mode', mode })
  },

  setSessionCodingMode: (sessionId, mode, scope = 'session') => {
    const session = get().sessions[sessionId]
    if (!session) return
    wsManager.send(sessionId, { type: 'set_coding_mode', mode, scope, confirmed: false })
    if (isSessionUiBusy(session.chatState) && get().sessionCodingMode[sessionId] !== mode) {
      set((s) => ({
        sessionPendingCodingMode: { ...s.sessionPendingCodingMode, [sessionId]: mode },
      }))
    } else if (get().sessionPendingCodingMode[sessionId]) {
      clearPendingSessionMode(sessionId)
    }
  },

  resolveSessionCodingMode: (confirmed) => {
    const pending = get().pendingSessionCodingMode
    if (!pending) return
    set({ pendingSessionCodingMode: null })
    if (!confirmed) return
    const session = get().sessions[pending.sessionId]
    if (!session) return
    wsManager.send(pending.sessionId, {
      type: 'set_coding_mode',
      mode: pending.mode,
      scope: pending.scope,
      confirmed: true,
    })
    if (isSessionUiBusy(session.chatState)) {
      set((s) => ({
        sessionPendingCodingMode: {
          ...s.sessionPendingCodingMode,
          [pending.sessionId]: pending.mode,
        },
      }))
    }
  },

  hydrateSessionCodingMode: async (sessionId) => {
    if (!sessionId || sessionId.startsWith('__') || sessionId.startsWith('team-member:')) return
    if (wsManager.isConnected(sessionId)) {
      wsManager.send(sessionId, { type: 'prewarm_session' })
      return
    }
    const load = Symbol()
    sessionModeLoads.set(sessionId, load)
    try {
      const res = await codingModesApi.getForSession(sessionId)
      if (sessionModeLoads.get(sessionId) !== load) return
      if (!res || typeof res !== 'object' || !('sessionMode' in res)) return
      const mode: CodingModeId | null =
        res.auto === true
          ? 'auto'
          : typeof res.sessionMode === 'string' && res.sessionMode.trim()
            ? (res.sessionMode.trim() as CodingModeId)
            : null
      set((s) => {
        if (mode) {
          return s.sessionCodingMode[sessionId] === mode
            ? s
            : { sessionCodingMode: { ...s.sessionCodingMode, [sessionId]: mode } }
        }
        if (!s.sessionCodingMode[sessionId]) return s
        const sessionCodingMode = { ...s.sessionCodingMode }
        delete sessionCodingMode[sessionId]
        return { sessionCodingMode }
      })
    } catch (err) {
      if (import.meta.env?.DEV) {
        console.debug('[chatStore] session coding mode hydration failed', sessionId, err)
      }
    } finally {
      if (sessionModeLoads.get(sessionId) === load) {
        sessionModeLoads.delete(sessionId)
        if (wsManager.isConnected(sessionId)) wsManager.send(sessionId, { type: 'prewarm_session' })
      }
    }
  },

  setSessionDebugSubmode: (sessionId, submode, params) => {
    if (!get().sessions[sessionId]) return
    wsManager.send(sessionId, { type: 'set_debug_submode', submode, params })
  },

  dismissAgentTaskNotification: (sessionId, toolUseId) => {
    if (!get().sessions[sessionId]?.agentTaskNotifications[toolUseId]) return
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, (session) => {
        const next = { ...session.agentTaskNotifications }
        delete next[toolUseId]
        return { agentTaskNotifications: next }
      }),
    }))
  },

  cancelTool: (sessionId, toolUseId) => {
    wsManager.send(sessionId, { type: 'cancel_tool', sessionId, toolUseId })
  },

  reconcileStuckSession: (sessionId) => {
    const session = get().sessions[sessionId]
    if (!session) return
    const isStuckActive =
      session.chatState === 'thinking' ||
      session.chatState === 'tool_executing' ||
      session.chatState === 'streaming' ||
      session.chatState === 'awaiting_workers'
    if (!isStuckActive) {
      const deferTimer = stuckReconcileDeferTimers.get(sessionId)
      if (deferTimer) {
        clearTimeout(deferTimer)
        stuckReconcileDeferTimers.delete(sessionId)
      }
      if (session.stopRequested) {
        set((s) => ({
          sessions: updateSessionIn(s.sessions, sessionId, () => ({
            stopRequested: false,
          })),
        }))
      }
      return
    }
    const lastActivityAt = lastStreamActivityAtBySession.get(sessionId) ?? 0
    const sinceLastActivity = Date.now() - lastActivityAt
    const hasBufferedStream =
      hasPendingDelta(sessionId) || hasPendingThinking(sessionId)
    if (hasBufferedStream || sinceLastActivity < STUCK_RECONCILE_QUIET_MS) {
      const existingTimer = stuckReconcileDeferTimers.get(sessionId)
      if (existingTimer) clearTimeout(existingTimer)
      stuckReconcileDeferTimers.set(
        sessionId,
        setTimeout(() => {
          stuckReconcileDeferTimers.delete(sessionId)
          if (useSessionRunStateStore.getState().running.has(sessionId)) return
          get().reconcileStuckSession(sessionId)
        }, STUCK_RECONCILE_QUIET_MS),
      )
      if (hasBufferedStream) {
        set((s) => {
          const cur = s.sessions[sessionId]
          if (!cur) return s
          const absorbed = absorbPendingStreamIntoSession(sessionId, cur)
          return {
            sessions: updateSessionIn(s.sessions, sessionId, () => absorbed),
          }
        })
      }
      return
    }
    const deferTimer = stuckReconcileDeferTimers.get(sessionId)
    if (deferTimer) {
      clearTimeout(deferTimer)
      stuckReconcileDeferTimers.delete(sessionId)
    }
    continuationPrefixBySession.delete(sessionId)
    rollbackLedgerBySession.delete(sessionId)
    set((s) => {
      const cur = s.sessions[sessionId]
      if (!cur) return s
      const merged = flushPendingDeltaIntoStreaming(sessionId, cur.streamingText)
      let baseMessages = sealThinkingForSession(sessionId, cur)
      if (merged.trim()) {
        baseMessages = appendAssistantTextMessage(baseMessages, merged, Date.now(), undefined, echoDedupOptions(sessionId))
      }
      return {
        sessions: updateSessionIn(s.sessions, sessionId, (sess) => ({
          messages: settleInFlightTools(sessionId, baseMessages),
          streamingText: '',
          stopRequested: false,
          chatState: 'idle',
          statusVerb: '',
          activeToolUseId: null,
          activeToolName: null,
          activeTaskToolUseId: null,
          ...NO_ACTIVE_THINKING,
          ...inFlightToolsPatch(sess, NO_IN_FLIGHT_TOOLS),
          providerRetry: null,
        })),
      }
    })
    useTabStore.getState().updateTabStatus(sessionId, 'idle')
    schedulePendingModeExpiry(sessionId)
    void get().reloadHistory(sessionId)
  },

  stopGeneration: (sessionId) => {
    const queuedPermissions = (() => {
      const session = get().sessions[sessionId]
      return session ? permissionQueueOf(session) : []
    })()
    for (const pending of queuedPermissions) {
      wsManager.send(sessionId, {
        type: 'permission_response',
        requestId: pending.requestId,
        allowed: false,
        rule: 'once',
        toolName: pending.toolName,
      })
      rememberSessionId(resolvedPermissionIdsBySession, sessionId, pending.requestId)
    }
    wsManager.send(sessionId, { type: 'stop_generation' })
    const pendingDelta = consumePendingDelta(sessionId)
    continuationPrefixBySession.delete(sessionId)
    rollbackLedgerBySession.delete(sessionId)
    set((s) => {
      const session = s.sessions[sessionId]
      if (!session) return s
      const sealedMessages = sealThinkingForSession(sessionId, session)
      const partialText = session.streamingText + pendingDelta
      const committedMessages = settleInFlightTools(
        sessionId,
        resolveDanglingPlanCards(
          partialText.trim()
            ? appendAssistantTextMessage(sealedMessages, partialText, Date.now(), undefined, echoDedupOptions(sessionId))
            : sealedMessages,
        ),
      )
      return {
        sessions: {
          ...s.sessions,
          [sessionId]: {
            ...session,
            messages: committedMessages,
            streamingText: '',
            chatState: 'idle',
            stopRequested: true,
            planningPhaseStartedAt: null,
            ...settledToolStatePatch(session),
            ...(queuedPermissions.length > 0
              ? {
                  permissionResolutions: withPermissionResolution(
                    session,
                    queuedPermissions.map((p) => p.requestId),
                    'cancelled',
                  ),
                }
              : {}),
            activeThinkingId: null,
            activeThinkingContent: '',
            activeThinkingStartedAt: null,
            activeThinkingLastChunkAt: null,
            activeToolUseId: null,
            activeToolName: null,
            activeTaskToolUseId: null,
            pendingResourceWaits: [],
            providerRetry: null,
          },
        },
      }
    })
    useTabStore.getState().updateTabStatus(sessionId, 'idle')
    schedulePendingModeExpiry(sessionId)
  },

  loadHistory: async (sessionId) => {
    if (workerSessionIds.has(sessionId)) return
    try {
      const {
        uiMessages,
        restoredNotifications,
        lastTodos,
        hasMessagesAfterTaskCompletion,
        restoredSubagentTimelines,
        pendingRewind,
        historyFirstIndex,
        historyHasMore,
      } = await fetchAndMapSessionHistory(sessionId)
      const taggedMessages = applySupersededFromPendingRewind(uiMessages, pendingRewind)
      set((state) => {
        const session = state.sessions[sessionId]
        if (!session) return state
        if (session.historyLoaded === true) return state
        const uiBusy = isSessionUiBusy(session.chatState)
        const absorbed = uiBusy
          ? absorbPendingStreamIntoSession(sessionId, session)
          : {
              messages: commitIdleEphemeralTranscript(sessionId, session),
              streamingText: '',
              activeThinkingId: null as string | null,
              activeThinkingContent: '',
              activeThinkingStartedAt: null as number | null,
              activeThinkingLastChunkAt: null as number | null,
            }
        const mergedRaw = dropHydratedBlockedToolUses(
          sessionId,
          mergeHydratedHistoryWithLiveUi(taggedMessages, absorbed.messages),
        )
        const merged = uiBusy ? mergedRaw : resolveDanglingPlanCards(mergedRaw)
        bumpHistoryGeneration(sessionId)
        return {
          sessions: updateSessionIn(state.sessions, sessionId, (s) => ({
            messages: merged,
            streamingText: uiBusy ? absorbed.streamingText : '',
            activeThinkingId: uiBusy
              ? remapActiveThinkingId(
                  merged,
                  absorbed.activeThinkingId,
                  absorbed.activeThinkingContent,
                )
              : null,
            activeThinkingContent: uiBusy ? absorbed.activeThinkingContent : '',
            activeThinkingStartedAt: uiBusy ? absorbed.activeThinkingStartedAt : null,
            activeThinkingLastChunkAt: uiBusy ? absorbed.activeThinkingLastChunkAt : null,
            agentTaskNotifications: mergeAgentNotifications(
              s.agentTaskNotifications,
              restoredNotifications,
            ),
            subagentTimelines: mergeSubagentTimelineRecords(
              s.subagentTimelines,
              restoredSubagentTimelines,
            ),
            ...(uiBusy && s.inFlightTools
              ? inFlightToolsPatch(s, adoptUnresolvedTools(s.inFlightTools, merged))
              : {}),
            pendingRewind,
            historyLoaded: true,
            historyFirstIndex,
            historyHasMore,
            historyReloadNonce: (s.historyReloadNonce ?? 0) + 1,
          })),
        }
      })
      applyHistoryTodos(sessionId, lastTodos, true)
      if (hasMessagesAfterTaskCompletion) {
        useCLITaskStore.getState().markCompletedAndDismissed(sessionId)
      }
      void useWorkersStore.getState().fetchByParent(sessionId)
      clearHistoryLoadRetry(sessionId)
    } catch {
      scheduleHistoryLoadRetry(sessionId, () => get().loadHistory(sessionId))
    }
  },

  reloadHistory: async (sessionId) => {
    if (workerSessionIds.has(sessionId)) return
    try {
      const {
        uiMessages,
        restoredNotifications,
        lastTodos,
        hasMessagesAfterTaskCompletion,
        restoredSubagentTimelines,
        pendingRewind,
        historyFirstIndex,
        historyHasMore,
      } = await fetchAndMapSessionHistory(sessionId)
      const taggedMessages = applySupersededFromPendingRewind(uiMessages, pendingRewind)

      set((state) => {
        const session = state.sessions[sessionId]
        if (!session) return state
        bumpHistoryGeneration(sessionId)
        return {
          sessions: updateSessionIn(state.sessions, sessionId, (s) => {
            const keepPermission =
              s.chatState === 'permission_pending' && s.pendingPermission != null
            const uiBusy = keepPermission || isSessionUiBusy(s.chatState)
            const absorbed = uiBusy
              ? absorbPendingStreamIntoSession(sessionId, s)
              : {
                  messages: commitIdleEphemeralTranscript(sessionId, s),
                  streamingText: '',
                  activeThinkingId: null as string | null,
                  activeThinkingContent: '',
                  activeThinkingStartedAt: null as number | null,
                  activeThinkingLastChunkAt: null as number | null,
                }
            const localMessages = absorbed.messages
            let overlapStart = -1
            if (!pendingRewind) {
              const hydratedKeys = new Set(
                taggedMessages.map((m) => m.rawId ?? m.id),
              )
              for (let i = 0; i < localMessages.length; i++) {
                const m = localMessages[i]!
                if (hydratedKeys.has(m.rawId ?? m.id)) {
                  overlapStart = i
                  break
                }
              }
            }
            let stitchCut = overlapStart
            while (stitchCut > 0) {
              const prevRow = localMessages[stitchCut - 1]!
              if (rawIndexFromMessageId(prevRow.rawId ?? prevRow.id) !== null) break
              stitchCut--
            }
            let prefix: UIMessage[] = []
            let liveWindow: UIMessage[] = localMessages
            if (stitchCut > 0) {
              prefix = localMessages.slice(0, stitchCut)
              liveWindow = localMessages.slice(stitchCut)
            } else if (overlapStart < 0) {
              let liveTailStart = localMessages.length
              while (liveTailStart > 0) {
                const row = localMessages[liveTailStart - 1]!
                if (rawIndexFromMessageId(row.rawId ?? row.id) !== null) break
                liveTailStart--
              }
              if (pendingRewind) {
                liveWindow = localMessages.slice(liveTailStart)
              } else if (liveTailStart > 0) {
                let maxLocalRaw = -1
                for (let i = 0; i < liveTailStart; i++) {
                  const row = localMessages[i]!
                  const idx = rawIndexFromMessageId(row.rawId ?? row.id)
                  if (idx !== null && idx > maxLocalRaw) maxLocalRaw = idx
                }
                if (
                  maxLocalRaw >= 0 &&
                  typeof historyFirstIndex === 'number' &&
                  maxLocalRaw < historyFirstIndex &&
                  historyFirstIndex - maxLocalRaw <= 1
                ) {
                  prefix = localMessages.slice(0, liveTailStart)
                }
                liveWindow = localMessages.slice(liveTailStart)
              }
            }
            const mergedRaw = dropHydratedBlockedToolUses(
              sessionId,
              mergeHydratedHistoryWithLiveUi(taggedMessages, liveWindow),
            )
            const mergedTail = keepPermission
              ? mergedRaw
              : resolveDanglingPlanCards(mergedRaw)
            const rebuiltMessages =
              prefix.length > 0 ? [...prefix, ...mergedTail] : mergedTail
            const reloadedInFlight =
              uiBusy && s.inFlightTools
                ? adoptUnresolvedTools(s.inFlightTools, rebuiltMessages)
                : NO_IN_FLIGHT_TOOLS
            let prefixStable = rebuiltMessages.length >= s.messages.length
            if (prefixStable) {
              for (let i = 0; i < s.messages.length; i++) {
                if (rebuiltMessages[i]!.id !== s.messages[i]!.id) {
                  prefixStable = false
                  break
                }
              }
            }
            return {
              messages: rebuiltMessages,
              agentTaskNotifications: mergeAgentNotifications(
                s.agentTaskNotifications,
                restoredNotifications,
              ),
              subagentTimelines: mergeSubagentTimelineRecords(
                s.subagentTimelines,
                restoredSubagentTimelines,
              ),
              chatState: keepPermission || uiBusy ? s.chatState : 'idle',
              activeThinkingId: uiBusy
                ? remapActiveThinkingId(
                    rebuiltMessages,
                    absorbed.activeThinkingId,
                    absorbed.activeThinkingContent,
                  )
                : null,
              activeThinkingContent: uiBusy ? absorbed.activeThinkingContent : '',
              activeThinkingStartedAt: uiBusy ? absorbed.activeThinkingStartedAt : null,
              activeThinkingLastChunkAt: uiBusy ? absorbed.activeThinkingLastChunkAt : null,
              activeToolUseId: uiBusy ? s.activeToolUseId : null,
              activeToolName: uiBusy ? s.activeToolName : null,
              streamingText: uiBusy ? absorbed.streamingText : '',
              ...(s.inFlightTools ? { inFlightTools: reloadedInFlight } : {}),
              ...permissionQueuePatch(
                keepPermission ? permissionQueueOf(s) : [],
                s,
                reloadedInFlight,
              ),
              statusVerb: keepPermission || uiBusy ? s.statusVerb : '',
              planningPhaseAction: keepPermission || uiBusy ? s.planningPhaseAction : '',
              planningPhaseDetail: keepPermission || uiBusy ? s.planningPhaseDetail : '',
              pendingRewind,
              historyLoaded: true,
              historyFirstIndex:
                prefix.length > 0 ? s.historyFirstIndex : historyFirstIndex,
              historyHasMore:
                prefix.length > 0 ? s.historyHasMore : historyHasMore,
              historyReloadNonce: prefixStable
                ? s.historyReloadNonce ?? 0
                : (s.historyReloadNonce ?? 0) + 1,
            }
          }),
        }
      })

      applyHistoryTodos(sessionId, lastTodos, false)
      if (hasMessagesAfterTaskCompletion) {
        useCLITaskStore.getState().markCompletedAndDismissed(sessionId)
      }
      void useWorkersStore.getState().fetchByParent(sessionId)
      clearHistoryLoadRetry(sessionId)
    } catch {
      scheduleHistoryLoadRetry(sessionId, () => get().reloadHistory(sessionId))
    }
  },

  capMessageWindow: (sessionId) => {
    {
      const session = get().sessions[sessionId]
      if (!session || session.historyLoadingOlder === true) return
      if (session.messages.length > MAX_IN_MEMORY_MESSAGES) {
        const hasRawIndexEvidence = session.messages.some(
          (m) => rawIndexFromMessageId(m.rawId ?? m.id) !== null,
        )
        if (!hasRawIndexEvidence) {
          if (
            session.historyLoaded === true &&
            session.chatState === 'idle' &&
            !capReloadInFlight.has(sessionId)
          ) {
            capReloadInFlight.add(sessionId)
            void get()
              .reloadHistory(sessionId)
              .finally(() => capReloadInFlight.delete(sessionId))
          }
          return
        }
      }
    }
    set((state) => {
      const session = state.sessions[sessionId]
      if (!session) return state
      if (session.historyLoadingOlder === true) return state
      const len = session.messages.length
      if (len <= MAX_IN_MEMORY_MESSAGES) return state
      const dropCount = len - (MAX_IN_MEMORY_MESSAGES - MESSAGE_TRIM_CHUNK)
      if (dropCount <= 0) return state
      const dropped = session.messages.slice(0, dropCount)
      const unackedHead = dropped.filter(
        (m) => m.type === 'user_text' && m.pending === true && !!m.clientMsgId,
      )
      const droppedToolUseIds = new Set<string>()
      for (const m of dropped) {
        if (m.type === 'tool_use' && m.toolUseId) {
          droppedToolUseIds.add(m.toolUseId)
        }
      }
      const retained =
        droppedToolUseIds.size > 0
          ? session.messages
              .slice(dropCount)
              .filter(
                (m) => !(m.type === 'tool_result' && droppedToolUseIds.has(m.toolUseId)),
              )
          : session.messages.slice(dropCount)
      const trimmed = [...unackedHead, ...retained]
      const prevFirst = session.historyFirstIndex ?? 0
      const minRetainedRawIndex = trimmed.reduce<number | null>((acc, m) => {
        const idx = rawIndexFromMessageId(m.rawId ?? m.id)
        if (idx === null) return acc
        return acc === null ? idx : Math.min(acc, idx)
      }, null)
      const maxDroppedRawIndex = dropped.reduce<number | null>((acc, m) => {
        const idx = rawIndexFromMessageId(m.rawId ?? m.id)
        if (idx === null) return acc
        return acc === null ? idx : Math.max(acc, idx)
      }, null)
      const nextFirst =
        minRetainedRawIndex ??
        (maxDroppedRawIndex !== null ? maxDroppedRawIndex + 1 : prevFirst)
      return {
        sessions: updateSessionIn(state.sessions, sessionId, () => ({
          messages: trimmed,
          historyFirstIndex: Math.max(prevFirst, nextFirst),
          historyHasMore: true,
        })),
      }
    })
  },

  loadOlderHistory: async (sessionId) => {
    const session = get().sessions[sessionId]
    if (!session || session.historyLoadingOlder === true) return
    if (session.historyHasMore !== true) return
    const before = session.historyFirstIndex ?? 0
    if (before <= 0) return
    const generation = historyGenerationBySession.get(sessionId) ?? 0
    set((state) => ({
      sessions: updateSessionIn(state.sessions, sessionId, () => ({
        historyLoadingOlder: true,
      })),
    }))
    try {
      const { messages, firstIndex, hasMore } = await sessionsApi.getMessages(sessionId, {
        limit: HISTORY_PAGE_SIZE,
        before,
      })
      const olderUi = await mapHistoryMessagesToUiMessages(messages)
      for (const m of olderUi) {
        if (m.type === 'user_text' && m.clientMsgId) {
          wsManager.confirmUserMessage(sessionId, m.clientMsgId)
        }
      }
      const olderHasBlockedTools = olderUi.some((m) => m.type === 'plan_mode_blocked')
      rememberHydratedBlockedTools(sessionId, olderUi)
      await waitForScrollQuiet(1200)
      set((state) => {
        const current = state.sessions[sessionId]
        if (!current) return state
        if ((historyGenerationBySession.get(sessionId) ?? 0) !== generation) {
          return {
            sessions: updateSessionIn(state.sessions, sessionId, () => ({
              historyLoadingOlder: false,
            })),
          }
        }
        const knownIds = new Set(current.messages.map((m) => m.id))
        const deliveredSources = new Set(
          current.messages.flatMap((m) =>
            m.type === 'curator_card' && m.sourceToolUseId ? [m.sourceToolUseId] : [],
          ),
        )
        const prepend = olderUi.filter(
          (m) =>
            !knownIds.has(m.id) &&
            !(m.type === 'tool_use' && deliveredSources.has(m.toolUseId)),
        )
        return {
          sessions: updateSessionIn(state.sessions, sessionId, (s) => {
            const stitched =
              prepend.length === 0 ? s.messages : [...prepend, ...s.messages]
            const combined =
              prepend.length > 0 && olderHasBlockedTools
                ? dropHydratedBlockedToolUses(sessionId, stitched)
                : stitched
            const withSuperseded =
              prepend.length > 0 && s.pendingRewind
                ? applySupersededFromPendingRewind(combined, s.pendingRewind)
                : combined
            return {
              messages: withSuperseded,
              historyFirstIndex: firstIndex ?? 0,
              historyHasMore: hasMore === true,
              historyLoadingOlder: false,
            }
          }),
        }
      })
    } catch {
      set((state) => ({
        sessions: updateSessionIn(state.sessions, sessionId, () => ({
          historyLoadingOlder: false,
        })),
      }))
      useUIStore.getState().addToast({
        type: 'error',
        message: t('chat.loadHistoryFailed'),
        duration: 4000,
      })
    }
  },

  queueComposerPrefill: (sessionId, prefill) => {
    set((state) => ({
      sessions: updateSessionIn(state.sessions, sessionId, () => ({
        composerPrefill: {
          text: prefill.text,
          attachments: prefill.attachments,
          hiddenPrompt: prefill.hiddenPrompt,
          skillTag: prefill.skillTag,
          nonce: Date.now(),
        },
      })),
    }))
  },

  setComposerDraft: (sessionId, draft) => {
    set((state) => ({
      sessions: updateSessionIn(state.sessions, sessionId, () => ({
        composerDraft: {
          text: draft.text,
          attachments: draft.attachments,
          slashMenuOpen: draft.slashMenuOpen,
        },
      })),
    }))
  },

  clearComposerDraft: (sessionId) => {
    set((state) => ({
      sessions: updateSessionIn(state.sessions, sessionId, () => ({
        composerDraft: undefined,
      })),
    }))
  },

  clearMessages: (sessionId) => {
    resetLiveToolCalls(sessionId)
    rollbackLedgerBySession.delete(sessionId)
    pendingPlanUpdatesBySession.delete(sessionId)
    useLiveToolOutputStore.getState().clearSession(sessionId)
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, (sess) => ({
        messages: [],
        streamingText: '',
        chatState: 'idle',
        ...inFlightToolsPatch(sess, NO_IN_FLIGHT_TOOLS),
      })),
    }))
  },

  restoreRewind: async (sessionId) => {
    const session = get().sessions[sessionId]
    const rewindId = session?.pendingRewind?.rewindId
    if (!rewindId) return
    try {
      await sessionsApi.restoreRewind(sessionId, rewindId)
    } catch (err) {

      set((s) => ({
        sessions: updateSessionIn(s.sessions, sessionId, (sess) => ({
          messages: [
            ...sess.messages,
            {
              id: nextId(),
              type: 'error',
              message: err instanceof Error ? err.message : String(err),
              code: 'REWIND_RESTORE_FAILED',
              timestamp: Date.now(),
            },
          ],
        })),
      }))
      return
    }
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, (sess) => ({
        pendingRewind: null,

        pendingEdits: [],
        keptEdits: [],

        subagentTimelines: {},
        activeTaskToolUseId: null,
        messages: sess.messages.map((m) =>
          m.superseded ? ({ ...(m as UIMessage), superseded: undefined } as UIMessage) : m,
        ),
      })),
    }))
  },

  confirmSendAfterRewind: async (sessionId) => {
    const session = get().sessions[sessionId]
    const pending = session?.pendingSendAfterRewind
    const rewindId = session?.pendingRewind?.rewindId
    if (!pending) return
    if (rewindId) {
      try {
        await sessionsApi.commitRewind(sessionId, rewindId)
      } catch (err) {
        set((s) => ({
          sessions: updateSessionIn(s.sessions, sessionId, (sess) => ({
            pendingSendAfterRewind: null,
            messages: [
              ...sess.messages,
              {
                id: nextId(),
                type: 'error',
                message: err instanceof Error ? err.message : String(err),
                code: 'REWIND_COMMIT_FAILED',
                timestamp: Date.now(),
              },
            ],
          })),
        }))
        return
      }
    }

    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, (sess) => ({
        pendingRewind: null,
        pendingSendAfterRewind: null,
        pendingEdits: [],
        keptEdits: [],
        subagentTimelines: {},
        activeTaskToolUseId: null,
        messages: sess.messages.filter((m) => !m.superseded),
      })),
    }))
    get().sendMessage(sessionId, pending.content, pending.attachments, pending.options)
  },

  cancelSendAfterRewind: (sessionId) => {
    const pending = get().sessions[sessionId]?.pendingSendAfterRewind
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, () => ({
        pendingSendAfterRewind: null,
      })),
    }))
    if (pending && (pending.content.trim() || (pending.attachments?.length ?? 0) > 0)) {
      const attachments = (pending.attachments ?? []).map((a) => ({
        type: a.type,
        name: a.name || a.path || a.mimeType || a.type,
        ...(a.path ? { path: a.path } : {}),
        data: a.data,
        mimeType: a.mimeType,
      }))
      get().queueComposerPrefill(sessionId, {
        text: pending.options?.displayContent?.trim() || pending.content,
        hiddenPrompt: pending.options?.hiddenPrompt,
        skillTag: pending.options?.skillTag,
        ...(attachments.length > 0 ? { attachments } : {}),
      })
    }
  },

  requestModeSwitch: (sessionId, planPath) => {
    set((s) => {
      const session = s.sessions[sessionId]
      if (!session) return s
      const messages: UIMessage[] = [
        ...session.messages,
        {
          id: nextId(),
          type: 'mode_switch_card',
          timestamp: Date.now(),
          planPath,
          targetMode: 'agent',
          status: 'pending',
          handoffKind: 'plan',
        },
      ]
      return {
        sessions: updateSessionIn(s.sessions, sessionId, () => ({ messages })),
      }
    })
  },

  requestCuratorModeSwitch: (sessionId, implBlueprintPath, _meta) => {
    if (!implBlueprintPath.trim()) return
    set((s) => {
      const session = s.sessions[sessionId]
      if (!session) return s
      const messages: UIMessage[] = [
        ...session.messages,
        {
          id: nextId(),
          type: 'mode_switch_card',
          timestamp: Date.now(),
          planPath: implBlueprintPath,
          targetMode: 'agent',
          status: 'pending',
          handoffKind: 'curator',
        },
      ]
      return {
        sessions: updateSessionIn(s.sessions, sessionId, () => ({ messages })),
      }
    })
  },

  confirmModeSwitch: (sessionId, messageId) => {
    const state = get()
    const session = state.sessions[sessionId]
    if (!session) return
    const card = session.messages.find(
      (m) => m.id === messageId && m.type === 'mode_switch_card',
    ) as Extract<UIMessage, { type: 'mode_switch_card' }> | undefined
    if (!card || card.status !== 'pending' || card.superseded) return
    if (!ensureSessionReachable(sessionId)) return

    const isCurator = card.handoffKind === 'curator'

    wsManager.send(sessionId, {
      type: 'start_plan_execution',
      planPath: card.planPath,
      ...(isCurator ? { kind: 'curator' as const } : {}),
    })
    rollbackLedgerBySession.delete(sessionId)
    pendingPlanStartsBySession.set(sessionId, {
      planPath: card.planPath,
      kind: isCurator ? 'curator' : 'plan',
      switchMessageId: messageId,
    })

    set((s) => {
      const sess = s.sessions[sessionId]
      if (!sess) return s
      const planPath = card.planPath
      const messages: UIMessage[] = sess.messages.map((m) => {
        if (m.id === messageId && m.type === 'mode_switch_card') {
          return { ...m, status: 'switched', awaitingStart: true }
        }
        if (!isCurator && m.type === 'plan_card' && m.planPath === planPath) {
          return { ...m, pendingHydration: true }
        }
        if (
          isCurator &&
          m.type === 'curator_card' &&
          (m.implBlueprintPath === planPath || m.finalMdPath === planPath)
        ) {
          return { ...m, pendingHydration: true }
        }
        return m
      })
      return {
        sessions: updateSessionIn(s.sessions, sessionId, () => ({
          messages,
          chatState: 'thinking',
          planningPhaseStartedAt: Date.now(),
        })),
      }
    })
  },

  dismissModeSwitch: (sessionId, messageId) => {
    set((s) => {
      const sess = s.sessions[sessionId]
      if (!sess) return s
      const messages: UIMessage[] = sess.messages.map((m) =>
        m.id === messageId && m.type === 'mode_switch_card'
          ? { ...m, status: 'dismissed' }
          : m,
      )
      return {
        sessions: updateSessionIn(s.sessions, sessionId, () => ({ messages })),
      }
    })
  },

  clearPendingEdits: (sessionId) => {
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, (sc) => ({
        pendingEdits: [],
        keptEdits: mergeKeptEdits(sc.keptEdits, sc.pendingEdits),
      })),
    }))
  },

  clearKeptEdits: (sessionId) => {
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, () => ({ keptEdits: [] })),
    }))
  },

  resumePlanExecution: (sessionId, planPath) => {
    if (!sessionId || !planPath) return
    if (!ensureSessionReachable(sessionId)) return

    wsManager.send(sessionId, {
      type: 'start_plan_execution',
      planPath,
      resume: true,
    })
    rollbackLedgerBySession.delete(sessionId)
    pendingPlanStartsBySession.set(sessionId, { planPath, kind: 'plan', switchMessageId: null })
    set((s) => {
      const sess = s.sessions[sessionId]
      if (!sess) {
        return {
          sessions: updateSessionIn(s.sessions, sessionId, () => ({
            chatState: 'thinking',
            planningPhaseStartedAt: Date.now(),
          })),
        }
      }
      const messages: UIMessage[] = sess.messages.map((m) => {
        if (m.type === 'plan_card' && m.planPath === planPath) {
          return { ...m, pendingHydration: true }
        }
        return m
      })
      return {
        sessions: updateSessionIn(s.sessions, sessionId, () => ({
          messages,
          chatState: 'thinking',
          planningPhaseStartedAt: Date.now(),
        })),
      }
    })
  },

  applyPlanCardDocument: (sessionId, messageId, markdown) => {
    const parsed = parsePlanMarkdown(markdown)
    set((s) => {
      const session = s.sessions[sessionId]
      if (!session) return s
      let found = false
      const messages = session.messages.map((m) => {
        if (m.type !== 'plan_card' || m.id !== messageId) return m
        found = true
        const prevById = new Map(m.todos.map((todo) => [todo.id, todo]))
        return {
          ...m,
          markdown,
          title: parsed.title || parsed.name || m.title,
          overview: parsed.overview,
          todos: parsed.todos.map((todo) => {
            const prev = prevById.get(todo.id)
            const notes = prev?.notes
            return {
              id: todo.id,
              content: todo.content,
              status: todo.status,
              ...(notes !== undefined && notes !== null ? { notes } : {}),
            }
          }),
        }
      })
      if (!found) return s
      return {
        sessions: updateSessionIn(s.sessions, sessionId, () => ({ messages })),
      }
    })
  },

  resumeCuratorExecution: (sessionId, implBlueprintPath) => {
    if (!sessionId || !implBlueprintPath) return
    if (!ensureSessionReachable(sessionId)) return

    wsManager.send(sessionId, {
      type: 'start_plan_execution',
      planPath: implBlueprintPath,
      resume: true,
      kind: 'curator',
    })
    rollbackLedgerBySession.delete(sessionId)
    pendingPlanStartsBySession.set(sessionId, {
      planPath: implBlueprintPath,
      kind: 'curator',
      switchMessageId: null,
    })
    set((s) => {
      const sess = s.sessions[sessionId]
      if (!sess) {
        return {
          sessions: updateSessionIn(s.sessions, sessionId, () => ({
            chatState: 'thinking',
            planningPhaseStartedAt: Date.now(),
          })),
        }
      }
      const messages: UIMessage[] = sess.messages.map((m) => {
        if (
          m.type === 'curator_card' &&
          (m.implBlueprintPath === implBlueprintPath || m.finalMdPath === implBlueprintPath)
        ) {
          return { ...m, pendingHydration: true }
        }
        return m
      })
      return {
        sessions: updateSessionIn(s.sessions, sessionId, () => ({
          messages,
          chatState: 'thinking',
          planningPhaseStartedAt: Date.now(),
        })),
      }
    })
  },

  continueCuratorWriting: (sessionId, slug) => {
    if (!sessionId) return
    const target =
      slug?.trim() || latestCuratorSlug(get().sessions[sessionId]?.messages ?? [])
    const display = t('curator.continueWritingPrompt') || 'Continue writing the document'
    get().sendMessage(sessionId, buildCuratorContinuationPrompt(target), undefined, {
      displayContent: display,
    })
  },

  undoAllPendingEdits: async (sessionId) => {
    const sess = get().sessions[sessionId]
    if (!sess) return
    const batchIds = Array.from(
      new Set(sess.pendingEdits.flatMap((e) => e.editBatchIds).filter(Boolean)),
    )
    if (batchIds.length === 0) {

      set((s) => ({
        sessions: updateSessionIn(s.sessions, sessionId, () => ({ pendingEdits: [] })),
      }))
      return
    }
    await sessionsApi.revertBatches(sessionId, batchIds)
    const revertedSet = new Set(batchIds)
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, (sc) => ({
        pendingEdits: [],
        keptEdits: sc.keptEdits.filter(
          (e) => !e.editBatchIds.some((id) => revertedSet.has(id)),
        ),
      })),
    }))
  },

  revertToTurnCheckpoint: async (sessionId, suffixBatchIds) => {
    const sess = get().sessions[sessionId]
    if (!sess) return
    const batchIds = Array.from(new Set(suffixBatchIds.filter(Boolean)))
    if (batchIds.length === 0) return
    await sessionsApi.revertBatches(sessionId, batchIds)
    const revertedSet = new Set(batchIds)
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, (sc) => ({
        messages: sc.messages.map((m) =>
          m.type === 'file_edit' && m.editBatchId && revertedSet.has(m.editBatchId)
            ? { ...m, reverted: true }
            : m,
        ),
        pendingEdits: sc.pendingEdits.filter(
          (e) => !e.editBatchIds.some((id) => revertedSet.has(id)),
        ),
        keptEdits: sc.keptEdits.filter(
          (e) => !e.editBatchIds.some((id) => revertedSet.has(id)),
        ),
      })),
    }))
  },

  undoToolEdits: async (sessionId, toolUseId) => {
    const sess = get().sessions[sessionId]
    if (!sess || !toolUseId) return
    const batchIds = Array.from(
      new Set(
        sess.messages.flatMap((m) =>
          m.type === 'file_edit' && m.toolUseId === toolUseId && m.editBatchId && !m.reverted
            ? [m.editBatchId]
            : [],
        ),
      ),
    )
    if (batchIds.length === 0) return
    const res = await sessionsApi.revertBatches(sessionId, batchIds)
    const failed = new Set(res.failedBatchIds ?? [])
    const revertedSet = new Set(batchIds.filter((id) => !failed.has(id)))
    if (revertedSet.size > 0) {
      set((s) => ({
        sessions: updateSessionIn(s.sessions, sessionId, (sc) => ({
          messages: sc.messages.map((m) =>
            m.type === 'file_edit' && m.editBatchId && revertedSet.has(m.editBatchId)
              ? { ...m, reverted: true }
              : m,
          ),
          pendingEdits: sc.pendingEdits.filter(
            (e) => !e.editBatchIds.some((id) => revertedSet.has(id)),
          ),
          keptEdits: sc.keptEdits.filter(
            (e) => !e.editBatchIds.some((id) => revertedSet.has(id)),
          ),
        })),
      }))
      void import('./reviewPanelStore').then((m) => {
        m.useReviewPanelStore.getState().notifyFileEdit(sessionId)
      })
    }
    if (failed.size > 0) {
      throw new Error(t('checkpoint.undoToolPartial', { count: failed.size }))
    }
  },

  undoPendingEditFile: async (sessionId, path) => {
    const sess = get().sessions[sessionId]
    if (!sess) return
    const target = sess.pendingEdits.find((e) => e.path === path)
    if (!target) return
    const revertedBatchIds = new Set(target.editBatchIds.filter(Boolean))
    if (revertedBatchIds.size > 0) {
      await sessionsApi.revertBatches(sessionId, Array.from(revertedBatchIds))
    }
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, (sc) => ({
        pendingEdits: sc.pendingEdits.filter((e) => {
          if (e.path === path) return false
          if (revertedBatchIds.size === 0) return true
          return !e.editBatchIds.some((id) => revertedBatchIds.has(id))
        }),
        keptEdits:
          revertedBatchIds.size === 0
            ? sc.keptEdits
            : sc.keptEdits.filter(
                (e) => !e.editBatchIds.some((id) => revertedBatchIds.has(id)),
              ),
      })),
    }))
  },

  keepPendingEditFile: (sessionId, path) => {
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, (sc) => {
        const target = sc.pendingEdits.find((e) => e.path === path)
        return {
          pendingEdits: sc.pendingEdits.filter((e) => e.path !== path),
          ...(target ? { keptEdits: mergeKeptEdits(sc.keptEdits, [target]) } : {}),
        }
      }),
    }))
  },

  resetDebugPiiStats: (sessionId) => {
    if (!sessionId) return
    set((s) => ({
      sessions: updateSessionIn(s.sessions, sessionId, () => ({
        debugPiiStats: { total: 0, counts: {}, lastEventAt: null },
      })),
    }))
  },

  handleServerMessage: (sessionId, msg) => {
    const update = (updater: (session: PerSessionState) => Partial<PerSessionState>) => {
      set((s) => ({ sessions: updateSessionIn(s.sessions, sessionId, updater) }))
    }
    const acceptPendingPlanStart = () => {
      const pending = pendingPlanStartsBySession.get(sessionId)
      if (!pending) return
      pendingPlanStartsBySession.delete(sessionId)
      const switchId = pending.switchMessageId
      if (!switchId) return
      update((s) => ({
        messages: s.messages.map((m) =>
          m.id === switchId && m.type === 'mode_switch_card' && m.awaitingStart
            ? { ...m, awaitingStart: false }
            : m,
        ),
      }))
    }

    {
      const frameTurnSeq = (msg as { turnSeq?: unknown }).turnSeq
      if (typeof frameTurnSeq === 'number' && Number.isFinite(frameTurnSeq)) {
        const active = activeTurnSeqBySession.get(sessionId) ?? 0
        if (frameTurnSeq > active) {
          activeTurnSeqBySession.set(sessionId, frameTurnSeq)
        } else if (frameTurnSeq < active) {
          if (
            msg.type === 'tool_use_complete' ||
            msg.type === 'tool_result' ||
            msg.type === 'content_delta' ||
            msg.type === 'content_start' ||
            msg.type === 'message_complete'
          ) {
            dirtyMidTurnSessions.add(sessionId)
          }
          return
        }
        trackLedgerTurn(sessionId, frameTurnSeq)
      }
    }

    if (msg.replayTruncated === true) {
      reloadOnTurnEndSessions.add(sessionId)
    }

    const turnWasStopped = get().sessions[sessionId]?.stopRequested === true

    {
      const guardSession = get().sessions[sessionId]
      if (guardSession?.stopRequested) {
        const isStatusIdle = msg.type === 'status' && msg.state === 'idle'
        const isTurnEnd =
          isStatusIdle || msg.type === 'message_complete' || msg.type === 'error'
        const passThrough =
          isTurnEnd ||
          msg.type === 'connected' ||
          msg.type === 'pong' ||
          msg.type === 'session_title_updated' ||
          msg.type === 'session_history_changed' ||
          msg.type === 'task_update' ||
          msg.type === 'lsp_diagnostics' ||
          msg.type === 'permission_request' ||
          msg.type === 'permission_resolved' ||
          msg.type === 'approval_rules_updated' ||
          msg.type === 'system_notification' ||
          msg.type === 'tool_use_complete' ||
          msg.type === 'tool_result' ||
          msg.type === 'worker_spawned' ||
          msg.type === 'worker_status' ||
          msg.type === 'worker_progress' ||
          msg.type === 'worker_completed' ||
          msg.type === 'worker_stopped' ||
          msg.type === 'parent_resumed'
        if (!passThrough) {
          return
        }
        if (isStatusIdle || msg.type === 'message_complete' || msg.type === 'error') {
          set((s) => ({
            sessions: updateSessionIn(s.sessions, sessionId, () => ({
              stopRequested: false,
            })),
          }))
          setTimeout(() => {
            const st = get().sessions[sessionId]
            if (!st) return
            const busy =
              st.chatState === 'streaming' ||
              st.chatState === 'thinking' ||
              st.chatState === 'tool_executing' ||
              st.chatState === 'permission_pending'
            if (busy) return
            void get().reloadHistory(sessionId)
          }, 150)
        }
      }
    }

    switch (msg.type) {
      case 'connected':

        activeTurnSeqBySession.delete(sessionId)
        void hydrateCumulativeTokensFromUsage(sessionId)
        set((s) => {
          const session = s.sessions[sessionId]
          if (!session) return s
          const cleaned = stripNoModelErrorMessages(session.messages)
          if (cleaned === session.messages && session.connectionState === 'connected') {
            return s
          }
          return {
            sessions: {
              ...s.sessions,
              [sessionId]: {
                ...session,
                messages: cleaned,
                connectionState: 'connected',
              },
            },
          }
        })
        break

      case 'status':
        if (msg.state === 'idle') {
          continuationPrefixBySession.delete(sessionId)
        } else {
          acceptPendingPlanStart()
        }
        update((session) => {
          const pendingText = `${session.streamingText}${consumePendingDelta(sessionId)}`
          const hasPendingStreamText = pendingText.trim().length > 0

          const preserveStreamingTurn = hasPendingStreamText && msg.state !== 'idle'
          const shouldFlush = hasPendingStreamText && msg.state === 'idle'
          const keepPending = msg.state === 'idle' && !!session.pendingPermission
          const turnSettled = msg.state === 'idle' && !session.pendingPermission
          const runResumed = session.chatState === 'idle' && msg.state !== 'idle'
          const sealedMessages =
            msg.state === 'idle'
              ? sealThinkingForSession(sessionId, session)
              : session.messages
          const baseMessages = turnSettled
            ? settleInFlightTools(sessionId, resolveDanglingPlanCards(sealedMessages))
            : sealedMessages
          return {
            chatState: preserveStreamingTurn
              ? 'streaming'
              : keepPending
                ? 'permission_pending'
                : msg.state,
            ...(msg.verb && msg.verb !== 'Thinking' ? { statusVerb: msg.verb } : {}),
            ...(msg.tokens ? { tokenUsage: { ...session.tokenUsage, output_tokens: msg.tokens } } : {}),
            ...(runResumed ? { planningPhaseStartedAt: Date.now() } : {}),
            ...(turnSettled
              ? inFlightToolsPatch(session, NO_IN_FLIGHT_TOOLS)
              : runResumed && session.inFlightTools
                ? inFlightToolsPatch(
                    session,
                    adoptUnresolvedTools(session.inFlightTools, session.messages),
                  )
                : {}),
            ...(session.providerRetry !== null && statusEndsProviderRetry(msg.state, msg.verb)
              ? { providerRetry: null }
              : {}),
            ...(msg.state === 'idle' ? {
              ...NO_ACTIVE_THINKING,
              statusVerb: '',
              planningPhaseAction: '',
              planningPhaseDetail: '',
              planningPhaseStartedAt: null,
            } : {
              planningPhaseAction: resolvePlanningPhaseAction(
                msg.verb,
                session.planningPhaseAction,
              ),
              planningPhaseDetail:
                typeof msg.detail === 'string' && msg.detail.length > 0
                  ? msg.detail
                  : session.planningPhaseDetail,
            }),
            ...(shouldFlush ? {
              messages: appendAssistantTextMessage(baseMessages, pendingText, Date.now(), undefined, echoDedupOptions(sessionId)),
              streamingText: '',
            } : msg.state === 'idle' && baseMessages !== session.messages ? {
              messages: baseMessages,
              ...(pendingText !== session.streamingText ? { streamingText: pendingText } : {}),
            } : pendingText !== session.streamingText ? { streamingText: pendingText } : {}),
          }
        })
        if (msg.state === 'idle') {
          schedulePendingModeExpiry(sessionId)
          syncTasksAfterTurnEnd(sessionId, turnWasStopped)
          const dirtyTurn = dirtyMidTurnSessions.delete(sessionId)
          const truncatedReplay = reloadOnTurnEndSessions.delete(sessionId)
          if (dirtyTurn || truncatedReplay) {
            void get().reloadHistory(sessionId)
          }
        }

        {
          const sAfterStatus = get().sessions[sessionId]
          const tabIsIdle = msg.state === 'idle' && !sAfterStatus?.pendingPermission
          useTabStore.getState().updateTabStatus(sessionId, tabIsIdle ? 'idle' : 'running')
        }
        break

      case 'content_start': {
        const session = get().sessions[sessionId]
        if (!session) break
        const pendingText = `${session.streamingText}${consumePendingDelta(sessionId)}`
        const flushText = msg.blockType !== 'text' && pendingText.trim().length > 0
        if (msg.blockType === 'text') {
          update((s) => ({
            messages: sealThinkingForSession(sessionId, s),
            ...(pendingText !== s.streamingText ? { streamingText: pendingText } : {}),
            chatState: 'streaming',
            ...NO_ACTIVE_THINKING,
            providerRetry: null,
            planningPhaseAction: '',
            planningPhaseDetail: '',
          }))
          noteThinkingAbsorbed(sessionId)
        } else if (msg.blockType === 'tool_use') {
          continuationPrefixBySession.delete(sessionId)
          const startToolName = msg.toolName ?? ''
          const startToolUseId = msg.toolUseId ?? ''
          const knownStart =
            !!startToolUseId &&
            ((planModeBlockedToolUseIdsBySession.get(sessionId)?.has(startToolUseId) ?? false) ||
              (completedToolUseIdsBySession.get(sessionId)?.has(startToolUseId) ?? false) ||
              currentTurnHasToolUse(session.messages, startToolUseId))
          const live =
            startToolName && startToolUseId && !knownStart && isLiveCardTool(startToolName)
              ? liveCallForContentStart(sessionId, startToolUseId, startToolName)
              : null
          update((s) => {
            const flushed = flushText
              ? appendAssistantTextMessage(s.messages, pendingText, Date.now(), undefined, echoDedupOptions(sessionId))
              : s.messages
            noteAssistantTextFlush(sessionId, s.messages, flushed)
            return {
              messages: sealThinkingForSession(sessionId, { ...s, messages: flushed }),
              ...(flushText ? { streamingText: '' } : {}),
              activeToolUseId: msg.toolUseId ?? null,
              activeToolName: msg.toolName ?? null,
              chatState: 'tool_executing',
              ...NO_ACTIVE_THINKING,
              providerRetry: null,
              planningPhaseAction: '',
              planningPhaseDetail: '',
            }
          })
          if (live) {
            if (live.created || !live.call.messageId) {
              insertLiveToolCard(sessionId, live.call, msg.parentToolUseId)
            } else if (live.call.dirty) {
              flushLiveToolCalls(sessionId)
            }
          }

          if (msg.toolName && isBrowserFamilyTool(msg.toolName)) {
            void useBrowserPanelStore.getState().openForTool(sessionId, {
              source: 'tool',
              url: null,
              presentOnly: true,
            })
          }
        } else if (flushText) {
          continuationPrefixBySession.delete(sessionId)
          update((s) => ({
            messages: appendAssistantTextMessage(s.messages, pendingText, Date.now(), undefined, echoDedupOptions(sessionId)),
            streamingText: '',
          }))
        }
        break
      }

      case 'content_delta':
        if (msg.text !== undefined) {
          clearProviderRetryBanner(sessionId)
          lastStreamActivityAtBySession.set(sessionId, Date.now())
          const prev = pendingDeltaBySession.get(sessionId) ?? ''
          const next = prev + msg.text
          pendingDeltaBySession.set(sessionId, next)
          if (!pendingDeltaFirstAt.has(sessionId)) {
            pendingDeltaFirstAt.set(sessionId, nowMs())
          }
          const firstAt = pendingDeltaFirstAt.get(sessionId) ?? nowMs()
          const elapsed = nowMs() - firstAt

          const flushDelta = () => {
            const pendingHandle = flushTimerBySession.get(sessionId)
            if (pendingHandle) {
              cancelScheduledFlush(pendingHandle)
              flushTimerBySession.delete(sessionId)
            }
            deferredDeltaFlush.delete(sessionId)
            if (isWindowBusy()) {
              const busyNow = Date.now()
              const lastAt = lastBusyFlushAtBySession.get(sessionId) ?? 0
              const sinceLast = busyNow - lastAt
              if (sinceLast < BUSY_FLUSH_MAX_DEFER_MS) {
                deferredDeltaFlush.set(sessionId, flushDelta)
                ensureBusyIdleFlush()
                if (!flushTimerBySession.has(sessionId)) {
                  const id = setTimeout(
                    () => {
                      flushTimerBySession.delete(sessionId)
                      deferredDeltaFlush.delete(sessionId)
                      flushDelta()
                    },
                    Math.max(16, BUSY_FLUSH_MAX_DEFER_MS - sinceLast),
                  ) as unknown as number
                  flushTimerBySession.set(sessionId, { kind: 'timeout', id })
                }
                return
              }
              lastBusyFlushAtBySession.set(sessionId, busyNow)
            }
            const text = pendingDeltaBySession.get(sessionId) ?? ''
            pendingDeltaBySession.delete(sessionId)
            pendingDeltaFirstAt.delete(sessionId)
            if (text) {
              update((s) => ({ streamingText: s.streamingText + text }))
            }
          }

          if (next.length >= FLUSH_HIGH_WATER_CHARS || elapsed >= FLUSH_HIGH_WATER_MS) {
            const existing = flushTimerBySession.get(sessionId)
            if (existing !== undefined) {
              cancelScheduledFlush(existing)
              flushTimerBySession.delete(sessionId)
            }
            flushDelta()
          } else if (!flushTimerBySession.has(sessionId)) {
            const id = scheduleRafCallback(flushDelta)
            flushTimerBySession.set(sessionId, id)
          }
        }
        break

      case 'content_checkpoint': {
        let checkpointText = ''
        update((s) => {
          const pendingText = `${s.streamingText}${consumePendingDelta(sessionId)}`
          checkpointText = pendingText.trim() ? pendingText : ''
          if (checkpointText) {
            continuationPrefixBySession.set(sessionId, pendingText)
          } else {
            continuationPrefixBySession.delete(sessionId)
          }
          return pendingText !== s.streamingText ? { streamingText: pendingText } : {}
        })
        checkpointRollbackLedger(sessionId, checkpointText)
        break
      }

      case 'content_reset': {
        consumePendingDelta(sessionId)
        const restoredText =
          continuationPrefixBySession.get(sessionId) ??
          rollbackLedgerBySession.get(sessionId)?.draftText ??
          ''
        update((s) => {
          const patch = mergePendingThinkingIntoActive(s, sessionId)
          const droppedToolUseIds: string[] = []
          const withoutLiveCards = discardLiveToolCards(
            sessionId,
            s.messages,
            false,
            droppedToolUseIds,
          )
          return {
            ...(withoutLiveCards !== s.messages ? { messages: withoutLiveCards } : {}),
            ...inFlightToolsPatch(s, withoutToolsInFlight(inFlightToolsOf(s), droppedToolUseIds)),
            streamingText: restoredText,
            planningPhaseStartedAt: Date.now(),
            activeThinkingId: patch.activeThinkingId,
            activeThinkingContent: patch.activeThinkingId
              ? patch.activeThinkingContent
              : '',
            activeThinkingStartedAt: patch.activeThinkingStartedAt,
            activeThinkingLastChunkAt: patch.activeThinkingLastChunkAt,
          }
        })
        break
      }

      case 'thinking':
        if (msg.text !== undefined) {
          clearProviderRetryBanner(sessionId)
          lastStreamActivityAtBySession.set(sessionId, Date.now())
          const prev = pendingThinkingBySession.get(sessionId) ?? ''
          const next = prev + msg.text
          pendingThinkingBySession.set(sessionId, next)
          if (!pendingThinkingFirstAt.has(sessionId)) {
            pendingThinkingFirstAt.set(sessionId, nowMs())
          }
          const firstAt = pendingThinkingFirstAt.get(sessionId) ?? nowMs()
          const elapsed = nowMs() - firstAt

          const flushThinking = () => {
            const pendingHandle = thinkingFlushTimerBySession.get(sessionId)
            if (pendingHandle) {
              cancelScheduledFlush(pendingHandle)
              thinkingFlushTimerBySession.delete(sessionId)
            }
            deferredThinkingFlush.delete(sessionId)
            if (isWindowBusy()) {
              const busyNow = Date.now()
              const lastAt = lastBusyFlushAtBySession.get(sessionId) ?? 0
              const sinceLast = busyNow - lastAt
              if (sinceLast < BUSY_FLUSH_MAX_DEFER_MS) {
                deferredThinkingFlush.set(sessionId, flushThinking)
                ensureBusyIdleFlush()
                if (!thinkingFlushTimerBySession.has(sessionId)) {
                  const id = setTimeout(
                    () => {
                      thinkingFlushTimerBySession.delete(sessionId)
                      deferredThinkingFlush.delete(sessionId)
                      flushThinking()
                    },
                    Math.max(16, BUSY_FLUSH_MAX_DEFER_MS - sinceLast),
                  ) as unknown as number
                  thinkingFlushTimerBySession.set(sessionId, { kind: 'timeout', id })
                }
                return
              }
              lastBusyFlushAtBySession.set(sessionId, busyNow)
            }
            const buffered = pendingThinkingBySession.get(sessionId) ?? ''
            pendingThinkingBySession.delete(sessionId)
            pendingThinkingFirstAt.delete(sessionId)
            if (!buffered.trim()) return
            const THINKING_IDLE_THRESHOLD_MS = 5000
            const keepDraftOpen = continuationPrefixBySession.has(sessionId)
            update((s) => {
              const pendingText = `${s.streamingText}${consumePendingDelta(sessionId)}`
              const commitDraft = pendingText.trim().length > 0 && !keepDraftOpen
              const baseMessages = commitDraft
                ? appendAssistantTextMessage(s.messages, pendingText, Date.now(), undefined, echoDedupOptions(sessionId))
                : s.messages
              noteAssistantTextFlush(sessionId, s.messages, baseMessages)
              const hasActive = Boolean(s.activeThinkingId)
              const id = hasActive ? (s.activeThinkingId as string) : nextId()
              if (!hasActive) noteThinkingCreated(sessionId, id)
              const now = Date.now()
              let startedAt: number
              if (!hasActive) {
                startedAt = now
              } else {
                const prevStart = s.activeThinkingStartedAt ?? now
                const lastChunkAt = s.activeThinkingLastChunkAt ?? prevStart
                const realGap = now - lastChunkAt
                if (realGap > THINKING_IDLE_THRESHOLD_MS) {
                  startedAt = prevStart + (realGap - THINKING_IDLE_THRESHOLD_MS)
                } else {
                  startedAt = prevStart
                }
              }
              const prevContent = hasActive ? s.activeThinkingContent : ''
              const nextContent = prevContent + buffered
              const hasThinkingRow =
                hasActive &&
                baseMessages.some((m) => m.id === id && m.type === 'thinking')
              return {
                messages: hasThinkingRow
                  ? baseMessages
                  : commitActiveThinking(baseMessages, id, nextContent, startedAt, false),
                chatState: 'thinking',
                activeThinkingId: id,
                activeThinkingContent: nextContent,
                activeThinkingStartedAt: startedAt,
                activeThinkingLastChunkAt: now,
                planningPhaseAction: '',
                planningPhaseDetail: '',
                ...(commitDraft
                  ? { streamingText: '' }
                  : pendingText !== s.streamingText
                    ? { streamingText: pendingText }
                    : {}),
              }
            })
          }

          if (next.length >= FLUSH_HIGH_WATER_CHARS || elapsed >= FLUSH_HIGH_WATER_MS) {
            const existing = thinkingFlushTimerBySession.get(sessionId)
            if (existing !== undefined) {
              cancelScheduledFlush(existing)
              thinkingFlushTimerBySession.delete(sessionId)
            }
            flushThinking()
          } else if (!thinkingFlushTimerBySession.has(sessionId)) {
            const id = scheduleRafCallback(flushThinking)
            thinkingFlushTimerBySession.set(sessionId, id)
          }
        }
        break

      case 'tool_use_args_delta': {
        const toolName = typeof msg.toolName === 'string' ? msg.toolName : ''
        const callIndex = typeof msg.callIndex === 'number' ? msg.callIndex : 0
        const deltaToolUseId =
          typeof msg.toolUseId === 'string' && msg.toolUseId ? msg.toolUseId : undefined
        if (!toolName || !isLiveCardTool(toolName)) break
        if (msg.replayTruncated === true) break
        if (
          deltaToolUseId &&
          ((planModeBlockedToolUseIdsBySession.get(sessionId)?.has(deltaToolUseId) ?? false) ||
            (completedToolUseIdsBySession.get(sessionId)?.has(deltaToolUseId) ?? false))
        ) {
          break
        }
        clearProviderRetryBanner(sessionId)
        lastStreamActivityAtBySession.set(sessionId, Date.now())
        const { call, created } = liveCallForDelta(sessionId, toolName, callIndex, deltaToolUseId)
        const changed = applyLiveToolArgsDelta(call, msg)
        if (created || !call.messageId) {
          insertLiveToolCard(sessionId, call)
          break
        }
        if (changed) call.dirty = true
        if (call.dirty) scheduleLiveToolFlush(sessionId)
        break
      }

      case 'tool_use_complete': {
        clearProviderRetryBanner(sessionId)
        const session = get().sessions[sessionId]
        const toolName = msg.toolName || session?.activeToolName || 'unknown'
        const toolUseId = msg.toolUseId || session?.activeToolUseId || ''
        const replayTruncated = msg.replayTruncated === true
        const live = takeLiveToolCall(sessionId, toolUseId, toolName)
        const input = replayTruncated ? fullerToolInput(msg.input, live?.args) : msg.input
        const modeFields = toolModeFields(msg.codingMode, msg.codingModeAuto, msg.debugSubmode)
        const isPlanSave = isPlanSaveCall(toolName, input)
        const isExitPlanMode = isExitPlanModeCall(toolName)
        const isExitCuratorMode = isExitCuratorModeCall(toolName)
        const planUpdateAction: 'set' | 'update' | null = isUpdatePlanSetCall(toolName, input)
          ? 'set'
          : isUpdatePlanUpdateCall(toolName, input)
            ? 'update'
            : null
        const liveMessageId = live?.messageId ?? null
        const removeLiveCard = (list: UIMessage[]): UIMessage[] =>
          liveMessageId ? list.filter((m) => m.id !== liveMessageId) : list
        const liveCardKeys = (list: UIMessage[]): string[] => {
          const keys: string[] = []
          if (live?.toolUseId) keys.push(live.toolUseId)
          if (liveMessageId) {
            const card = list.find((m) => m.id === liveMessageId)
            if (card && card.type === 'tool_use') keys.push(card.toolUseId)
          }
          return keys
        }
        const cleared = {
          activeToolUseId: null,
          activeToolName: null,
          ...NO_ACTIVE_THINKING,
        }
        const blocked =
          !!toolUseId &&
          (planModeBlockedToolUseIdsBySession.get(sessionId)?.has(toolUseId) ?? false)

        if (blocked) {
          update((s) => ({
            messages: removeLiveCard(sealThinkingForSession(sessionId, s)),
            ...cleared,
            ...inFlightToolsPatch(
              s,
              withoutToolsInFlight(inFlightToolsOf(s), [toolUseId, ...liveCardKeys(s.messages)]),
            ),
          }))
          break
        }

        if (planUpdateAction && toolUseId) {
          if (updatePlanInlineToolUseIdsBySession.get(sessionId)?.has(toolUseId)) break
          const currentMessages = get().sessions[sessionId]?.messages ?? []
          const target = findUpdatePlanTarget(currentMessages)
          const targetCard = target ? currentMessages[target.idx] : undefined
          if (target && targetCard) {
            rememberPendingPlanUpdate(sessionId, toolUseId, {
              kind: target.kind,
              cardId: targetCard.id,
              action: planUpdateAction,
              toolName,
              input,
              timestamp: Date.now(),
              ...(msg.parentToolUseId ? { parentToolUseId: msg.parentToolUseId } : {}),
              ...modeFields,
            })
            update((s) => ({
              messages: removeLiveCard(sealThinkingForSession(sessionId, s)),
              ...cleared,
              ...inFlightToolsPatch(
                s,
                withoutToolsInFlight(inFlightToolsOf(s), liveCardKeys(s.messages)),
              ),
            }))
            break
          }
        }

        update((s) => {
          const sealedRaw = sealThinkingForSession(sessionId, s)
          const sealed = removeLiveCard(sealedRaw)
          const releaseLiveCard = inFlightToolsPatch(
            s,
            withoutToolsInFlight(inFlightToolsOf(s), liveCardKeys(sealedRaw)),
          )
          if (isExitPlanMode || isExitCuratorMode || isPlanSave) {
            const alreadyCarded =
              !!toolUseId &&
              sealed.some(
                (m) =>
                  (m.type === 'plan_card' || m.type === 'curator_card') &&
                  m.sourceToolUseId === toolUseId,
              )
            if (alreadyCarded) return { messages: sealed, ...cleared, ...releaseLiveCard }
          }
          if (isExitPlanMode) {
            const card = makePendingPlanCardFromExitPlanMode(input, toolUseId)
            const draftIdx = findReplaceablePlanCardIdx(sealed)
            if (draftIdx >= 0) {
              const next = [...sealed]
              const previous = sealed[draftIdx] as Extract<UIMessage, { type: 'plan_card' }>
              next[draftIdx] = { ...card, id: previous.id, timestamp: previous.timestamp }
              return { messages: next, ...cleared, ...releaseLiveCard }
            }
            return { messages: [...sealed, card], ...cleared, ...releaseLiveCard }
          }

          if (isPlanSave) {
            const card = makePendingPlanCardFromUpdatePlan(input, toolUseId)
            return { messages: [...sealed, card], ...cleared, ...releaseLiveCard }
          }
          const spawnsSubagents = isSubagentParentTool(toolName) && !!toolUseId
          const liveIdx = liveMessageId
            ? sealedRaw.findIndex((m) => m.id === liveMessageId && m.type === 'tool_use')
            : -1
          const existingIdx = toolUseId
            ? sealedRaw.findIndex(
                (m, i) => i !== liveIdx && m.type === 'tool_use' && m.toolUseId === toolUseId,
              )
            : -1
          const targetIdx = existingIdx >= 0 ? existingIdx : liveIdx
          const target = targetIdx >= 0 ? (sealedRaw[targetIdx] as ToolUseMessage) : null
          const targetFinalized = target !== null && target.pendingArgs === undefined
          const finalized = {
            toolName,
            toolUseId,
            input: replayTruncated && target !== null && targetFinalized ? target.input : input,
            ...(msg.parentToolUseId ? { parentToolUseId: msg.parentToolUseId } : {}),
            ...modeFields,
          }
          let messages: UIMessage[]
          if (target !== null) {
            const next = [...sealedRaw]
            next[targetIdx] = { ...stripPendingArgs(target), ...finalized }
            messages =
              existingIdx >= 0 && liveIdx >= 0 ? next.filter((_, i) => i !== liveIdx) : next
          } else {
            messages = [
              ...sealed,
              {
                id: nextId(),
                type: 'tool_use',
                timestamp: Date.now(),
                ...finalized,
              },
            ]
          }
          const released = withoutToolsInFlight(
            inFlightToolsOf(s),
            liveCardKeys(sealedRaw).filter((id) => id !== toolUseId),
          )
          const alreadyResolved =
            !toolUseId ||
            (completedToolUseIdsBySession.get(sessionId)?.has(toolUseId) ?? false) ||
            currentTurnHasToolResult(messages, toolUseId)
          const inFlight = alreadyResolved
            ? withoutToolsInFlight(released, [toolUseId])
            : withToolInFlight(
                released,
                toolUseId,
                toolName,
                target !== null && targetFinalized ? target.timestamp : Date.now(),
                !targetFinalized,
              )
          return {
            messages,
            ...cleared,
            ...inFlightToolsPatch(s, inFlight),
            ...(spawnsSubagents
              ? {
                  subagentTimelines: {
                    ...s.subagentTimelines,
                    [toolUseId]: {
                      parentToolUseId: toolUseId,
                      parentToolName: toolName,
                      agents: {},
                    },
                  },
                  activeTaskToolUseId: toolUseId,
                }
              : {}),
          }
        })
        const todoInput =
          TODO_TOOL_NAMES.has(toolName) && input && typeof input === 'object'
            ? (input as { todos?: unknown; merge?: unknown })
            : null
        if (todoInput && Array.isArray(todoInput.todos)) {
          if (!replayTruncated && (!msg.sessionId || msg.sessionId === sessionId)) {
            const taskStore = useCLITaskStore.getState()
            const todos = todoInput.todos as TodoItem[]
            if (todoInput.merge === true) taskStore.mergeTasksFromTodos(todos, sessionId)
            else taskStore.setTasksFromTodos(todos, sessionId)
          }
        } else if (TASK_TOOL_NAMES.has(toolName)) {
          const useId = toolUseId
          if (useId)
            getOrCreateSessionSet(pendingTaskToolUseIdsBySession, sessionId).add(useId)
        }
        if (isBrowserFamilyTool(toolName)) {
          void useBrowserPanelStore.getState().openForTool(sessionId, {
            source: 'tool',
            url: extractBrowserToolUrl(input),
            presentOnly: true,
          })
        }
        break
      }

      case 'plan_progress':
        acceptPendingPlanStart()
        update((s) => {
          const sealed = sealThinkingForSession(sessionId, s)
          return {
            messages: [
              ...sealed,
              makePlanProgressCard({
                id: nextId(),
                planPath: msg.planPath,
                title: msg.title,
                todos: msg.todos,
                timestamp:
                  typeof msg.timestampMs === 'number' ? msg.timestampMs : Date.now(),
                handoffKind: msg.handoffKind,
              }),
            ],
            chatState: 'thinking',
            planningPhaseStartedAt: Date.now(),
            ...NO_ACTIVE_THINKING,
          }
        })
        break

      case 'tool_output_delta': {
        if (!msg.toolUseId || typeof msg.text !== 'string' || !msg.text) break
        if (completedToolUseIdsBySession.get(sessionId)?.has(msg.toolUseId)) break
        clearProviderRetryBanner(sessionId)
        lastStreamActivityAtBySession.set(sessionId, Date.now())
        if (msg.stream === 'stderr') {
          appendLiveToolStderr(sessionId, msg.toolUseId, msg.text)
        } else {
          appendLiveToolOutput(sessionId, msg.toolUseId, msg.text)
        }
        break
      }

      case 'tool_result': {
        clearProviderRetryBanner(sessionId)
        const resultMeta = normalizeToolRunMeta(msg.meta)
        const replayTruncated = msg.replayTruncated === true
        rememberSessionId(completedToolUseIdsBySession, sessionId, msg.toolUseId)
        useLiveToolOutputStore.getState().clearTool(sessionId, msg.toolUseId)
        const settledToolUseIds: string[] = [msg.toolUseId]
        const resultState = (s: PerSessionState): Partial<PerSessionState> => ({
          chatState: s.chatState === 'idle' ? 'idle' : 'thinking',
          planningPhaseStartedAt: Date.now(),
          ...NO_ACTIVE_THINKING,
          ...inFlightToolsPatch(s, withoutToolsInFlight(inFlightToolsOf(s), settledToolUseIds)),
        })
        const resultMessage: ToolResultMessage = {
          id: nextId(),
          type: 'tool_result',
          toolUseId: msg.toolUseId,
          content: capToolResultContent(msg.content),
          isError: msg.isError,
          timestamp: Date.now(),
          ...(msg.parentToolUseId ? { parentToolUseId: msg.parentToolUseId } : {}),
          ...(resultMeta ? { meta: resultMeta } : {}),
        }
        if (planModeBlockedToolUseIdsBySession.get(sessionId)?.has(msg.toolUseId)) {
          update((s) => ({ messages: sealThinkingForSession(sessionId, s), ...resultState(s) }))
          break
        }
        const pendingPlan = takePendingPlanUpdate(sessionId, msg.toolUseId)
        if (pendingPlan) {
          const resultText =
            typeof msg.content === 'string' ? msg.content : extractTextFromRawContent(msg.content)
          let inlined = false
          update((s) => {
            const sealed = sealThinkingForSession(sessionId, s)
            if (!msg.isError) {
              const target = locateUpdatePlanTarget(sealed, pendingPlan.cardId, pendingPlan.kind)
              const upgraded = target
                ? upgradedUpdatePlanCard(
                    sealed,
                    target,
                    pendingPlan.action,
                    pendingPlan.input,
                    resultText,
                  )
                : null
              if (target && upgraded) {
                inlined = true
                const next = [...sealed]
                next[target.idx] = upgraded
                return { messages: next, ...resultState(s) }
              }
            }
            const toolUse: ToolUseMessage = {
              id: nextId(),
              type: 'tool_use',
              toolName: pendingPlan.toolName,
              toolUseId: msg.toolUseId,
              input: pendingPlan.input,
              timestamp: pendingPlan.timestamp,
              ...(pendingPlan.parentToolUseId
                ? { parentToolUseId: pendingPlan.parentToolUseId }
                : {}),
              ...toolModeFields(
                pendingPlan.codingMode,
                pendingPlan.codingModeAuto,
                pendingPlan.debugSubmode,
              ),
            }
            return { messages: [...sealed, toolUse, resultMessage], ...resultState(s) }
          })
          if (inlined) {
            getOrCreateSessionSet(updatePlanInlineToolUseIdsBySession, sessionId).add(
              msg.toolUseId,
            )
          }
          break
        }
        if (updatePlanInlineToolUseIdsBySession.get(sessionId)?.has(msg.toolUseId)) {
          update((s) => ({ messages: sealThinkingForSession(sessionId, s), ...resultState(s) }))
          break
        }
        const orphanLive = takeLiveToolCall(sessionId, msg.toolUseId, '')
        const resultText =
          typeof msg.content === 'string' ? msg.content : extractTextFromRawContent(msg.content)
        let deliveredCard: CuratorCardMessage | null = null
        update((s) => {
          const sealedRaw = sealThinkingForSession(sessionId, s)
          const sealed =
            orphanLive?.messageId
              ? sealedRaw.map((m) => {
                  if (m.id !== orphanLive.messageId || m.type !== 'tool_use') return m
                  settledToolUseIds.push(m.toolUseId)
                  return {
                    ...stripPendingArgs(m),
                    toolUseId: orphanLive.toolUseId,
                    input: parsedLiveInput(orphanLive.args, m.input),
                  }
                })
              : sealedRaw
          const bucket = s.subagentTimelines[msg.toolUseId]
          const subagentPatch: Partial<PerSessionState> = bucket
            ? {
                subagentTimelines: markSubagentBucketStatus(
                  s.subagentTimelines,
                  msg.toolUseId,
                  msg.isError ? 'error' : 'completed',
                  replayTruncated ? undefined : extractToolResultText(msg.content),
                ),
                activeTaskToolUseId:
                  s.activeTaskToolUseId === msg.toolUseId
                    ? null
                    : s.activeTaskToolUseId,
              }
            : {}

          const cardIdx = sealed.findIndex(
            (m) => m.type === 'plan_card' && m.sourceToolUseId === msg.toolUseId,
          )
          if (cardIdx >= 0) {
            const card = sealed[cardIdx] as PlanCardMessage
            if (replayTruncated && card.status !== 'writing') {
              return { messages: sealed, ...resultState(s), ...subagentPatch }
            }
            const next = [...sealed]
            next[cardIdx] = upgradePlanCardFromResult(card, msg.content, msg.isError)
            return { messages: next, ...resultState(s), ...subagentPatch }
          }

          if (sealed.some((m) => m.type === 'curator_card' && m.sourceToolUseId === msg.toolUseId)) {
            return { messages: sealed, ...resultState(s), ...subagentPatch }
          }
          const sourceIdx = sealed.findIndex(
            (m) => m.type === 'tool_use' && m.toolUseId === msg.toolUseId,
          )
          const source = sourceIdx >= 0 ? (sealed[sourceIdx] as ToolUseMessage) : null
          const delivery = isCuratorDeliveryText(resultText, source?.toolName)
            ? parseCuratorEnvelope(resultText)
            : null
          if (delivery) {
            const card = curatorCardFromDelivery(delivery, source?.input, msg.toolUseId, Date.now())
            deliveredCard = card
            const next = [...sealed]
            if (sourceIdx >= 0) next.splice(sourceIdx, 1, card)
            else next.push(card)
            return { messages: next, ...resultState(s), ...subagentPatch }
          }
          const existingResultIdx = sealed.findIndex(
            (m) => m.type === 'tool_result' && m.toolUseId === msg.toolUseId,
          )
          if (existingResultIdx >= 0) {
            const existing = sealed[existingResultIdx]!
            if (replayTruncated && !isSyntheticInterruptedResult(existing)) {
              return { messages: sealed, ...resultState(s), ...subagentPatch }
            }
            const next = [...sealed]
            next[existingResultIdx] = { ...resultMessage, id: existing.id }
            return { messages: next, ...resultState(s), ...subagentPatch }
          }
          return {
            messages: [...sealed, resultMessage],
            ...resultState(s),
            ...subagentPatch,
          }
        })
        if (
          deleteSessionToolUseId(
            pendingTaskToolUseIdsBySession,
            sessionId,
            msg.toolUseId,
          )
        ) {
          useCLITaskStore.getState().refreshTasks(sessionId)
        }
        const delivered = deliveredCard as CuratorCardMessage | null
        if (delivered && delivered.docxPath && !replayTruncated) {
          const workDir =
            useSessionStore.getState().sessions.find((x) => x.id === sessionId)?.workDir ?? null
          void refreshCuratorDocxOnDelivery({
            finalMdPath: delivered.finalMdPath,
            template: delivered.template,
            roots: [workDir],
          })
        }
        break
      }

      case 'permission_request': {
        if (resolvedPermissionIdsBySession.get(sessionId)?.has(msg.requestId)) break
        const suggestedRules = normalizeSuggestedRules(msg.suggestedRules)
        const entry: PendingPermissionRequest = {
          requestId: msg.requestId,
          toolName: msg.toolName,
          toolUseId: msg.toolUseId,
          input: msg.input,
          description: msg.description,
          ...(suggestedRules ? { suggestedRules } : {}),
          ...(msg.preview !== undefined && msg.preview !== null ? { preview: msg.preview } : {}),
        }
        const currentSession = get().sessions[sessionId]
        if (
          currentSession &&
          permissionQueueOf(currentSession).some((p) => p.requestId === msg.requestId)
        ) {
          update((s) => {
            let queueChanged = false
            const nextQueue = permissionQueueOf(s).map((pending) => {
              if (pending.requestId !== msg.requestId) return pending
              const merged = mergePermissionRequest(pending, entry)
              if (merged !== pending) queueChanged = true
              return merged
            })
            const rowIdx = s.messages.findIndex(
              (m) => m.type === 'permission_request' && m.requestId === msg.requestId,
            )
            const row = rowIdx >= 0 ? s.messages[rowIdx] : undefined
            const mergedRow =
              row && row.type === 'permission_request' ? mergePermissionRow(row, entry) : row
            if (!queueChanged && mergedRow === row) return {}
            const messages = mergedRow && mergedRow !== row ? [...s.messages] : s.messages
            if (mergedRow && mergedRow !== row) messages[rowIdx] = mergedRow
            return {
              ...(queueChanged ? permissionQueuePatch(nextQueue, s) : {}),
              ...(messages !== s.messages ? { messages } : {}),
            }
          })
          break
        }
        update((s) => {
          const sealed = sealThinkingForSession(sessionId, s)
          const isQuestionTool = isAskQuestionToolName(msg.toolName)
          const alreadyShown = sealed.some(
            (m) => m.type === 'permission_request' && m.requestId === msg.requestId,
          )
          return {
            ...permissionQueuePatch([...permissionQueueOf(s), entry], s),
            chatState: 'permission_pending',
            ...NO_ACTIVE_THINKING,
            messages: isQuestionTool || alreadyShown
              ? sealed
              : [...sealed, {
                  id: nextId(),
                  type: 'permission_request',
                  requestId: msg.requestId,
                  toolName: msg.toolName,
                  toolUseId: msg.toolUseId,
                  input: msg.input,
                  description: msg.description,
                  timestamp: Date.now(),
                }],
          }
        })
        break
      }

      case 'permission_resolved': {
        rememberSessionId(resolvedPermissionIdsBySession, sessionId, msg.requestId)
        const resolution = normalizePermissionResolution(msg.reason)
        const running = backendReportsRunning(sessionId)
        let becameIdle = false
        update((s) => {
          const queue = permissionQueueOf(s)
          const nextQueue = queue.filter((p) => p.requestId !== msg.requestId)
          const permissionResolutions = withPermissionResolution(s, [msg.requestId], resolution)
          if (nextQueue.length === queue.length) return { permissionResolutions }
          const clocks =
            resolution === 'approved'
              ? restartApprovedToolClocks(s, [msg.requestId], Date.now())
              : inFlightToolsOf(s)
          const queuePatch = {
            ...inFlightToolsPatch(s, clocks),
            ...permissionQueuePatch(nextQueue, s, clocks),
          }
          if (nextQueue.length > 0 || s.chatState !== 'permission_pending') {
            return { ...queuePatch, permissionResolutions }
          }
          const nextState: ChatState = !running
            ? 'idle'
            : resolution === 'approved'
              ? 'tool_executing'
              : 'thinking'
          if (nextState !== 'idle') {
            return {
              ...queuePatch,
              permissionResolutions,
              chatState: nextState,
              planningPhaseStartedAt: Date.now(),
            }
          }
          becameIdle = true
          return {
            ...settledToolStatePatch(s),
            permissionResolutions,
            chatState: 'idle',
            planningPhaseStartedAt: null,
            statusVerb: '',
            planningPhaseAction: '',
            planningPhaseDetail: '',
            messages: settleInFlightTools(
              sessionId,
              resolveDanglingPlanCards(sealThinkingForSession(sessionId, s)),
            ),
            ...NO_ACTIVE_THINKING,
            providerRetry: null,
          }
        })
        if (becameIdle) {
          rollbackLedgerBySession.delete(sessionId)
          useTabStore.getState().updateTabStatus(sessionId, 'idle')
          schedulePendingModeExpiry(sessionId)
        }
        break
      }

      case 'tool_blocked': {
        const toolName = msg.toolName || 'unknown'
        const reason = normalizeBlockedReason(msg.reason)
        const mode =
          typeof msg.mode === 'string' && msg.mode
            ? msg.mode
            : get().sessionCodingMode[sessionId] ?? useSettingsStore.getState().codingMode
        const blockedId = typeof msg.toolUseId === 'string' ? msg.toolUseId : ''
        if (blockedId) {
          getOrCreateSessionSet(planModeBlockedToolUseIdsBySession, sessionId).add(blockedId)
          rememberSessionId(completedToolUseIdsBySession, sessionId, blockedId)
          useLiveToolOutputStore.getState().clearTool(sessionId, blockedId)
        }
        const live = blockedId ? takeLiveToolCall(sessionId, blockedId, toolName) : null
        const liveMessageId = live?.messageId ?? null
        const detail = typeof msg.detail === 'string' && msg.detail.trim() ? msg.detail.trim() : ''
        continuationPrefixBySession.delete(sessionId)
        update((s) => {
          const pendingText = `${s.streamingText}${consumePendingDelta(sessionId)}`
          const flushText = pendingText.trim().length > 0
          const sealedThinking = sealThinkingForSession(sessionId, s)
          const sealed = flushText
            ? appendAssistantTextMessage(
                sealedThinking,
                pendingText,
                Date.now(),
                undefined,
                echoDedupOptions(sessionId),
              )
            : sealedThinking
          let toolInput: unknown =
            msg.input !== undefined ? msg.input : live ? parsedLiveInput(live.args, undefined) : undefined
          const releasedToolUseIds: string[] = blockedId ? [blockedId] : []
          if (live?.toolUseId) releasedToolUseIds.push(live.toolUseId)
          const filtered = sealed.filter((m) => {
            if (liveMessageId && m.id === liveMessageId) {
              if (m.type === 'tool_use') releasedToolUseIds.push(m.toolUseId)
              return false
            }
            if (!blockedId) return true
            if (m.type === 'tool_use' && m.toolUseId === blockedId) {
              if (toolInput === undefined) toolInput = m.input
              return false
            }
            return !(m.type === 'tool_result' && m.toolUseId === blockedId)
          })
          const tool = {
            name: toolName,
            ...(toolInput !== undefined ? { input: toolInput } : {}),
            ...(blockedId ? { toolUseId: blockedId } : {}),
          }
          const lastIdx = filtered.length - 1
          const last = lastIdx >= 0 ? filtered[lastIdx] : undefined
          const cleared = {
            activeToolUseId: null,
            activeToolName: null,
            ...NO_ACTIVE_THINKING,
            ...(flushText
              ? { streamingText: '' }
              : pendingText !== s.streamingText
                ? { streamingText: pendingText }
                : {}),
            ...inFlightToolsPatch(
              s,
              withoutToolsInFlight(inFlightToolsOf(s), releasedToolUseIds),
            ),
          }
          const alreadyNoted =
            !!blockedId &&
            filtered.some(
              (m) =>
                m.type === 'plan_mode_blocked' &&
                m.tools.some((entry) => entry.toolUseId === blockedId),
            )
          if (alreadyNoted) return { messages: filtered, ...cleared }
          if (
            last &&
            last.type === 'plan_mode_blocked' &&
            (last.reason ?? 'plan') === reason &&
            (last.mode ?? '') === mode
          ) {
            const next = [...filtered]
            next[lastIdx] = {
              ...last,
              tools: [...last.tools, tool],
              ...(detail ? { detail } : {}),
            }
            return { messages: next, ...cleared }
          }
          return {
            messages: [
              ...filtered,
              {
                id: nextId(),
                type: 'plan_mode_blocked',
                timestamp: Date.now(),
                tools: [tool],
                mode,
                reason,
                ...(detail ? { detail } : {}),
              },
            ],
            ...cleared,
          }
        })
        break
      }

      case 'message_complete': {
        const session = get().sessions[sessionId]
        if (!session) break
        continuationPrefixBySession.delete(sessionId)
        const text = `${session.streamingText}${consumePendingDelta(sessionId)}`
        const turnDelta =
          (msg.usage?.input_tokens ?? 0) +
          (msg.usage?.output_tokens ?? 0) +
          (msg.usage?.cache_read_tokens ?? 0) +
          (msg.usage?.cache_creation_tokens ?? 0)
        update((s) => {
          const sealed = sealThinkingForSession(sessionId, s)
          const flushed = text.trim()
            ? appendAssistantTextMessage(
                sealed,
                text,
                Date.now(),
                undefined,
                echoDedupOptions(sessionId),
              )
            : sealed
          const staleRequests = permissionQueueOf(s).map((p) => p.requestId)
          for (const id of staleRequests) {
            rememberSessionId(resolvedPermissionIdsBySession, sessionId, id)
          }
          return {
            ...settledToolStatePatch(s),
            ...(staleRequests.length > 0
              ? {
                  permissionResolutions: withPermissionResolution(
                    s,
                    staleRequests.filter((id) => !s.permissionResolutions?.[id]),
                    'cancelled',
                  ),
                }
              : {}),
            messages: settleInFlightTools(sessionId, resolveDanglingPlanCards(flushed)),
            streamingText: '',
            ...NO_ACTIVE_THINKING,
            tokenUsage: msg.usage,
            cumulativeTokens: (s.cumulativeTokens ?? 0) + Math.max(0, turnDelta),
            chatState: 'idle',
            planningPhaseStartedAt: null,
            pendingResourceWaits: [],
            providerRetry: null,
          }
        })
        useTabStore.getState().updateTabStatus(sessionId, 'idle')
        schedulePendingModeExpiry(sessionId)

        void useUsageStore.getState().fetch()
        syncTasksAfterTurnEnd(sessionId, turnWasStopped)
        break
      }

      case 'provider_retry': {
        const now = Date.now()
        const notice: ProviderRetryNotice = {
          attempt: msg.attempt,
          maxAttempts: msg.maxAttempts,
          waitMs: msg.waitMs,
          waitDeadlineAt: now + Math.max(0, msg.waitMs),
          class: msg.class,
          provider: msg.provider,
          model: msg.model,
          message: msg.message,
          receivedAt: now,
        }
        if (msg.discardPendingThinking === true) {
          consumePendingDelta(sessionId)
          consumePendingThinking(sessionId)
          const ledger = rollbackLedgerBySession.get(sessionId)
          const draftText = ledger
            ? ledger.draftText
            : (continuationPrefixBySession.get(sessionId) ?? '')
          if (ledger) {
            if (ledger.draftCheckpointed && draftText) {
              continuationPrefixBySession.set(sessionId, draftText)
            } else {
              continuationPrefixBySession.delete(sessionId)
            }
          }
          update((s) => {
            const discarded = new Set<string>()
            if (ledger) {
              for (const id of ledger.pendingThinkingIds) discarded.add(id)
              for (const id of ledger.absorbedThinkingIds) discarded.add(id)
              for (const id of ledger.textIds) discarded.add(id)
            }
            if (s.activeThinkingId) discarded.add(s.activeThinkingId)
            const restore = ledger?.extendedText ?? null
            const droppedToolUseIds: string[] = []
            const withoutLiveCards = discardLiveToolCards(
              sessionId,
              s.messages,
              false,
              droppedToolUseIds,
            )
            let messages = withoutLiveCards
            if (discarded.size > 0 || restore) {
              let changed = false
              const kept: UIMessage[] = []
              for (const m of withoutLiveCards) {
                if ((m.type === 'thinking' || m.type === 'assistant_text') && discarded.has(m.id)) {
                  changed = true
                  continue
                }
                if (
                  restore &&
                  m.type === 'assistant_text' &&
                  m.id === restore.id &&
                  m.content !== restore.content
                ) {
                  changed = true
                  kept.push({ ...m, content: restore.content })
                  continue
                }
                kept.push(m)
              }
              if (changed) messages = kept
            }
            const droppedActiveTool =
              s.activeToolUseId !== null && droppedToolUseIds.includes(s.activeToolUseId)
            const resumeThinking =
              s.chatState === 'streaming' ||
              (s.chatState === 'tool_executing' && droppedToolUseIds.length > 0)
            return {
              ...(messages !== s.messages ? { messages } : {}),
              streamingText: draftText,
              ...NO_ACTIVE_THINKING,
              ...(droppedActiveTool ? { activeToolUseId: null, activeToolName: null } : {}),
              ...(resumeThinking ? { chatState: 'thinking' as ChatState } : {}),
              ...inFlightToolsPatch(
                s,
                withoutToolsInFlight(inFlightToolsOf(s), droppedToolUseIds),
              ),
              planningPhaseStartedAt: now,
              providerRetry: notice,
            }
          })
          if (ledger) clearUncommittedLedger(ledger)
          break
        }
        const continuationPrefix = continuationPrefixBySession.get(sessionId)
        update((s) => {
          const merged = flushPendingDeltaIntoStreaming(sessionId, s.streamingText)
          const droppedToolUseIds: string[] = []
          const sealed = discardLiveToolCards(
            sessionId,
            sealThinkingForSession(sessionId, s),
            false,
            droppedToolUseIds,
          )
          const commitPartial = merged.trim().length > 0 && continuationPrefix === undefined
          const baseMessages = commitPartial
            ? appendAssistantTextMessage(sealed, merged, Date.now(), undefined, echoDedupOptions(sessionId))
            : sealed
          if (commitPartial) {
            dirtyMidTurnSessions.add(sessionId)
          }
          return {
            messages: baseMessages,
            streamingText: continuationPrefix ?? '',
            ...NO_ACTIVE_THINKING,
            ...inFlightToolsPatch(s, withoutToolsInFlight(inFlightToolsOf(s), droppedToolUseIds)),
            providerRetry: notice,
          }
        })
        break
      }

      case 'worker_spawned': {
        if (msg.workerId === sessionId) break
        useWorkersStore.getState().spawnWorker({
          parentSessionId: sessionId,
          parentToolUseId: msg.parentToolUseId,
          workerId: msg.workerId,
          title: msg.title,
          model: msg.model,
        })
        update((s) => {
          const parentId =
            msg.parentToolUseId?.trim() || s.activeTaskToolUseId || null
          if (!parentId) {
            return { chatState: 'awaiting_workers' as ChatState }
          }
          const existing = s.subagentTimelines[parentId]
          return {
            chatState: 'awaiting_workers' as ChatState,
            subagentTimelines: {
              ...s.subagentTimelines,
              [parentId]: existing ?? {
                parentToolUseId: parentId,
                parentToolName: 'spawn_workers',
                agents: {},
              },
            },
          }
        })
        {
          const spawnParentId = msg.parentToolUseId?.trim()
          if (spawnParentId) {
            updateWorkerSubagentTimeline(sessionId, spawnParentId, msg.workerId, 'spawned', {
              title: msg.title,
              model: msg.model,
            })
          }
        }
        break
      }

      case 'worker_status': {
        useWorkersStore
          .getState()
          .updateStatus(msg.workerId, msg.status, msg.detail ?? null)
        if (msg.workerId === sessionId) break
        const workerAfterStatus = useWorkersStore.getState().getById(msg.workerId)
        const parentIdStatus = workerAfterStatus?.parentToolUseId?.trim()
        if (parentIdStatus) {
          updateWorkerSubagentTimeline(sessionId, parentIdStatus, msg.workerId, 'status', {
            status: msg.status,
            detail: msg.detail ?? null,
          })
        }
        break
      }

      case 'worker_progress': {
        useWorkersStore
          .getState()
          .updateProgress(msg.workerId, msg.action, msg.detail)
        if (msg.workerId === sessionId) break
        const workerAfterProgress = useWorkersStore.getState().getById(msg.workerId)
        const parentIdProgress = workerAfterProgress?.parentToolUseId?.trim()
        if (parentIdProgress) {
          updateWorkerSubagentTimeline(sessionId, parentIdProgress, msg.workerId, 'progress', {
            action: msg.action,
            detail: msg.detail,
          })
        }
        break
      }

      case 'worker_completed': {
        useWorkersStore
          .getState()
          .markCompleted(msg.workerId, msg.success, msg.summary)
        if (msg.workerId === sessionId) break
        const parentIdCompleted = useWorkersStore
          .getState()
          .getById(msg.workerId)
          ?.parentToolUseId?.trim()
        if (parentIdCompleted) {
          updateWorkerSubagentTimeline(sessionId, parentIdCompleted, msg.workerId, 'completed', {
            success: msg.success,
            summary: msg.summary,
          })
        }
        if (!useWorkersStore.getState().hasRunningWorkers(sessionId)) {
          update(resumeParentAfterWorkers)
        }
        break
      }

      case 'worker_stopped': {
        useWorkersStore.getState().markStopped(msg.workerId, msg.reason)
        if (msg.workerId === sessionId) break
        const parentIdStopped = useWorkersStore
          .getState()
          .getById(msg.workerId)
          ?.parentToolUseId?.trim()
        if (parentIdStopped) {
          updateWorkerSubagentTimeline(sessionId, parentIdStopped, msg.workerId, 'stopped', {
            reason: msg.reason,
          })
        }
        if (!useWorkersStore.getState().hasRunningWorkers(sessionId)) {
          update(resumeParentAfterWorkers)
        }
        break
      }

      case 'parent_resumed': {
        update(resumeParentAfterWorkers)
        break
      }

      case 'error': {
        const isConfigError = isNoModelConfiguredError(msg.message, msg.code)
        const isCancelled = msg.code === 'CANCELLED'
        continuationPrefixBySession.delete(sessionId)
        update((s) => {
          const pendingText = `${s.streamingText}${consumePendingDelta(sessionId)}`
          let newMessages = sealThinkingForSession(sessionId, s)
          if (pendingText.trim()) {
            newMessages = appendAssistantTextMessage(newMessages, pendingText, Date.now(), undefined, echoDedupOptions(sessionId))
          }
          newMessages = settleInFlightTools(sessionId, newMessages)
          if (!isConfigError && !isCancelled) {
            newMessages = [...newMessages, {
              id: nextId(),
              type: 'error',
              message: msg.message,
              code: msg.code,
              detail: msg.detail,
              timestamp: Date.now(),
            }]
          }
          newMessages = resolveDanglingPlanCards(newMessages)
          const abandonedPermissions = permissionQueueOf(s).map((p) => p.requestId)
          for (const id of abandonedPermissions) {
            rememberSessionId(resolvedPermissionIdsBySession, sessionId, id)
          }
          return {
            messages: newMessages,
            chatState: 'idle',
            planningPhaseStartedAt: null,
            ...NO_ACTIVE_THINKING,
            activeToolUseId: null,
            activeToolName: null,
            activeTaskToolUseId: null,
            streamingText: '',
            ...settledToolStatePatch(s),
            ...(abandonedPermissions.length > 0
              ? {
                  permissionResolutions: withPermissionResolution(
                    s,
                    abandonedPermissions,
                    'cancelled',
                  ),
                }
              : {}),
            pendingResourceWaits: [],
            providerRetry: null,
          }
        })
        schedulePendingModeExpiry(sessionId)
        if (isConfigError || isCancelled) {
          if (isConfigError) emitNoModelWarning(sessionId)
          useTabStore.getState().updateTabStatus(sessionId, 'idle')
        } else {
          useTabStore.getState().updateTabStatus(sessionId, 'error')
        }
        break
      }

      case 'context_compressed': {
        const tokensBefore = finiteTokenCount(msg.tokens_before)
        const tokensAfter = finiteTokenCount(msg.tokens_after)
        update((s) => {
          const pendingText = `${s.streamingText}${consumePendingDelta(sessionId)}`
          const flushText = pendingText.trim().length > 0
          const sealedThinking = sealThinkingForSession(sessionId, s)
          const sealed = flushText
            ? appendAssistantTextMessage(
                sealedThinking,
                pendingText,
                Date.now(),
                undefined,
                echoDedupOptions(sessionId),
              )
            : sealedThinking
          const turnStart = lastUserTextIdx(sealed)
          const alreadyNoted = sealed.some(
            (m, i) =>
              i > turnStart &&
              m.type === 'context_compressed' &&
              m.tokensBefore === tokensBefore &&
              m.tokensAfter === tokensAfter,
          )
          const notice: UIMessage = {
            id: nextId(),
            type: 'context_compressed',
            timestamp: Date.now(),
            ...(tokensBefore !== undefined ? { tokensBefore } : {}),
            ...(tokensAfter !== undefined ? { tokensAfter } : {}),
          }
          return {
            messages: alreadyNoted ? sealed : [...sealed, notice],
            ...(flushText
              ? { streamingText: '' }
              : pendingText !== s.streamingText
                ? { streamingText: pendingText }
                : {}),
            ...NO_ACTIVE_THINKING,
          }
        })
        break
      }

      case 'task_update': {

        const status = msg.status
        const terminal =
          status === 'completed' || status === 'failed' || status === 'stopped'
        update((s) => {
          const patch: Partial<PerSessionState> = {}

          if (msg.taskId) {
            const nextTimelines = { ...s.subagentTimelines }
            let mutated = false
            for (const [parentId, bucket] of Object.entries(s.subagentTimelines)) {
              const nextAgents: Record<string, AgentTimeline> = {}
              let bucketMutated = false
              for (const [agentId, tl] of Object.entries(bucket.agents)) {
                if (tl.taskId === msg.taskId) {
                  const mappedStatus: AgentTimeline['status'] =
                    status === 'completed'
                      ? 'completed'
                      : status === 'failed'
                        ? 'error'
                        : status === 'stopped'
                          ? 'completed'
                          : tl.status
                  const progressEntry: AgentTimelineEntry | null = msg.progress
                    ? { kind: 'status', text: msg.progress }
                    : null
                  const nextEntries = progressEntry
                    ? [...tl.entries, progressEntry]
                    : tl.entries
                  nextAgents[agentId] = {
                    ...tl,
                    status: mappedStatus,
                    entries: nextEntries,
                    updatedAt: Date.now(),
                  }
                  bucketMutated = true
                } else {
                  nextAgents[agentId] = tl
                }
              }
              if (bucketMutated) {
                nextTimelines[parentId] = { ...bucket, agents: nextAgents }
                mutated = true
              }
            }
            if (mutated) patch.subagentTimelines = nextTimelines
          }

          if (terminal) {
            const key = msg.taskId
            if (key) {
              patch.agentTaskNotifications = {
                ...s.agentTaskNotifications,
                [key]: {
                  taskId: msg.taskId,
                  toolUseId: s.agentTaskNotifications[key]?.toolUseId ?? '',
                  status: status as 'completed' | 'failed' | 'stopped',
                  summary: msg.progress,
                },
              }
            }
          }
          return patch
        })
        break
      }
      case 'user_message_ack': {
        wsManager.confirmUserMessage(sessionId, msg.clientMsgId)
        update((s) => {
          let changed = false
          const messages = s.messages.map((m) => {
            if (
              m.type === 'user_text' &&
              m.clientMsgId === msg.clientMsgId &&
              m.pending === true
            ) {
              changed = true
              const { pending: _pending, ...rest } = m
              return rest as UIMessage
            }
            return m
          })
          return changed ? { messages } : {}
        })
        break
      }
      case 'session_title_updated':
        useSessionStore.getState().updateSessionTitle(msg.sessionId, msg.title)
        useTabStore.getState().updateTabTitle(msg.sessionId, msg.title)
        break
      case 'session_history_changed': {
        const now = Date.now()
        const last = historyChangedReloadAt.get(sessionId) ?? 0
        if (now - last < 1000) break
        historyChangedReloadAt.set(sessionId, now)
        const st = get().sessions[sessionId]
        if (!st || st.historyLoaded !== true) break
        if (isSessionUiBusy(st.chatState)) {
          dirtyMidTurnSessions.add(sessionId)
          break
        }
        void get().reloadHistory(sessionId)
        break
      }
      case 'todo_snapshot': {
        if (msg.sessionId && msg.sessionId !== sessionId) break
        const todos = Array.isArray(msg.todos) ? msg.todos : []
        const mapped = todos.map((t) => ({
          id: String((t as { id?: unknown }).id ?? ''),
          content: String((t as { content?: unknown }).content ?? ''),
          status: String((t as { status?: unknown }).status ?? 'pending'),
          activeForm: (t as { activeForm?: string }).activeForm,
        }))
        useCLITaskStore.getState().setTasksFromTodos(mapped, sessionId)
        break
      }
      case 'usage_updated': {
        const cost = typeof msg.costUsd === 'number' ? msg.costUsd : 0
        const belongsToThisSession = !!msg.sessionId && msg.sessionId === sessionId
        if (cost > 0 && belongsToThisSession) {
          update((s) => ({
            cumulativeCostUsd: (s.cumulativeCostUsd ?? 0) + cost,
          }))
        }
        import('../stores/usageStore').then(({ useUsageStore }) => {
          void useUsageStore.getState().fetch().catch(() => {})
        }).catch(() => {})
        break
      }
      case 'buddy_event': {
        const event = msg.event
        const greeting = msg.greeting
        const showNotifications = msg.showNotifications
        void import('../stores/buddyStore')
          .then(({ useBuddyStore }) => {
            useBuddyStore.getState().applyEvent(event, greeting, showNotifications)
          })
          .catch(() => {})
        break
      }
      case 'system_notification': {
        if (msg.subtype === 'ws_reconnecting') {
          set((s) => ({
            sessions: updateSessionIn(s.sessions, sessionId, (sess) =>
              sess.connectionState === 'connected' ||
              sess.connectionState === 'connecting'
                ? { connectionState: 'reconnecting' }
                : {},
            ),
          }))
          break
        }
        if (
          msg.subtype === 'ws_handler_error' ||
          msg.subtype === 'ws_frame_gap' ||
          msg.subtype === 'stream_lagged' ||
          msg.subtype === 'stream_replay_partial'
        ) {
          const cur = get().sessions[sessionId]
          if (cur && isSessionUiBusy(cur.chatState)) {
            dirtyMidTurnSessions.add(sessionId)
          } else {
            void get().reloadHistory(sessionId)
          }
          break
        }
        if (msg.subtype === 'agent_plan_mode_reset') {
          const current = get().sessions[sessionId]
          if (current) {
            rememberResetPlanEntries(
              sessionId,
              current.messages.flatMap((m) =>
                m.type === 'tool_use' && m.toolName === 'enter_plan_mode' && m.toolUseId
                  ? [m.toolUseId]
                  : [],
              ),
            )
            agentPlanModeCache.delete(current.messages)
            update((s) => ({
              messages: s.messages.slice(),
              agentPlanResetNonce: (s.agentPlanResetNonce ?? 0) + 1,
            }))
          }
          break
        }
        if (msg.subtype === 'ws_unreachable') {
          dirtyMidTurnSessions.delete(sessionId)
          continuationPrefixBySession.delete(sessionId)
          update((s) => {
            const merged = flushPendingDeltaIntoStreaming(sessionId, s.streamingText)
            const baseMessages = settleInFlightTools(
              sessionId,
              resolveDanglingPlanCards(
                merged.trim()
                  ? appendAssistantTextMessage(sealThinkingForSession(sessionId, s), merged, Date.now(), undefined, echoDedupOptions(sessionId))
                  : sealThinkingForSession(sessionId, s),
              ),
            )
            return {
              connectionState: 'disconnected',
              messages: baseMessages,
              streamingText: '',
              chatState: 'idle',
              ...NO_ACTIVE_THINKING,
              ...inFlightToolsPatch(s, NO_IN_FLIGHT_TOOLS),
              providerRetry: null,
            }
          })
          useTabStore.getState().updateTabStatus(sessionId, 'idle')
          useUIStore.getState().addToast({
            type: 'error',
            message: t('chat.connectionLost'),
            duration: 10000,
            sessionId,
            action: {
              label: t('chat.reconnect'),
              onClick: () => {
                get().connectToSession(sessionId, { force: true })
              },
            },
          })
          break
        }
        if (msg.subtype === 'slash_command_result') {
          const data =
            msg.data && typeof msg.data === 'object'
              ? (msg.data as Record<string, unknown>)
              : null
          const success = data?.success !== false
          const text =
            typeof msg.message === 'string' && msg.message.length > 0
              ? msg.message
              : success
                ? 'Command executed.'
                : 'Command failed.'
          update((s) => ({
            messages: success
              ? appendAssistantTextMessage(s.messages, text, Date.now(), undefined, echoDedupOptions(sessionId))
              : [
                  ...s.messages,
                  {
                    id: nextId(),
                    type: 'error',
                    message: text,
                    code: 'SLASH_COMMAND_FAILED',
                    timestamp: Date.now(),
                  },
                ],
            chatState: 'idle',
            streamingText: '',
            statusVerb: '',
            planningPhaseAction: '',
            planningPhaseDetail: '',
            ...inFlightToolsPatch(s, NO_IN_FLIGHT_TOOLS),
          }))
          useTabStore.getState().updateTabStatus(sessionId, 'idle')
          break
        }
        if (msg.subtype === 'status_detail') {
          const text =
            typeof msg.message === 'string' && msg.message.length > 0 ? msg.message : ''
          if (text) {
            update((s) => ({
              planningPhaseDetail: text,
              planningPhaseAction: s.planningPhaseAction,
            }))
          }
          break
        }
        const level = (msg as { level?: 'info' | 'warning' | 'error' }).level
        if (level === 'warning' || level === 'error') {
          const text =
            typeof msg.message === 'string' && msg.message.length > 0
              ? msg.message
              : `[${msg.subtype}]`
          import('../stores/uiStore').then(({ useUIStore }) => {
            useUIStore.getState().addToast({
              type: level,
              message: text,
              duration: level === 'error' ? 8000 : 5000,
            })
          }).catch(() => {})
        }

        if (
          msg.subtype === 'runtime_config_updated' ||
          msg.subtype === 'runtime_config_apply_failed'
        ) {
          const requestId =
            typeof msg.data === 'object' &&
            msg.data !== null &&
            'requestId' in msg.data &&
            typeof msg.data.requestId === 'string'
              ? msg.data.requestId
              : null
          if (requestId) {
            import('../api/websocket').then(({ wsManager }) => {
              wsManager.notifyRuntimeConfigUpdated(
                sessionId,
                requestId,
                msg.subtype === 'runtime_config_updated',
              )
            }).catch(() => {})
          }
        }

        if (
          msg.subtype === 'coding_mode_confirm_required' &&
          msg.data &&
          typeof msg.data === 'object'
        ) {
          const data = msg.data as Record<string, unknown>
          const mode = typeof data.mode === 'string' ? (data.mode as CodingModeId) : undefined
          const scope = data.scope === 'global' ? 'global' : 'session'
          const from = typeof data.from === 'string' ? data.from : undefined
          const targetSessionId =
            typeof data.sessionId === 'string' && data.sessionId.length > 0
              ? data.sessionId
              : sessionId
          if (mode) {
            clearPendingSessionMode(targetSessionId)
            set({
              pendingSessionCodingMode: {
                sessionId: targetSessionId,
                mode,
                scope,
                from,
              },
            })
          }
          break
        }

        if (msg.subtype === 'coding_mode_updated' && msg.data && typeof msg.data === 'object') {
          const data = msg.data as Record<string, unknown>
          const mode = typeof data.mode === 'string' ? data.mode : undefined
          const permissionMode = parsePermissionMode(data.permissionMode)
          if (typeof data.sessionId === 'string' && data.sessionId !== sessionId) break
          const isSnapshot = data.snapshot === true
          if (!isSnapshot) acceptPendingPlanStart()
          if (mode && get().sessions[sessionId]) {
            sessionModeLoads.delete(sessionId)
            if (!isSnapshot) clearPendingSessionMode(sessionId)
            set((s) => {
              const nextModes = { ...s.sessionCodingMode }
              const nextResolved = { ...s.sessionAutoResolvedMode }
              const nextReasons = { ...s.sessionAutoRouteReason }
              if (data.codingModeScope === 'global' && mode !== 'auto') {
                delete nextModes[sessionId]
              } else {
                nextModes[sessionId] = mode as CodingModeId
              }
              if (mode !== 'auto' || isSnapshot) {
                delete nextResolved[sessionId]
                delete nextReasons[sessionId]
              }
              return {
                ...(permissionMode
                  ? { sessions: updateSessionIn(s.sessions, sessionId, () => ({ permissionMode })) }
                  : {}),
                sessionCodingMode: nextModes,
                sessionAutoResolvedMode: nextResolved,
                sessionAutoRouteReason: nextReasons,
              }
            })
          }
          if (mode && permissionMode && data.scope === 'global' && !isSnapshot) {
            useSettingsStore.getState().applyCodingMode(mode as CodingModeId, permissionMode)
          }
        }
        if (
          msg.subtype === 'coding_mode_auto_resolved' &&
          msg.data &&
          typeof msg.data === 'object'
        ) {
          const data = msg.data as Record<string, unknown>
          if (typeof data.sessionId === 'string' && data.sessionId !== sessionId) break
          const resolved = typeof data.mode === 'string' ? (data.mode as CodingModeId) : undefined
          const reasonRaw =
            typeof data.reason === 'string'
              ? data.reason
              : typeof data.routeReason === 'string'
                ? data.routeReason
                : ''
          const reason = reasonRaw.trim()
          const permissionMode = parsePermissionMode(data.permissionMode)
          if (resolved && get().sessions[sessionId]) {
            set((s) => {
              const nextReasons = { ...s.sessionAutoRouteReason }
              if (reason) nextReasons[sessionId] = reason
              else delete nextReasons[sessionId]
              return {
                ...(permissionMode ? { sessions: updateSessionIn(s.sessions, sessionId, () => ({ permissionMode })) } : {}),
                sessionAutoResolvedMode: {
                  ...s.sessionAutoResolvedMode,
                  [sessionId]: resolved,
                },
                sessionAutoRouteReason: nextReasons,
              }
            })
          }
        }
        if (msg.subtype === 'permission_mode_updated' && msg.data && typeof msg.data === 'object') {
          const data = msg.data as Record<string, unknown>
          const permissionMode = parsePermissionMode(data.mode)
          if (!permissionMode) break
          if (data.scope === 'global') {
            useSettingsStore.getState().applyPermissionMode(permissionMode)
          } else if (data.sessionId === undefined || data.sessionId === sessionId) {
            update(() => ({ permissionMode }))
          }
        }

        if (msg.subtype === 'slash_commands' && Array.isArray(msg.data)) {
          update(() => ({ slashCommands: msg.data as Array<{ name: string; description: string }> }))
        }

        if (msg.subtype === 'resource_wait_started' && msg.data && typeof msg.data === 'object') {
          const data = msg.data as Record<string, unknown>
          const kindRaw = typeof data.kind === 'string' ? data.kind : ''
          const kind: ResourceWaitKind =
            kindRaw === 'file' || kindRaw === 'shell' || kindRaw === 'browser'
              ? (kindRaw as ResourceWaitKind)
              : 'file'
          const target = typeof data.target === 'string' ? data.target : ''
          const holderSessionId =
            typeof data.holderSessionId === 'string' ? data.holderSessionId : ''
          const holderTitle =
            typeof data.holderTitle === 'string' ? data.holderTitle : holderSessionId
          update((session) => {
            const existing = session.pendingResourceWaits ?? []
            const filtered = existing.filter(
              (w) => !(w.kind === kind && w.target === target),
            )
            const next: PendingResourceWait = {
              id: `${kind}:${target}:${Date.now().toString(36)}`,
              kind,
              target,
              holderSessionId,
              holderTitle,
              startedAt: Date.now(),
            }
            return { pendingResourceWaits: [...filtered, next] }
          })
        }

        if (msg.subtype === 'resource_wait_resolved' && msg.data && typeof msg.data === 'object') {
          const data = msg.data as Record<string, unknown>
          const kind = typeof data.kind === 'string' ? data.kind : ''
          const target = typeof data.target === 'string' ? data.target : ''
          update((session) => {
            const existing = session.pendingResourceWaits ?? []
            const filtered = existing.filter(
              (w) => !(w.kind === kind && w.target === target),
            )
            if (filtered.length === existing.length) return session
            return { pendingResourceWaits: filtered }
          })
        }

        if (msg.subtype === 'mcp_servers_updated') {
          import('../stores/mcpStore').then((mod) => {
            const store = mod.useMcpStore?.getState?.()
            if (store && typeof store.fetchServers === 'function') {
              void store.fetchServers()
            }
          }).catch(() => {})
        }

        if (msg.subtype === 'debug_pii_stats' && msg.data && typeof msg.data === 'object') {
          applyDebugPiiStatsDelta(update, msg.data as Record<string, unknown>)
        }

        if (msg.subtype === 'task_notification' && msg.data && typeof msg.data === 'object') {
          const data = msg.data as Record<string, unknown>
          const toolUseId =
            typeof data.tool_use_id === 'string' && data.tool_use_id.trim()
              ? data.tool_use_id
              : null
          const taskStatus = data.status
          if (
            toolUseId &&
            (taskStatus === 'completed' ||
              taskStatus === 'failed' ||
              taskStatus === 'stopped')
          ) {
            update((session) => ({
              agentTaskNotifications: {
                ...session.agentTaskNotifications,
                [toolUseId]: {
                  taskId:
                    typeof data.task_id === 'string' && data.task_id.trim()
                      ? data.task_id
                      : toolUseId,
                  toolUseId,
                  status: taskStatus,
                  summary:
                    typeof data.summary === 'string' && data.summary.trim()
                      ? data.summary
                      : undefined,
                  outputFile:
                    typeof data.output_file === 'string' && data.output_file.trim()
                      ? data.output_file
                      : undefined,
                },
              },
            }))
          }
        }

        if (msg.subtype === 'file_edit' && msg.data && typeof msg.data === 'object') {
          const data = msg.data as Record<string, unknown>
          const path = typeof data.path === 'string' ? data.path : ''
          const additions = typeof data.additions === 'number' ? data.additions : 0
          const deletions = typeof data.deletions === 'number' ? data.deletions : 0
          const editBatchId =
            typeof data.editBatchId === 'string' ? data.editBatchId : null
          const now = Date.now()
          const diffStr = typeof data.diff === 'string' ? data.diff : null
          const explicitToolUseId =
            typeof data.toolUseId === 'string' && data.toolUseId
              ? data.toolUseId
              : typeof data.tool_use_id === 'string' && data.tool_use_id
                ? data.tool_use_id
                : undefined
          update((s) => {
            const sealed = sealThinkingForSession(sessionId, s)
            const toolUseId = explicitToolUseId ?? resolveEditingToolUseId(sealed, path)
            const messages: UIMessage[] = [
              ...sealed,
              {
                id: nextId(),
                type: 'file_edit' as const,
                path,
                additions,
                deletions,
                diff: diffStr,
                editBatchId,
                timestamp: now,
                ...(toolUseId ? { toolUseId } : {}),
              },
            ]
            return {
              messages,
              pendingEdits: path
                ? mergePendingEdit(s.pendingEdits, {
                    path,
                    additions,
                    deletions,
                    editBatchId,
                    timestamp: now,
                  })
                : s.pendingEdits,
            }
          })
          if (path) {
            void import('./reviewPanelStore').then((m) => {
              m.useReviewPanelStore.getState().notifyFileEdit(sessionId)
            })
          }
        }

        if (msg.subtype === 'command_preview' && msg.data && typeof msg.data === 'object') {
          const data = msg.data as Record<string, unknown>
          update((s) => ({
            messages: [
              ...sealThinkingForSession(sessionId, s),
              {
                id: nextId(),
                type: 'command_preview' as const,
                toolName: typeof data.toolName === 'string' ? data.toolName : 'unknown',
                input: data.input ?? null,
                timestamp: Date.now(),
              },
            ],
          }))
        }

        if (msg.subtype === 'subagent_chunk' && msg.data && typeof msg.data === 'object') {
          const data = msg.data as Record<string, unknown>
          const agentId = typeof data.agentId === 'string' ? data.agentId : 'sub'
          const delta = typeof data.delta === 'string' ? data.delta : ''
          const chunkKind = typeof data.kind === 'string' ? data.kind : 'Chunk'
          const taskId = typeof data.taskId === 'string' ? data.taskId : undefined
          const parentFromFrame =
            typeof data.parentToolUseId === 'string' && data.parentToolUseId.trim()
              ? data.parentToolUseId
              : undefined
          enqueueSubagentChunk(sessionId, {
            agentId,
            chunkKind,
            taskId,
            parentFromFrame,
            delta,
          })
        }

        if (!KNOWN_SYSTEM_NOTIFICATION_SUBTYPES.has(msg.subtype) && level !== 'warning' && level !== 'error') {
          if (import.meta.env?.DEV) {
            console.debug(
              '[chatStore] unhandled system_notification subtype',
              msg.subtype,
            )
          }
        }
        break
      }
      case 'pong':
        break
      case 'debug_pii_stats': {
        applyDebugPiiStatsDelta(update, msg as unknown as Record<string, unknown>)
        break
      }
      case 'debug_submode_set': {
        const m = msg as unknown as {
          submode?: string
          params?: Record<string, unknown>
        }
        if (m.submode) {
          useDebugStore
            .getState()
            .applyServerConfirmed(sessionId, m.submode, m.params ?? {})
        }
        break
      }
      case 'plan_execution_rejected': {
        const pending = pendingPlanStartsBySession.get(sessionId)
        pendingPlanStartsBySession.delete(sessionId)
        const planPath = (typeof msg.planPath === 'string' && msg.planPath) || pending?.planPath || ''
        const busy = msg.reason === 'busy'
        update((s) => {
          let switchIdx = -1
          if (pending?.switchMessageId) {
            const switchId = pending.switchMessageId
            switchIdx = s.messages.findIndex(
              (m) => m.id === switchId && m.type === 'mode_switch_card',
            )
          }
          if (switchIdx < 0 && planPath) {
            for (let i = s.messages.length - 1; i >= 0; i--) {
              const m = s.messages[i]!
              if (m.type === 'mode_switch_card' && m.planPath === planPath && m.awaitingStart) {
                switchIdx = i
                break
              }
            }
          }
          const messages = s.messages.map((m, i): UIMessage => {
            if (i === switchIdx && m.type === 'mode_switch_card') {
              return { ...m, status: 'pending', awaitingStart: false }
            }
            if (planPath && matchesHandoffPath(m, planPath) && m.pendingHydration) {
              return { ...m, pendingHydration: false }
            }
            return m
          })
          return busy
            ? { messages }
            : { messages, chatState: 'idle', planningPhaseStartedAt: null }
        })
        if (!busy) {
          const name = planPath.split(/[\\/]/).pop() || planPath
          useUIStore.getState().addToast({
            type: 'error',
            message:
              msg.reason === 'missing_plan'
                ? t('plan.startRejectedMissing', { name })
                : t('plan.startRejectedEmptyPath'),
            duration: 6000,
          })
        }
        break
      }
      case 'workspace_busy': {
        const requeuedContent = (() => {
          const drained = takeLastDrainedItem(sessionId)
          if (drained) {
            requeueRejectedItem(drained)
            return (
              drained.options?.displayContent?.trim() || drained.content.trim()
            )
          }
          const direct = takeLastDirectSend(sessionId)
          if (direct) {
            useWorkspaceQueueStore
              .getState()
              .enqueue(sessionId, direct.content, direct.attachments, {
                displayContent: direct.displayContent,
                hiddenPrompt: direct.hiddenPrompt,
                skillTag: direct.skillTag,
              })
            return direct.displayContent?.trim() || direct.content.trim()
          }
          return null
        })()
        let fallbackClientMsgId: string | null = null
        if (!requeuedContent) {
          const currentMessages = get().sessions[sessionId]?.messages ?? []
          for (let i = currentMessages.length - 1; i >= 0; i--) {
            const m = currentMessages[i]
            if (m && m.type === 'user_text' && m.pending === true && m.clientMsgId) {
              fallbackClientMsgId = m.clientMsgId
              useWorkspaceQueueStore
                .getState()
                .enqueue(sessionId, m.content, m.attachments as AttachmentRef[] | undefined, {})
              break
            }
          }
        }
        useUIStore.getState().addToast({
          type: 'warning',
          message: t('wsManager.workspaceBusyToast'),
          duration: 4000,
        })
        update((session) => {
          let messages = sealThinkingForSession(sessionId, session)
          const pendingText = `${session.streamingText}${consumePendingDelta(sessionId)}`
          if (pendingText.trim()) {
            messages = appendAssistantTextMessage(
              messages,
              pendingText,
              Date.now(),
              undefined,
              echoDedupOptions(sessionId),
            )
          }
          if (requeuedContent || fallbackClientMsgId) {
            for (let i = messages.length - 1; i >= 0; i--) {
              const m = messages[i]
              if (
                m &&
                m.type === 'user_text' &&
                (fallbackClientMsgId
                  ? m.clientMsgId === fallbackClientMsgId
                  : m.content === requeuedContent)
              ) {
                if (m.clientMsgId) {
                  wsManager.confirmUserMessage(sessionId, m.clientMsgId)
                }
                const next = messages.slice()
                next.splice(i, 1)
                messages = next
                break
              }
            }
          }
          return {
            messages,
            chatState: 'idle',
            stopRequested: false,
            statusVerb: '',
            planningPhaseAction: '',
            planningPhaseDetail: '',
            streamingText: '',
            ...NO_ACTIVE_THINKING,
            ...inFlightToolsPatch(session, NO_IN_FLIGHT_TOOLS),
          }
        })
        break
      }
      case 'lsp_diagnostics':
      case 'lsp_install_progress':
      case 'lsp_server_status':
        useLspStore.getState().handleBroadcastEvent(msg as LspBroadcastEvent)
        break
      case 'persist_lag': {
        useUIStore.getState().addToast({
          type: 'error',
          message: t('chat.persistLag'),
          duration: 8000,
          sessionId,
        })
        break
      }
      case 'approval_rules_updated': {
        if (typeof window !== 'undefined') {
          window.dispatchEvent(new CustomEvent('sen:approval-rules-updated', { detail: msg }))
        }
        const reason = typeof msg.error === 'string' ? msg.error.trim() : ''
        if (reason) {
          const sessionFallback = Array.isArray(msg.rules) && msg.rules.length > 0
          useUIStore.getState().addToast({
            type: sessionFallback ? 'warning' : 'error',
            message: sessionFallback
              ? t('chat.approvalRuleSessionFallback', { reason })
              : t('chat.approvalRuleNotSaved', { reason }),
            duration: 8000,
            sessionId,
          })
        }
        break
      }
      default: {
        if (import.meta.env?.DEV) {
          console.debug(
            '[chatStore] unhandled ws message type',
            (msg as { type?: unknown }).type,
          )
        }
        break
      }
    }

    if (commitsTurnTranscript(msg)) {
      sealThinkingForCommit(sessionId)
      continuationPrefixBySession.delete(sessionId)
      commitRollbackLedger(sessionId)
    } else if (endsTurnTranscript(msg)) {
      rollbackLedgerBySession.delete(sessionId)
    }
  },
}))

type AssistantHistoryBlock = {
  type: string
  text?: string
  thinking?: string

  started_at_ms?: number
  completed_at_ms?: number
  name?: string
  id?: string
  input?: unknown

  path?: string
  additions?: number
  deletions?: number
  diff?: string | null
  edit_batch_id?: string | null
  tool_use_id?: string | null

  tool_name?: string

  coding_mode?: string
  coding_mode_auto?: boolean
  debug_submode?: string

  mode?: string | null
  reason?: string
  detail?: string

  tokens_before?: number
  tokens_after?: number

  agent_id?: string
  kind?: string
  delta?: string
  task_id?: string
  parent_tool_use_id?: string

  worker_id?: string
  payload?: unknown

  plan_path?: string
  target_mode?: string
  handoff_kind?: string
  status?: string
  resume?: boolean

  title?: string
  todos?: unknown

  message?: string
  code?: string

  timestamp_ms?: number
}
type UserHistoryBlock = { type: string; text?: string; tool_use_id?: string; content?: unknown; is_error?: boolean; meta?: unknown; source?: { data?: string }; mimeType?: string; media_type?: string; name?: string }

function coerceHistoryJsonContent(content: unknown): unknown {
  if (typeof content !== 'string') return content
  const s = content.trim()
  if (s.length < 2) return content
  const c0 = s.charCodeAt(0)
  if (c0 !== 91 && c0 !== 123) return content
  try {
    return JSON.parse(s)
  } catch {
    return content
  }
}

function userHistoryBlocksFromContent(content: unknown): UserHistoryBlock[] | null {
  const value = coerceHistoryJsonContent(content)
  if (Array.isArray(value)) return value as UserHistoryBlock[]
  if (value && typeof value === 'object') {
    const obj = value as Record<string, unknown>
    if (typeof obj.type === 'string') return [obj as unknown as UserHistoryBlock]
  }
  return null
}

const assistantBlocksCache = new WeakMap<object, AssistantHistoryBlock[]>()

function assistantBlocksFromMessage(msg: MessageEntry): AssistantHistoryBlock[] {
  if (msg.type !== 'assistant' && msg.type !== 'tool_use') return []
  const cached = assistantBlocksCache.get(msg)
  if (cached) return cached
  const blocks = normalizeAssistantHistoryContent(msg.content) ?? []
  assistantBlocksCache.set(msg, blocks)
  return blocks
}

function thinkingTextFromBlock(block: AssistantHistoryBlock): string {
  if (typeof block.thinking === 'string' && block.thinking.trim()) return block.thinking
  if (block.type === 'thinking' && typeof block.text === 'string' && block.text.trim()) return block.text
  return ''
}

function parseToolCallArguments(raw: unknown): unknown {
  if (raw == null) return {}
  if (typeof raw === 'string') {
    try {
      return JSON.parse(raw)
    } catch {
      return {}
    }
  }
  return raw
}

function reasoningTextFromEnvelope(obj: Record<string, unknown>): string {
  const keys = ['reasoning_content', 'reasoning', 'thinking', 'thinking_content', 'chain_of_thought']
  for (const key of keys) {
    const text = extractTextFromRawContent(obj[key])
    if (text.trim()) return text
  }
  return ''
}

function normalizeAssistantHistoryContent(content: unknown): AssistantHistoryBlock[] | null {
  const value = coerceHistoryJsonContent(content)
  if (Array.isArray(value)) return value as AssistantHistoryBlock[]
  if (!value || typeof value !== 'object') return null
  const obj = value as Record<string, unknown>
  if (typeof obj.type === 'string') return [obj as unknown as AssistantHistoryBlock]
  const blocks: AssistantHistoryBlock[] = []
  const reasoning = reasoningTextFromEnvelope(obj)
  if (reasoning.trim()) {
    blocks.push({ type: 'thinking', thinking: reasoning })
  }
  if (typeof obj.content === 'string' && obj.content.trim()) {
    blocks.push({ type: 'text', text: obj.content })
  } else {
    const nestedText = extractTextFromRawContent(obj.content)
    if (nestedText.trim()) {
      blocks.push({ type: 'text', text: nestedText })
    }
  }
  const calls = Array.isArray(obj.tool_calls) ? obj.tool_calls : []
  for (const call of calls) {
    if (!call || typeof call !== 'object') continue
    const c = call as Record<string, unknown>
    const name = typeof c.name === 'string' ? c.name : ''
    const id = typeof c.id === 'string' ? c.id : ''
    if (!name) continue
    blocks.push({
      type: 'tool_use',
      name,
      id,
      input: parseToolCallArguments(c.input ?? c.arguments),
    })
  }
  return blocks.length > 0 ? blocks : null
}

function isTeammateMessage(text: string): boolean {
  return text.includes('<teammate-message') && text.includes('</teammate-message>')
}

const TEAMMATE_CONTENT_REGEX = /<teammate-message\s+teammate_id="([^"]+)"[^>]*>\n?([\s\S]*?)\n?<\/teammate-message>/g

function extractVisibleTeammateMessageContents(text: string): string[] {
  const contents: string[] = []

  for (const match of text.matchAll(TEAMMATE_CONTENT_REGEX)) {
    const content = match[2]?.trim()
    if (!content) continue

    if (content.startsWith('{') && content.endsWith('}')) {
      try {
        const parsed = JSON.parse(content) as Record<string, unknown>
        if (typeof parsed.type === 'string' && AGENT_LIFECYCLE_TYPES.has(parsed.type)) {
          continue
        }
      } catch {

      }
    }

    contents.push(content)
  }

  return contents
}

function pushAssistantHistoryText(
  messages: UIMessage[],
  content: string,
  timestamp: number,
  model?: string,
  superseded?: boolean,
): void {
  if (!content.trim()) return

  const last = messages[messages.length - 1]
  if (last?.type === 'assistant_text' && !!last.superseded === !!superseded) {
    const merged = mergeAssistantTextContent(last.content, content, true)
    if (merged === null) {
      if (model && !last.model) last.model = model
      return
    }
    last.content = merged
    if (model && !last.model) last.model = model
    return
  }

  messages.push({
    id: nextId(),
    type: 'assistant_text',
    content,
    timestamp,
    ...(model ? { model } : {}),
    ...(superseded ? { superseded: true } : {}),
  })
}

type HistoryMappingOptions = {
  includeTeammateMessages?: boolean
}

export function reconstructAgentNotifications(messages: MessageEntry[]): Record<string, AgentTaskNotification> {

  const agentNameToToolUseId = new Map<string, string>()

  for (const msg of messages) {
    const historyBlocks = assistantBlocksFromMessage(msg)
    if (historyBlocks.length > 0) {
      for (const block of historyBlocks) {
        if (block.type === 'tool_use' && block.name === 'Agent' && block.id) {
          const input = block.input as Record<string, unknown> | undefined
          const name = input?.name as string | undefined

          if (name && !agentNameToToolUseId.has(name)) agentNameToToolUseId.set(name, block.id)
        }
      }
    }
  }

  if (agentNameToToolUseId.size === 0) return {}

  const teammateContent = new Map<string, string>()
  for (const msg of messages) {
    if (msg.type !== 'user') continue
    const userBlocks = userHistoryBlocksFromContent(msg.content)
    const text = userBlocks
      ? userBlocks
          .filter((b) => b.type === 'text' && b.text)
          .map((b) => b.text ?? '')
          .filter((t) => t.length > 0)
          .join('\n')
      : typeof msg.content === 'string'
        ? msg.content
        : extractTextFromRawContent(msg.content)
    if (!text.includes('<teammate-message')) continue
    for (const match of text.matchAll(TEAMMATE_CONTENT_REGEX)) {
      if (match[1] && match[2]) {
        const content = match[2].trim()

        if (content.startsWith('{') && content.endsWith('}')) {
          try {
            const parsed = JSON.parse(content) as Record<string, unknown>
            if (typeof parsed.type === 'string' && AGENT_LIFECYCLE_TYPES.has(parsed.type)) continue
          } catch {  }
        }

        if (!teammateContent.has(match[1])) {
          teammateContent.set(match[1], content)
        }
      }
    }
  }

  const notifications: Record<string, AgentTaskNotification> = {}
  for (const [name, toolUseId] of agentNameToToolUseId) {
    const content = teammateContent.get(name)
    if (content) {
      notifications[toolUseId] = {
        taskId: toolUseId,
        toolUseId,
        status: 'completed',
        summary: content,
      }
    }
  }

  return notifications
}

type PlanProgressTodo = {
  id: string
  content: string
  status: 'pending' | 'in_progress' | 'completed' | 'cancelled'
  notes?: string | null
}

export function normalizePlanProgressTodos(raw: unknown): PlanProgressTodo[] {
  if (!Array.isArray(raw)) return []
  const out: PlanProgressTodo[] = []
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue
    const obj = item as Record<string, unknown>
    const content = typeof obj.content === 'string' ? obj.content : ''
    if (!content) continue
    const statusRaw = typeof obj.status === 'string' ? obj.status : 'completed'
    const status: PlanProgressTodo['status'] =
      statusRaw === 'pending' ||
      statusRaw === 'in_progress' ||
      statusRaw === 'completed' ||
      statusRaw === 'cancelled'
        ? statusRaw
        : 'completed'
    out.push({
      id: typeof obj.id === 'string' && obj.id ? obj.id : `s${out.length + 1}`,
      content,
      status,
      notes: typeof obj.notes === 'string' ? obj.notes : null,
    })
  }
  return out
}

function deriveHandoffKindFromPath(planPath: string): 'plan' | 'curator' {
  const norm = (planPath || '').replace(/\\/g, '/')
  return isCuratorDocumentPath(norm) || norm.endsWith('impl_blueprint.md') ? 'curator' : 'plan'
}

export function makePlanProgressCard(args: {
  id: string
  planPath: string
  title: string
  todos: unknown
  timestamp: number
  handoffKind?: 'plan' | 'curator'
}): Extract<UIMessage, { type: 'plan_progress' }> {
  const handoffKind = args.handoffKind ?? deriveHandoffKindFromPath(args.planPath)
  return {
    id: args.id,
    type: 'plan_progress',
    timestamp: args.timestamp,
    planPath: args.planPath,
    title: args.title || (handoffKind === 'curator' ? 'Curator' : 'Plan'),
    todos: normalizePlanProgressTodos(args.todos),
    handoffKind,
  }
}

export function rawIndexFromMessageId(id: string): number | null {
  if (id.startsWith('msg-')) return null
  const base = id.includes(':') ? id.slice(0, id.indexOf(':')) : id
  const dash = base.lastIndexOf('-')
  if (dash < 0 || dash === base.length - 1) return null
  const tail = base.slice(dash + 1)
  if (!/^\d{1,9}$/.test(tail)) return null
  const n = Number.parseInt(tail, 10)
  return Number.isFinite(n) ? n : null
}

export async function mapHistoryMessagesToUiMessages(
  messages: MessageEntry[],
  options?: HistoryMappingOptions,
): Promise<UIMessage[]> {
  const includeTeammateMessages = options?.includeTeammateMessages === true
  const uiMessages: UIMessage[] = []
  const deferredPlanUpdates = new Map<
    string,
    {
      kind: 'plan' | 'curator'
      cardId: string
      action: 'set' | 'update'
      toolName: string
      input: unknown
      timestamp: number
      id: string
      parentToolUseId?: string
      superseded: boolean
      modeFields: ToolModeFields
    }
  >()
  const inlinedUpdatePlanIds = new Set<string>()
  const blockedToolUseIds = new Set<string>()
  for (const entry of messages) {
    for (const block of assistantBlocksFromMessage(entry)) {
      if (
        block.type === 'tool_blocked' &&
        typeof block.tool_use_id === 'string' &&
        block.tool_use_id
      ) {
        blockedToolUseIds.add(block.tool_use_id)
      }
    }
  }
  let liveUserCount = 0
  let processedEntries = 0

  for (const msg of messages) {
    if (++processedEntries % 60 === 0) await yieldToMainThread()
    const timestamp = new Date(msg.timestamp).getTime()
    const tombstoned = msg.tombstoned === true
    const sup = tombstoned ? { superseded: true } : {}
    if (msg.type === 'user') {
      const coercedUser = coerceHistoryJsonContent(msg.content)
      if (typeof coercedUser === 'string') {
      const userText = typeof msg.content === 'string' ? msg.content : coercedUser
      if (isTeammateMessage(userText) && userText.trimStart().startsWith('<teammate-message')) {
        if (!includeTeammateMessages) continue
        const teammateContents = extractVisibleTeammateMessageContents(userText)
        if (teammateContents.length === 0) continue
        uiMessages.push({
          id: msg.id || nextId(),
          type: 'user_text',
          content: teammateContents.join('\n\n'),
          timestamp,
          ...(tombstoned ? {} : { userMessageIndex: msg.userMessageIndex ?? liveUserCount }),
          ...sup,
        })
        if (!tombstoned) liveUserCount++
        continue
      }
      const parsedAsk = tryParseAskResponseUserText(userText)
      if (parsedAsk) {
        uiMessages.push({
          id: msg.id || nextId(),
          type: 'plan_question_answers',
          timestamp,
          items: parsedAsk.items,
          ...(parsedAsk.details ? { details: parsedAsk.details } : {}),
          ...sup,
        })
        if (!tombstoned) liveUserCount++
        continue
      }
      const displayOverride = msg.displayContent?.trim()
      const legacyBrief = displayOverride
        ? null
        : extractDisplayBriefFromTaskEnvelope(userText)
      const persistedAttachments = mapPersistedAttachments(msg)
      uiMessages.push({
        id: msg.id || nextId(),
        type: 'user_text',
        content:
          displayOverride ||
          (legacyBrief ??
            stripAttachmentMarkersForDisplay(
              userText,
              !!persistedAttachments && persistedAttachments.length > 0,
            )),
        timestamp,
        ...(persistedAttachments ? { attachments: persistedAttachments } : {}),
        ...(msg.clientMsgId ? { clientMsgId: msg.clientMsgId } : {}),
        ...(tombstoned ? {} : { userMessageIndex: msg.userMessageIndex ?? liveUserCount }),
        ...sup,
      })
      if (!tombstoned) liveUserCount++
      continue
      }
    }
    if (msg.type === 'assistant' || msg.type === 'tool_use') {
      const historyBlocks = normalizeAssistantHistoryContent(msg.content)
      if (historyBlocks) {
      let blockSeq = 0
      const blockId = (): string => (msg.id ? `${msg.id}:${blockSeq++}` : nextId())
      for (const block of historyBlocks) {
        const thinkingText = thinkingTextFromBlock(block)
        if (block.type === 'thinking' && thinkingText) {
          const startedAt =
            typeof block.started_at_ms === 'number' && Number.isFinite(block.started_at_ms)
              ? block.started_at_ms
              : timestamp
          const completedAt =
            typeof block.completed_at_ms === 'number' && Number.isFinite(block.completed_at_ms)
              ? block.completed_at_ms
              : startedAt
          uiMessages.push({
            id: blockId(),
            type: 'thinking',
            content: thinkingText,
            timestamp,
            startedAt,
            completedAt,
            ...sup,
          })
        }
        else if (block.type === 'text' && block.text) pushAssistantHistoryText(uiMessages, block.text, timestamp, msg.model, tombstoned)
        else if (block.type === 'tool_use') {
          const blockToolName = block.name ?? 'unknown'
          const blockToolUseId = block.id ?? ''
          const blockInput = block.input
          if (blockToolUseId && blockedToolUseIds.has(blockToolUseId)) continue
          const blockModeFields = toolModeFields(
            block.coding_mode,
            block.coding_mode_auto,
            block.debug_submode,
          )
          if (isPlanSaveCall(blockToolName, blockInput)) {
            uiMessages.push({
              ...makePendingPlanCardFromUpdatePlan(blockInput, blockToolUseId),
              id: blockId(),
              timestamp,
              ...sup,
            })
          } else if (isExitPlanModeCall(blockToolName)) {
            uiMessages.push({
              ...makePendingPlanCardFromExitPlanMode(blockInput, blockToolUseId),
              id: blockId(),
              timestamp,
              ...sup,
            })
          } else if (isUpdatePlanSetCall(blockToolName, blockInput) || isUpdatePlanUpdateCall(blockToolName, blockInput)) {
            const target = blockToolUseId ? findUpdatePlanTarget(uiMessages) : null
            const targetCard = target ? uiMessages[target.idx] : undefined
            if (target && targetCard) {
              deferredPlanUpdates.set(blockToolUseId, {
                kind: target.kind,
                cardId: targetCard.id,
                action: isUpdatePlanSetCall(blockToolName, blockInput) ? 'set' : 'update',
                toolName: blockToolName,
                input: blockInput,
                timestamp,
                id: blockId(),
                parentToolUseId: msg.parentToolUseId,
                superseded: tombstoned,
                modeFields: blockModeFields,
              })
            } else {
              uiMessages.push({
                id: blockId(),
                type: 'tool_use',
                toolName: blockToolName,
                toolUseId: blockToolUseId,
                input: blockInput,
                timestamp,
                parentToolUseId: msg.parentToolUseId,
                ...blockModeFields,
                ...sup,
              })
            }
          } else {
            uiMessages.push({
              id: blockId(),
              type: 'tool_use',
              toolName: blockToolName,
              toolUseId: blockToolUseId,
              input: blockInput,
              timestamp,
              parentToolUseId: msg.parentToolUseId,
              ...blockModeFields,
              ...sup,
            })
          }
        }
        else if (block.type === 'file_edit' && typeof block.path === 'string') {
          const editToolUseId =
            (typeof block.tool_use_id === 'string' && block.tool_use_id) ||
            resolveEditingToolUseId(uiMessages, block.path)
          uiMessages.push({
            id: blockId(),
            type: 'file_edit',
            path: block.path,
            additions: typeof block.additions === 'number' ? block.additions : 0,
            deletions: typeof block.deletions === 'number' ? block.deletions : 0,
            diff: typeof block.diff === 'string' ? block.diff : null,
            editBatchId: typeof block.edit_batch_id === 'string' ? block.edit_batch_id : null,
            timestamp,
            ...(editToolUseId ? { toolUseId: editToolUseId } : {}),
            ...sup,
          })
        }
        else if (block.type === 'command_preview' && typeof block.tool_name === 'string') {
          uiMessages.push({
            id: blockId(),
            type: 'command_preview',
            toolName: block.tool_name,
            input: block.input ?? null,
            timestamp,
            ...sup,
          })
        }
        else if (block.type === 'subagent_chunk' && typeof block.agent_id === 'string') {
          uiMessages.push({
            id: blockId(),
            type: 'subagent_chunk',
            agentId: block.agent_id,
            delta: typeof block.delta === 'string' ? block.delta : '',
            chunkKind: typeof block.kind === 'string' ? block.kind : 'Chunk',
            taskId: typeof block.task_id === 'string' ? block.task_id : undefined,
            parentToolUseId: typeof block.parent_tool_use_id === 'string' ? block.parent_tool_use_id : undefined,
            timestamp,
            ...sup,
          })
        }
        else if (block.type === 'mode_switch') {
          const planPath = typeof block.plan_path === 'string' ? block.plan_path : ''
          const handoffKindRaw = typeof block.handoff_kind === 'string' ? block.handoff_kind : 'plan'
          const handoffKind: 'plan' | 'curator' =
            handoffKindRaw === 'curator' ? 'curator' : 'plan'
          if (
            block.resume === true &&
            uiMessages.some(
              (m) =>
                m.type === 'mode_switch_card' &&
                m.planPath === planPath &&
                (m.handoffKind ?? 'plan') === handoffKind,
            )
          ) {
            continue
          }
          const targetModeRaw = typeof block.target_mode === 'string' ? block.target_mode : 'agent'
          const statusRaw = typeof block.status === 'string' ? block.status : 'switched'
          const status: 'pending' | 'switched' | 'dismissed' =
            statusRaw === 'pending'
              ? 'pending'
              : statusRaw === 'dismissed'
                ? 'dismissed'
                : 'switched'
          uiMessages.push({
            id: blockId(),
            type: 'mode_switch_card',
            timestamp,
            planPath,
            targetMode: targetModeRaw as CodingModeId,
            status,
            handoffKind,
            ...(block.resume === true ? { resumed: true } : {}),
            ...sup,
          })
        }
        else if (block.type === 'plan_progress') {
          uiMessages.push({
            ...makePlanProgressCard({
              id: blockId(),
              planPath: typeof block.plan_path === 'string' ? block.plan_path : '',
              title: typeof block.title === 'string' ? block.title : 'Plan',
              todos: block.todos,
              timestamp,
            }),
            ...sup,
          })
        }
        else if (block.type === 'error' && typeof block.message === 'string') {
          uiMessages.push({
            id: blockId(),
            type: 'error',
            message: block.message,
            code: typeof block.code === 'string' ? block.code : 'TURN_FAILED',
            timestamp:
              typeof block.timestamp_ms === 'number' && Number.isFinite(block.timestamp_ms)
                ? block.timestamp_ms
                : timestamp,
            ...sup,
          })
        }
        else if (block.type === 'tool_blocked' && typeof block.tool_name === 'string') {
          const blockedReason = normalizeBlockedReason(
            typeof block.reason === 'string' ? block.reason : undefined,
          )
          const blockedMode = typeof block.mode === 'string' && block.mode ? block.mode : undefined
          const blockedDetail =
            typeof block.detail === 'string' && block.detail.trim() ? block.detail.trim() : ''
          const blockedToolUseId =
            typeof block.tool_use_id === 'string' && block.tool_use_id
              ? block.tool_use_id
              : undefined
          const blockedTool = {
            name: block.tool_name,
            ...(block.input !== undefined && block.input !== null ? { input: block.input } : {}),
            ...(blockedToolUseId ? { toolUseId: blockedToolUseId } : {}),
          }
          const previous = uiMessages[uiMessages.length - 1]
          if (
            previous &&
            previous.type === 'plan_mode_blocked' &&
            (previous.reason ?? 'plan') === blockedReason &&
            (previous.mode ?? '') === (blockedMode ?? '') &&
            !!previous.superseded === tombstoned
          ) {
            uiMessages[uiMessages.length - 1] = {
              ...previous,
              tools: [...previous.tools, blockedTool],
              ...(blockedDetail ? { detail: blockedDetail } : {}),
            }
          } else {
            uiMessages.push({
              id: blockId(),
              type: 'plan_mode_blocked',
              timestamp: finiteTimestamp(block.timestamp_ms, timestamp),
              tools: [blockedTool],
              ...(blockedMode ? { mode: blockedMode } : {}),
              reason: blockedReason,
              ...(blockedDetail ? { detail: blockedDetail } : {}),
              ...sup,
            })
          }
        }
        else if (block.type === 'context_compressed') {
          const tokensBefore = finiteTokenCount(block.tokens_before)
          const tokensAfter = finiteTokenCount(block.tokens_after)
          uiMessages.push({
            id: blockId(),
            type: 'context_compressed',
            timestamp: finiteTimestamp(block.timestamp_ms, timestamp),
            ...(tokensBefore !== undefined ? { tokensBefore } : {}),
            ...(tokensAfter !== undefined ? { tokensAfter } : {}),
            ...sup,
          })
        }
      }
      continue
      }
      if (msg.type === 'assistant') {
        const text =
          typeof msg.content === 'string'
            ? msg.content
            : extractTextFromRawContent(msg.content)
        if (text) pushAssistantHistoryText(uiMessages, text, timestamp, msg.model, tombstoned)
      }
      continue
    }
    if (msg.type === 'user' || msg.type === 'tool_result') {
      const mappedUserBlocks = userHistoryBlocksFromContent(msg.content)
      if (!mappedUserBlocks) {
        if (msg.type === 'user') {
          const fallbackText = (() => {
            if (typeof msg.content === 'string') return msg.content
            try {
              return JSON.stringify(msg.content, null, 2)
            } catch {
              return ''
            }
          })()
          if (fallbackText.trim()) {
            uiMessages.push({
              id: msg.id || nextId(),
              type: 'user_text',
              content: fallbackText,
              timestamp,
              ...(msg.clientMsgId ? { clientMsgId: msg.clientMsgId } : {}),
              ...(tombstoned ? {} : { userMessageIndex: msg.userMessageIndex ?? liveUserCount }),
              ...sup,
            })
            if (!tombstoned) liveUserCount++
          }
        }
        continue
      }
      let blockSeq = 0
      const blockId = (): string => (msg.id ? `${msg.id}:${blockSeq++}` : nextId())
      const textParts: string[] = []
      const attachments: UIAttachment[] = []
      for (const block of mappedUserBlocks) {
        if (block.type === 'text' && block.text && isTeammateMessage(block.text)) {
          if (!includeTeammateMessages) continue
          textParts.push(...extractVisibleTeammateMessageContents(block.text))
        } else if (block.type === 'text' && block.text) {
          textParts.push(block.text)
        }
        else if (block.type === 'image') attachments.push({ type: 'image', name: block.name || 'image', data: block.source?.data, mimeType: block.mimeType || block.media_type })
        else if (block.type === 'file') attachments.push({ type: 'file', name: block.name || 'file' })
        else if (block.type === 'tool_result') {
          const toolUseId = block.tool_use_id ?? ''
          if (toolUseId && blockedToolUseIds.has(toolUseId)) continue
          let resolvedToolName: string | null = null
          let sourceUseIdx = -1
          for (let k = uiMessages.length - 1; k >= 0; k--) {
            const u = uiMessages[k]
            if (u && u.type === 'tool_use' && u.toolUseId === toolUseId) {
              resolvedToolName = u.toolName
              sourceUseIdx = k
              break
            }
          }
          const sourceToolUseId = sourceUseIdx >= 0 ? toolUseId : null
          const isErrorResult = !!block.is_error
          const resultText =
            typeof block.content === 'string'
              ? block.content
              : extractTextFromRawContent(block.content)
          const resultMeta = normalizeToolRunMeta(block.meta)

          if (toolUseId && inlinedUpdatePlanIds.has(toolUseId)) continue
          const deferred = toolUseId ? deferredPlanUpdates.get(toolUseId) : undefined
          if (deferred) {
            deferredPlanUpdates.delete(toolUseId)
            if (!isErrorResult) {
              const target = locateUpdatePlanTarget(uiMessages, deferred.cardId, deferred.kind)
              const upgraded = target
                ? upgradedUpdatePlanCard(
                    uiMessages,
                    target,
                    deferred.action,
                    deferred.input,
                    resultText,
                  )
                : null
              if (target && upgraded) {
                uiMessages[target.idx] = upgraded
                inlinedUpdatePlanIds.add(toolUseId)
                continue
              }
            }
            uiMessages.push({
              id: deferred.id,
              type: 'tool_use',
              toolName: deferred.toolName,
              toolUseId,
              input: deferred.input,
              timestamp: deferred.timestamp,
              parentToolUseId: deferred.parentToolUseId,
              ...deferred.modeFields,
              ...(deferred.superseded ? { superseded: true } : {}),
            })
          }

          const planCardIdx = uiMessages.findIndex(
            (m) => m.type === 'plan_card' && m.sourceToolUseId === toolUseId,
          )
          if (planCardIdx >= 0) {
            const cur = uiMessages[planCardIdx] as Extract<UIMessage, { type: 'plan_card' }>
            uiMessages[planCardIdx] = upgradePlanCardFromResult(cur, block.content, isErrorResult)
            continue
          }

          if (resultText && isCuratorDeliveryText(resultText, resolvedToolName)) {
            const parsed = parseCuratorEnvelope(resultText)
            if (parsed) {
              const sourceInput =
                sourceUseIdx >= 0
                  ? (uiMessages[sourceUseIdx] as Extract<UIMessage, { type: 'tool_use' }>).input
                  : undefined
              const card: UIMessage = {
                ...curatorCardFromDelivery(parsed, sourceInput, sourceToolUseId ?? toolUseId, timestamp),
                id: blockId(),
                ...sup,
              }
              if (sourceUseIdx >= 0) uiMessages.splice(sourceUseIdx, 1, card)
              else uiMessages.push(card)
              continue
            }
          }

          uiMessages.push({
            id: blockId(),
            type: 'tool_result',
            toolUseId,
            content: capToolResultContent(block.content),
            isError: isErrorResult,
            timestamp,
            parentToolUseId: msg.parentToolUseId,
            ...(resultMeta ? { meta: resultMeta } : {}),
            ...sup,
          })
        }
      }
      if (textParts.length > 0 || attachments.length > 0) {
        const joined = textParts.join('\n')
        const parsedAsk = attachments.length === 0 ? tryParseAskResponseUserText(joined) : null
        if (parsedAsk) {
          uiMessages.push({
            id: blockId(),
            type: 'plan_question_answers',
            timestamp,
            items: parsedAsk.items,
            ...(parsedAsk.details ? { details: parsedAsk.details } : {}),
            ...sup,
          })
          if (msg.type === 'user' && !tombstoned) liveUserCount++
        } else {
          uiMessages.push({
            id: blockId(),
            type: 'user_text',
            content: joined,
            attachments: attachments.length > 0 ? attachments : undefined,
            timestamp,
            ...(msg.clientMsgId ? { clientMsgId: msg.clientMsgId } : {}),
            ...(tombstoned ? {} : { userMessageIndex: msg.userMessageIndex ?? liveUserCount }),
            ...sup,
          })
          if (!tombstoned) liveUserCount++
        }
      } else if (
        msg.type === 'user' &&
        mappedUserBlocks.every(
          (b) =>
            b?.type !== 'tool_result' &&
            !(b?.type === 'text' && typeof b.text === 'string' && isTeammateMessage(b.text)),
        )
      ) {
        const fallbackText = (() => {
          if (typeof msg.content === 'string') return msg.content
          try {
            return JSON.stringify(msg.content, null, 2)
          } catch {
            return ''
          }
        })()
        if (fallbackText.trim()) {
          uiMessages.push({
            id: blockId(),
            type: 'user_text',
            content: fallbackText,
            timestamp,
            ...(msg.clientMsgId ? { clientMsgId: msg.clientMsgId } : {}),
            ...(tombstoned ? {} : { userMessageIndex: msg.userMessageIndex ?? liveUserCount }),
            ...sup,
          })
          if (!tombstoned) liveUserCount++
        }
      }
    }
  }
  return uiMessages
}

function applySupersededFromPendingRewind(
  messages: UIMessage[],
  pendingRewind: PendingRewindSummary | null | undefined,
): UIMessage[] {
  if (!pendingRewind) return messages
  let anchorIdx = -1
  for (let i = 0; i < messages.length; i++) {
    const m = messages[i]!
    if (
      m.type === 'user_text' &&
      typeof m.userMessageIndex === 'number' &&
      m.userMessageIndex === pendingRewind.userMessageIndex
    ) {
      anchorIdx = i
      break
    }
  }
  if (anchorIdx === -1) {
    let minUserIndex: number | null = null
    for (const m of messages) {
      if (m.type === 'user_text' && typeof m.userMessageIndex === 'number') {
        if (minUserIndex === null || m.userMessageIndex < minUserIndex) {
          minUserIndex = m.userMessageIndex
        }
      }
    }
    if (minUserIndex !== null && pendingRewind.userMessageIndex < minUserIndex) {
      anchorIdx = 0
    } else {
      return messages
    }
  }
  return messages.map((m, i) =>
    i >= anchorIdx ? ({ ...(m as UIMessage), superseded: true } as UIMessage) : m,
  )
}

type HistoryTodoSnapshot = {
  todos: TodoItem[]
  partial: boolean
}

function extractLastTodoWriteFromHistory(messages: MessageEntry[]): HistoryTodoSnapshot | null {
  let foundIndex = -1
  let todos: TodoItem[] | null = null
  let partial = false
  for (let i = 0; i < messages.length; i++) {
    for (const block of assistantBlocksFromMessage(messages[i]!)) {
      if (
        block.type !== 'tool_use' ||
        typeof block.name !== 'string' ||
        !TODO_TOOL_NAMES.has(block.name)
      ) {
        continue
      }
      const input = block.input as { todos?: unknown; merge?: unknown } | null | undefined
      if (!input || !Array.isArray(input.todos)) continue
      const incoming = input.todos as TodoItem[]
      if (input.merge === true) {
        if (todos === null) partial = true
        todos = foldTodoItems(todos ?? [], incoming)
      } else {
        todos = incoming.slice()
        partial = false
      }
      foundIndex = i
    }
  }
  if (!todos) return null
  const allDone = todos.every((todo) => todo.status === 'completed')
  if (allDone) {
    for (let i = foundIndex + 1; i < messages.length; i++) {
      if (messages[i]!.type === 'user' && messages[i]!.content) return null
    }
  }
  return { todos, partial }
}

function applyHistoryTodos(
  sessionId: string,
  snapshot: HistoryTodoSnapshot | null,
  keepExisting: boolean,
): void {
  const taskStore = useCLITaskStore.getState()
  const hasExisting = (taskStore.tasksBySessionId[sessionId] ?? []).length > 0
  if (snapshot?.partial && hasExisting) return
  if (!snapshot || snapshot.todos.length === 0) {
    taskStore.setTasksFromTodos([], sessionId)
    return
  }
  if (keepExisting && hasExisting) return
  taskStore.setTasksFromTodos(snapshot.todos, sessionId)
}

function rememberHydratedBlockedTools(sessionId: string, messages: UIMessage[]): void {
  for (const m of messages) {
    if (m.type !== 'plan_mode_blocked') continue
    for (const tool of m.tools) {
      if (!tool.toolUseId) continue
      getOrCreateSessionSet(planModeBlockedToolUseIdsBySession, sessionId).add(tool.toolUseId)
      rememberSessionId(completedToolUseIdsBySession, sessionId, tool.toolUseId)
    }
  }
}

const TASK_RELATED_TOOL_NAMES = new Set([
  'TodoWrite',
  'TaskCreate',
  'TaskUpdate',
  'TaskGet',
  'TaskList',
  'todo_write',
  'task_create',
  'task_update',
  'task_get',
  'task_list',
])

function hasUserMessagesAfterTaskCompletion(messages: MessageEntry[]): boolean {
  let lastTaskIndex = -1
  for (let i = messages.length - 1; i >= 0; i--) {
    const msg = messages[i]!
    const blocks = assistantBlocksFromMessage(msg)
    if (blocks.some((b) => b.type === 'tool_use' && TASK_RELATED_TOOL_NAMES.has(b.name ?? ''))) { lastTaskIndex = i; break }
  }
  if (lastTaskIndex < 0) return false
  for (let i = lastTaskIndex + 1; i < messages.length; i++) { if (messages[i]!.type === 'user') return true }
  return false
}
