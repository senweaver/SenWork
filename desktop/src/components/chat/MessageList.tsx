// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useRef, useEffect, useLayoutEffect, useMemo, memo, useState, useCallback } from 'react'
import { Virtuoso, type StateSnapshot, type VirtuosoHandle } from 'react-virtuoso'
import { useShallow } from 'zustand/react/shallow'
import { ApiError } from '../../api/client'
import { sessionsApi, type SessionRewindResponse } from '../../api/sessions'
import {
  useChatStore,
  isAskQuestionToolName,
  MAX_IN_MEMORY_MESSAGES,
  NO_AWAITING_APPROVAL_TOOLS,
  type PerSessionState,
} from '../../stores/chatStore'
import { useTabStore } from '../../stores/tabStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useTeamStore } from '../../stores/teamStore'
import { useUIStore } from '../../stores/uiStore'
import { useTranslation } from '../../i18n'
import type { TranslationKey } from '../../i18n/locales/en'
import { UserMessage } from './UserMessage'
import { useConversationTarget } from './ConversationTools'
import { highlightConversationMatch } from './conversationHighlight'
import { InlineUserMessageEditor } from './InlineUserMessageEditor'
import { AssistantMessage } from './AssistantMessage'
import { ThinkingBlock, ActiveThinkingBlock } from './ThinkingBlock'
import { ToolCard } from './tools/ToolCard'
import { ExploredCard, buildExploredSummary, type ExploredSummary } from './ExploredCard'
import { ContextCompressedNotice } from './ContextCompressedNotice'
import { PermissionDialog } from './PermissionDialog'
import { FileEditNotification } from './FileEditNotification'
import { CommandPreviewCard } from './CommandPreviewCard'
import { SubagentChunkBlock } from './SubagentChunkBlock'
import { AskUserQuestion } from './AskUserQuestion'
import { StreamingIndicator } from './StreamingIndicator'
import { ProviderRetryBanner } from './ProviderRetryBanner'
import { AgentTaskNotifications } from './AgentTaskNotifications'
import { InlineTaskSummary } from './InlineTaskSummary'
import { AnswersCard } from './AnswersCard'
import { PlanCard } from './PlanCard'
import { PlanProgressCard } from './PlanProgressCard'
import { CuratorCard, CuratorDocumentViewer } from './CuratorCard'
import { ModeSwitchCard } from './ModeSwitchCard'
import { PairCheckpointCard } from './PairCheckpointCard'
import { PlanModeBlockedNotice } from './PlanModeBlockedNotice'
import { SectionErrorBoundary } from '../layout/SectionErrorBoundary'
import type { AttachmentRef, ToolRunMeta, UIMessage } from '../../types/chat'
import { Modal } from '../shared/Modal'
import { Button } from '../shared/Button'
import { getToolCategory, isExploreToolName } from '../../utils/toolCategory'
import { extractTextContent } from '../../utils/toolFormatters'
import {
  buildAssistantTurnCopyMap,
  type AssistantTurnCopyInfo,
} from '../../utils/assistantTurnCopy'
import {
  notifyScrollActivity,
  isScrollActive,
  registerChatScroller,
  unregisterChatScroller,
  getChatScroller,
  onChatScrollerHeightChange,
  setChatFollowing,
} from '../../lib/scrollActivity'
import {
  flushChatScrollMemory,
  planChatScrollRestore,
  recallChatScroll,
  rememberChatScroll,
  type ChatScrollAnchor,
} from '../../lib/chatScrollMemory'
import { ensureSessionStateCleanup } from '../../lib/sessionStateCleanup'
import { contentExpansionId } from '../../stores/expansionStore'
import {
  clearInlineEditDraft,
  inlineEditDraftMatches,
  listInlineEditDrafts,
  recallInlineEditDraft,
  saveInlineEditDraft,
} from '../../stores/draftStore'

ensureSessionStateCleanup()

type ToolCall = Extract<UIMessage, { type: 'tool_use' }>
type ToolResult = Extract<UIMessage, { type: 'tool_result' }>

const RETRY_BANNER_MIN_ATTEMPT = 3

type RenderItem =
  | { kind: 'explored'; id: string; items: UIMessage[]; summary: ExploredSummary }
  | { kind: 'message'; message: UIMessage }

const TODO_LIST_TOOL_NAMES = new Set([
  'todo_write',
  'TodoWrite',
  'todowrite',
  'tasks_write',
  'TasksWrite',
])

const USER_FACING_ERROR_CODES = new Set([
  'NO_MODEL_CONFIGURED',
  'CONFIG_ERROR',
  'CONNECTION_FAILED',
  'CONNECTION_TIMEOUT',
  'INSUFFICIENT_BALANCE',
  'GATEWAY_ERROR',
  'AUTH_ERROR',
  'RATE_LIMITED',
  'MODEL_UNAVAILABLE',
  'ENGINE_OVERLOADED',
  'PROVIDER_FAILOVER',
  'AGENT_TURN_FAILED',
  'UNKNOWN_ERROR',
  'TURN_CANCELLED',
  'VALIDATION_ERROR',
  'CONTENT_FILTERED',
  'SESSION_BUSY',
  'REPEATED_MODEL_RESPONSE',
  'REWIND_RESTORE_FAILED',
  'REWIND_COMMIT_FAILED',
])

function resolveRewindApiError(
  error: unknown,
  t: (key: TranslationKey) => string,
): string {
  if (error instanceof ApiError) {
    const body = error.body
    if (body && typeof body === 'object') {
      const code =
        'code' in body && typeof (body as { code: unknown }).code === 'string'
          ? ((body as { code: string }).code)
          : ''
      if (code) {
        const key = `error.${code}` as TranslationKey
        const text = t(key)
        if (text && text !== key) return text
      }
      if ('message' in body) {
        return String((body as { message: unknown }).message)
      }
    }
    return error.message
  }
  return error instanceof Error ? error.message : String(error)
}

function waitForSessionIdle(sessionId: string, timeoutMs: number): Promise<boolean> {
  return new Promise((resolve) => {
    const startedAt = Date.now()
    const check = () => {
      const st = useChatStore.getState().sessions[sessionId]?.chatState ?? 'idle'
      if (st === 'idle') {
        resolve(true)
        return
      }
      if (Date.now() - startedAt >= timeoutMs) {
        resolve(false)
        return
      }
      window.setTimeout(check, 250)
    }
    check()
  })
}

function resolveErrorDisplay(
  message: { message: string; code: string; detail?: string },
  t: (key: TranslationKey) => string,
): { friendly: string; technicalDetail: string | null } {
  const errorKey = message.code ? (`error.${message.code}` as TranslationKey) : null
  const i18nText = errorKey ? t(errorKey) : null
  const hasI18n = Boolean(
    errorKey &&
      i18nText &&
      i18nText !== errorKey &&
      USER_FACING_ERROR_CODES.has(message.code),
  )
  const friendly = hasI18n ? i18nText! : message.message.trim() || t('error.UNKNOWN_ERROR')
  const technicalDetail =
    message.detail?.trim() ||
    (message.message.trim() && message.message.trim() !== friendly ? message.message.trim() : null)
  return { friendly, technicalDetail }
}

function signatureMatches(
  a: Map<string, Extract<UIMessage, { type: 'tool_result' }>>,
  b: Map<string, Extract<UIMessage, { type: 'tool_result' }>>,
): boolean {
  if (a.size !== b.size) return false
  for (const [k, va] of a.entries()) {
    const vb = b.get(k)
    if (vb !== va) return false
  }
  return true
}

type RenderModel = {
  renderItems: RenderItem[]
  toolResultMap: Map<string, ToolResult>
  childToolCallsByParent: Map<string, ToolCall[]>
}

function appendChildToolCall(
  childToolCallsByParent: Map<string, ToolCall[]>,
  parentToolUseId: string,
  toolCall: ToolCall,
) {
  const siblings = childToolCallsByParent.get(parentToolUseId)
  if (siblings) siblings.push(toolCall)
  else childToolCallsByParent.set(parentToolUseId, [toolCall])
}

const supersededTodoCloneCache = new WeakMap<UIMessage, UIMessage>()

const CURATOR_ENVELOPE_MARKER = '===CURATOR_MARKDOWN_BEGIN==='

function isRenderableOrphanResult(result: ToolResult): boolean {
  if (result.meta?.interrupted === true) return false
  if (result.isError) return true
  return typeof result.content === 'string' && result.content.includes(CURATOR_ENVELOPE_MARKER)
}

function orphanErrorSummary(content: unknown): string {
  const text = extractTextContent(content)
  for (const line of text.split('\n')) {
    const trimmed = line.trim()
    if (trimmed) return trimmed.length > 240 ? `${trimmed.slice(0, 239)}…` : trimmed
  }
  return ''
}

export function buildRenderModel(
  messages: UIMessage[],
  pendingAskToolUseId?: string | null,
  stickyAskToolUseIds?: ReadonlySet<string>,
): RenderModel {
  const items: RenderItem[] = []
  const toolResultMap = new Map<string, ToolResult>()
  const childToolCallsByParent = new Map<string, ToolCall[]>()
  const seenToolUseIds = new Set<string>()
  const emittedToolUseIds = new Set<string>()
  const editCardToolUseIds = new Set<string>()
  let buffer: UIMessage[] = []
  let bufferToolUseIds = new Set<string>()

  for (const msg of messages) {
    if (msg.type === 'tool_use') seenToolUseIds.add(msg.toolUseId)
    if (msg.type === 'tool_result') toolResultMap.set(msg.toolUseId, msg)
  }

  const primaryCount = (entries: UIMessage[]) =>
    entries.reduce((acc, m) => acc + (m.type === 'tool_result' ? 0 : 1), 0)

  const flush = () => {
    if (buffer.length === 0) return
    const primary = primaryCount(buffer)
    if (primary <= 1) {

      for (const only of buffer) {
        if (only.type === 'tool_result') continue
        items.push({ kind: 'message', message: only })
        if (only.type === 'tool_use') emittedToolUseIds.add(only.toolUseId)
      }
    } else {
      const summary = buildExploredSummary(buffer)
      const firstTool = buffer.find(
        (m): m is ToolCall => m.type === 'tool_use',
      )
      items.push({
        kind: 'explored',
        id: `explored-${firstTool ? firstTool.toolUseId : buffer[0]?.id ?? 'empty'}`,
        items: buffer.filter((m) => m.type !== 'tool_result'),
        summary,
      })
      for (const item of buffer) {
        if (item.type === 'tool_use') emittedToolUseIds.add(item.toolUseId)
      }
    }
    buffer = []
    bufferToolUseIds = new Set<string>()
  }

  for (const msg of messages) {
    if (msg.type === 'tool_result') {
      if (bufferToolUseIds.has(msg.toolUseId)) {

        continue
      }
      if (seenToolUseIds.has(msg.toolUseId)) continue
      if (emittedToolUseIds.has(msg.toolUseId)) continue
      if (!isRenderableOrphanResult(msg)) continue

      flush()
      items.push({ kind: 'message', message: msg })
      emittedToolUseIds.add(msg.toolUseId)
      continue
    }

    if (msg.type === 'tool_use') {

      if (msg.parentToolUseId && (emittedToolUseIds.has(msg.parentToolUseId) || bufferToolUseIds.has(msg.parentToolUseId))) {
        appendChildToolCall(childToolCallsByParent, msg.parentToolUseId, msg)
        emittedToolUseIds.add(msg.toolUseId)
        continue
      }
      if (isAskQuestionToolName(msg.toolName)) {

        flush()
        if (
          toolResultMap.has(msg.toolUseId) ||
          (pendingAskToolUseId != null && msg.toolUseId === pendingAskToolUseId) ||
          stickyAskToolUseIds?.has(msg.toolUseId) === true
        ) {
          items.push({ kind: 'message', message: msg })
        }
        emittedToolUseIds.add(msg.toolUseId)
        continue
      }
      if (isExploreToolName(msg.toolName)) {
        buffer.push(msg)
        bufferToolUseIds.add(msg.toolUseId)
        continue
      }
      flush()
      items.push({ kind: 'message', message: msg })
      emittedToolUseIds.add(msg.toolUseId)
      if (getToolCategory(msg.toolName) === 'edit') editCardToolUseIds.add(msg.toolUseId)
      continue
    }

    if (msg.type === 'file_edit' && msg.toolUseId && editCardToolUseIds.has(msg.toolUseId)) {
      continue
    }

    if (msg.type === 'thinking') {
      flush()
      items.push({ kind: 'message', message: msg })
      continue
    }

    if (msg.type === 'mode_switch_card' && msg.resumed) continue

    flush()
    items.push({ kind: 'message', message: msg })
  }

  flush()

  let modeSwitchIdx = -1
  let modeSwitchPlanPath: string | null = null
  for (let i = items.length - 1; i >= 0; i--) {
    const it = items[i]!
    if (it.kind !== 'message') continue
    if (it.message.type === 'mode_switch_card') {
      modeSwitchIdx = i
      modeSwitchPlanPath = it.message.planPath || null
      break
    }
  }

  if (modeSwitchIdx >= 0 && modeSwitchPlanPath) {

    let planIdx = -1
    for (let i = modeSwitchIdx - 1; i >= 0; i--) {
      const it = items[i]!
      if (it.kind !== 'message') continue
      const m = it.message
      if (
        m.type === 'plan_card' &&
        m.planPath === modeSwitchPlanPath &&
        (m.status === 'writing' || m.status === 'completed')
      ) {
        planIdx = i
        break
      }
      if (
        m.type === 'curator_card' &&
        m.implBlueprintPath === modeSwitchPlanPath
      ) {
        planIdx = i
        break
      }
    }
    if (planIdx >= 0 && planIdx < modeSwitchIdx - 1) {
      const planItem = items[planIdx]!
      items.splice(planIdx, 1)

      items.splice(modeSwitchIdx - 1, 0, planItem)
    }
  } else {

    let activePlanIdx = -1
    for (let i = items.length - 1; i >= 0; i--) {
      const it = items[i]!
      if (it.kind !== 'message') continue
      const m = it.message
      if (
        m.type === 'plan_card' &&
        (m.status === 'writing' || m.status === 'completed')
      ) {
        activePlanIdx = i
        break
      }
      if (m.type === 'curator_card') {
        activePlanIdx = i
        break
      }
    }
    if (activePlanIdx >= 0) {
      const activeItem = items[activePlanIdx]!
      const activeMsg = activeItem.kind === 'message' ? activeItem.message : null
      const isCurator = activeMsg !== null && activeMsg.type === 'curator_card'
      let nextUserIdx = items.length
      for (let i = activePlanIdx + 1; i < items.length; i++) {
        const it = items[i]!
        if (it.kind === 'message' && it.message.type === 'user_text') {
          nextUserIdx = i
          break
        }
      }
      let anchor: RenderItem | null =
        nextUserIdx < items.length ? items[nextUserIdx]! : null
      if (isCurator) {
        let turnStart = 0
        for (let i = activePlanIdx - 1; i >= 0; i--) {
          const it = items[i]!
          if (it.kind === 'message' && it.message.type === 'user_text') {
            turnStart = i + 1
            break
          }
        }
        let tailAssistantIdx = -1
        for (let i = turnStart; i < nextUserIdx; i++) {
          if (i === activePlanIdx) continue
          const it = items[i]!
          if (it.kind === 'message' && it.message.type === 'assistant_text') {
            tailAssistantIdx = i
          }
        }
        if (tailAssistantIdx >= 0) anchor = items[tailAssistantIdx]!
      }
      const anchorIdx = anchor ? items.indexOf(anchor) : items.length
      if (activePlanIdx !== anchorIdx - 1) {
        items.splice(activePlanIdx, 1)
        const insertAt = anchor ? items.indexOf(anchor) : items.length
        items.splice(insertAt, 0, activeItem)
      }
    }
  }

  const todoItemIdxs: number[] = []
  for (let i = 0; i < items.length; i++) {
    const it = items[i]!
    if (
      it.kind === 'message' &&
      it.message.type === 'tool_use' &&
      TODO_LIST_TOOL_NAMES.has(it.message.toolName)
    ) {
      todoItemIdxs.push(i)
    }
  }
  if (todoItemIdxs.length > 1) {
    for (let k = 0; k < todoItemIdxs.length - 1; k++) {
      const idx = todoItemIdxs[k]!
      const it = items[idx]!
      if (it.kind === 'message' && !it.message.superseded) {
        let clone = supersededTodoCloneCache.get(it.message)
        if (!clone) {
          clone = { ...it.message, superseded: true }
          supersededTodoCloneCache.set(it.message, clone)
        }
        items[idx] = { ...it, message: clone }
      }
    }
  }

  return { renderItems: items, toolResultMap, childToolCallsByParent }
}

type MessageListProps = {
  sessionId?: string | null
}

const AUTO_SCROLL_BOTTOM_THRESHOLD_PX = 32
const USER_SCROLL_UP_CANCEL_PX = 24

const AUTO_SCROLL_REARM_THRESHOLD_PX = 48
const LOAD_OLDER_THRESHOLD_PX = 2400
const FIRST_ITEM_INDEX_BASE = 1_000_000
const INITIAL_SETTLE_MAX_MS = 8_000
const TURN_END_PIN_GRACE_MS = 1_600
const NESTED_WHEEL_CHAIN_WINDOW_MS = 400
const USER_LAYOUT_INTENT_WINDOW_MS = 1_000

const EMPTY_MESSAGES: UIMessage[] = []
const EMPTY_TIMELINE_KEYS: string[] = []

function renderItemKey(item: RenderItem): string {
  return item.kind === 'explored' ? item.id : item.message.id
}

type ScrollRestorePlan = {
  sessionId: string | null
  decided: boolean
  snapshot: StateSnapshot | null
  anchor: { index: number; offset: number } | null
  missed: boolean
  mountNonce: number
}

function buildUserIndexMap(items: readonly RenderItem[]): Map<string, number> {
  const map = new Map<string, number>()
  let counter = -1
  for (const item of items) {
    if (item.kind !== 'message') continue
    const msg = item.message
    if (msg.type === 'user_text' && !msg.pending && !msg.superseded) {
      const idx = typeof msg.userMessageIndex === 'number' ? msg.userMessageIndex : counter + 1
      counter = idx
      map.set(msg.id, idx)
    }
  }
  return map
}

function stableItemKey(
  item: RenderItem,
  userIndexByMsgId: ReadonlyMap<string, number>,
): string | null {
  if (item.kind === 'explored') return item.id
  const m = item.message
  switch (m.type) {
    case 'tool_use':
      return m.toolUseId ? `tool:${m.toolUseId}` : null
    case 'tool_result':
      return m.toolUseId ? `result:${m.toolUseId}` : null
    case 'user_text': {
      const userIndex = userIndexByMsgId.get(m.id)
      return userIndex === undefined ? null : `user:${userIndex}`
    }
    case 'assistant_text':
      return contentExpansionId('text', m.content)
    case 'thinking':
      return contentExpansionId('thinking', m.content)
    case 'plan_card':
    case 'curator_card':
      return m.sourceToolUseId ? `card:${m.sourceToolUseId}` : null
    case 'permission_request':
      return `permission:${m.requestId}`
    case 'file_edit':
      return m.editBatchId ? `edit:${m.editBatchId}:${m.path}` : null
    default:
      return null
  }
}

function matchesStableItemKey(
  item: RenderItem | undefined,
  stableKey: string,
  userIndexByMsgId: ReadonlyMap<string, number>,
): boolean {
  if (!item) return false
  if (item.kind === 'message') {
    const m = item.message
    if (m.type === 'assistant_text' || m.type === 'thinking') {
      const prefix = m.type === 'assistant_text' ? 'text:' : 'thinking:'
      if (!stableKey.startsWith(prefix)) return false
      const lengthTag = stableKey.slice(stableKey.lastIndexOf('-') + 1)
      if (m.content.trim().length.toString(36) !== lengthTag) return false
    }
  }
  return stableItemKey(item, userIndexByMsgId) === stableKey
}

function captureScrollAnchor(
  scroller: HTMLElement | null,
  items: readonly RenderItem[],
  keys: readonly string[],
  userIndexByMsgId: ReadonlyMap<string, number>,
): ChatScrollAnchor | null {
  if (!scroller || keys.length === 0) return null
  const list = scroller.querySelector('[data-testid="virtuoso-item-list"]')
  if (!list) return null
  const viewportTop = scroller.getBoundingClientRect().top
  for (const child of Array.from(list.children)) {
    if (!(child instanceof HTMLElement)) continue
    const rect = child.getBoundingClientRect()
    if (rect.bottom <= viewportTop + 1) continue
    const index = Number(child.dataset.index)
    const item = Number.isInteger(index) ? items[index] : undefined
    const key = Number.isInteger(index) ? keys[index] : undefined
    if (!item || !key) return null
    return {
      key,
      stableKey: stableItemKey(item, userIndexByMsgId),
      index,
      fromEnd: keys.length - index,
      offset: Math.max(0, Math.round(viewportTop - rect.top)),
    }
  }
  return null
}

function planScrollRestore(
  sessionId: string | null,
  items: readonly RenderItem[],
  keys: string[],
  mountNonce: number,
): ScrollRestorePlan {
  if (!sessionId || keys.length === 0) {
    return { sessionId, decided: false, snapshot: null, anchor: null, missed: false, mountNonce }
  }
  const saved = recallChatScroll(sessionId)
  let userIndexByMsgId: Map<string, number> | null = null
  const restore = planChatScrollRestore(saved, keys, (index, stableKey) => {
    if (!userIndexByMsgId) userIndexByMsgId = buildUserIndexMap(items)
    return matchesStableItemKey(items[index], stableKey, userIndexByMsgId)
  })
  return {
    sessionId,
    decided: true,
    snapshot: restore.kind === 'snapshot' ? restore.snapshot : null,
    anchor: restore.kind === 'anchor' ? { index: restore.index, offset: restore.offset } : null,
    missed: restore.kind === 'bottom' && saved !== undefined && !saved.atBottom,
    mountNonce,
  }
}

type ListFooterContext = {
  resolvedSessionId: string | null
  workDir: string | null
  onLiveThinkingGrow: () => void
}

type FooterState = {
  streamingText: string
  isStreaming: boolean
  showRetryBanner: boolean
  showPlanningIndicator: boolean
  planningPhaseAction: string
  awaitingWorkers: boolean
  activeThinkingId: string | null
}

const IDLE_FOOTER_STATE: FooterState = {
  streamingText: '',
  isStreaming: false,
  showRetryBanner: false,
  showPlanningIndicator: false,
  planningPhaseAction: '',
  awaitingWorkers: false,
  activeThinkingId: null,
}

function deriveFooterStreamingText(streamingText: string, messages: UIMessage[]): string {
  if (!streamingText) return streamingText
  let lastAssistantText = ''
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]
    if (m?.type === 'assistant_text') {
      lastAssistantText = m.content
      break
    }
  }
  if (!lastAssistantText) return streamingText
  if (lastAssistantText === streamingText || lastAssistantText.endsWith(streamingText)) {
    return ''
  }
  const committed = lastAssistantText.trimEnd()
  const live = streamingText.trimEnd()
  if (live && (committed === live || committed.endsWith(live))) return ''
  if (committed && streamingText.startsWith(committed)) {
    return streamingText.slice(committed.length).replace(/^\n+/, '')
  }
  return streamingText
}

function isSessionTailRendering(st: PerSessionState, hasLiveThinking: boolean): boolean {
  if (st.streamingText.trim().length > 0) return true
  if (hasLiveThinking) return true
  const resolvedToolUseIds = new Set<string>()
  for (let i = st.messages.length - 1; i >= 0; i--) {
    const m = st.messages[i]
    if (!m) continue
    if (m.type === 'tool_result') {
      resolvedToolUseIds.add(m.toolUseId)
      continue
    }
    if (m.type === 'thinking') return m.id === st.activeThinkingId && hasLiveThinking
    if (m.type === 'tool_use') return !resolvedToolUseIds.has(m.toolUseId)
    return false
  }
  return false
}

function selectFooterState(st: PerSessionState | undefined): FooterState {
  if (!st) return IDLE_FOOTER_STATE
  const hasLiveThinking =
    st.activeThinkingId != null && (st.activeThinkingContent ?? '').trim().length > 0
  const showRetryBanner =
    !!st.providerRetry && st.providerRetry.attempt >= RETRY_BANNER_MIN_ATTEMPT
  const showPlanningIndicator =
    st.chatState !== 'idle' &&
    st.chatState !== 'permission_pending' &&
    !st.pendingPermission &&
    !isSessionTailRendering(st, hasLiveThinking)
  return {
    streamingText: deriveFooterStreamingText(st.streamingText, st.messages),
    isStreaming: st.chatState === 'streaming',
    showRetryBanner,
    showPlanningIndicator,
    planningPhaseAction: st.planningPhaseAction ?? '',
    awaitingWorkers: st.chatState === 'awaiting_workers',
    activeThinkingId: hasLiveThinking ? st.activeThinkingId : null,
  }
}

function ListHeader() {
  return <div className="h-4" />
}

function ListFooter({ context }: { context?: ListFooterContext }) {
  const t = useTranslation()
  const resolvedSessionId = context?.resolvedSessionId ?? null
  const {
    streamingText,
    isStreaming,
    showRetryBanner,
    showPlanningIndicator,
    planningPhaseAction,
    awaitingWorkers,
    activeThinkingId,
  } = useChatStore(
    useShallow((s) =>
      selectFooterState(resolvedSessionId ? s.sessions[resolvedSessionId] : undefined),
    ),
  )
  if (!context) return <div className="h-4" />
  const { workDir, onLiveThinkingGrow } = context
  return (
    <div className="mx-auto w-full min-w-0 max-w-[860px] flow-root px-4 pb-4">
      {resolvedSessionId && activeThinkingId && (
        <ActiveThinkingBlock
          sessionId={resolvedSessionId}
          onContentGrow={onLiveThinkingGrow}
        />
      )}

      {streamingText && (
        <SectionErrorBoundary label="streaming" resetKeys={[resolvedSessionId ?? '']}>
          <AssistantMessage
            content={streamingText}
            isStreaming={isStreaming}
            sessionId={resolvedSessionId}
            workDir={workDir}
          />
        </SectionErrorBoundary>
      )}

      {resolvedSessionId && showRetryBanner && (
        <ProviderRetryBanner sessionId={resolvedSessionId} />
      )}

      {resolvedSessionId && <AgentTaskNotifications sessionId={resolvedSessionId} />}

      {showPlanningIndicator && !showRetryBanner && (
        awaitingWorkers ? (
          <div className="mx-auto w-full max-w-[860px] px-8 py-2">
            <div className="inline-flex max-w-full items-center gap-2 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-1.5 text-[12px] text-[var(--color-text-secondary)]">
              <span className="material-symbols-outlined text-[14px] text-[var(--color-warning)] animate-pulse">
                smart_toy
              </span>
              <span className="min-w-0 [overflow-wrap:anywhere]">{t('chat.willResumeWhenWorkersFinish')}</span>
            </div>
          </div>
        ) : (
          <StreamingIndicator action={planningPhaseAction} sessionId={resolvedSessionId} />
        )
      )}
    </div>
  )
}

const VIRTUOSO_COMPONENTS = {
  Header: ListHeader,
  Footer: ListFooter,
}

export function MessageList({ sessionId }: MessageListProps = {}) {
  const activeTabId = useTabStore((s) => s.activeTabId)
  const resolvedSessionId = sessionId ?? activeTabId
  const target = useConversationTarget(s => s.target?.sessionId === resolvedSessionId ? s.target : null)
  const {
    messages,
    chatState,
    hasStreamingText,
    activeThinkingId,
    pendingPermission,
    pendingRewind,
    pendingSendAfterRewind,
    historyHasMore,
    historyLoadingOlder,
    historyReloadNonce,
    historyLoaded,
    inFlightTools,
    awaitingApprovalTools,
  } = useChatStore(
    useShallow((s) => {
      const st = resolvedSessionId ? s.sessions[resolvedSessionId] : undefined
      return {
        messages: st?.messages ?? EMPTY_MESSAGES,
        chatState: st?.chatState ?? ('idle' as const),
        hasStreamingText: (st?.streamingText ?? '').trim().length > 0,
        activeThinkingId: st?.activeThinkingId ?? null,
        pendingPermission: st?.pendingPermission ?? null,
        pendingRewind: st?.pendingRewind ?? null,
        pendingSendAfterRewind: st?.pendingSendAfterRewind ?? null,
        historyHasMore: st?.historyHasMore === true,
        historyLoadingOlder: st?.historyLoadingOlder === true,
        historyReloadNonce: st?.historyReloadNonce ?? 0,
        historyLoaded: st?.historyLoaded === true,
        inFlightTools: st?.inFlightTools,
        awaitingApprovalTools: st?.awaitingApprovalTools ?? NO_AWAITING_APPROVAL_TOOLS,
      }
    }),
  )
  const stopGeneration = useChatStore((s) => s.stopGeneration)
  const reloadHistory = useChatStore((s) => s.reloadHistory)
  const queueComposerPrefill = useChatStore((s) => s.queueComposerPrefill)
  const sendMessage = useChatStore((s) => s.sendMessage)
  const restoreRewindAction = useChatStore((s) => s.restoreRewind)
  const confirmSendAfterRewind = useChatStore((s) => s.confirmSendAfterRewind)
  const cancelSendAfterRewind = useChatStore((s) => s.cancelSendAfterRewind)
  const isMemberSession = useTeamStore((s) =>
    resolvedSessionId ? Boolean(s.getMemberBySessionId(resolvedSessionId)) : false,
  )
  const activeSessionMeta = useSessionStore((s) =>
    resolvedSessionId ? s.sessions.find((x) => x.id === resolvedSessionId) : undefined,
  )
  const addToast = useUIStore((s) => s.addToast)
  const virtuosoRef = useRef<VirtuosoHandle>(null)
  const scrollerElRef = useRef<HTMLElement | null>(null)
  const scrollerCleanupRef = useRef<(() => void) | null>(null)
  const followRef = useRef(true)
  const atBottomRef = useRef(true)
  const atTopRef = useRef(false)
  const lastScrollTopRef = useRef(0)
  const programmaticScrollRef = useRef(false)
  const userInteractingRef = useRef(false)
  const scrollRafRef = useRef<number | null>(null)
  const followRafRef = useRef<number | null>(null)
  const followForceRef = useRef(false)
  const initialPinPendingRef = useRef(true)
  const initialSettleRef = useRef(true)
  const settleDeadlineRef = useRef(0)
  const selectionActiveRef = useRef(false)
  const sessionIdRef = useRef(resolvedSessionId)
  sessionIdRef.current = resolvedSessionId
  const renderKeysRef = useRef<string[]>([])
  const renderItemsRef = useRef<RenderItem[]>([])
  const saveScrollTimerRef = useRef<number | null>(null)
  const userIntentAtRef = useRef(Number.NEGATIVE_INFINITY)
  const wheelUpIntentAtRef = useRef(Number.NEGATIVE_INFINITY)
  const layoutReleasedFollowRef = useRef(false)
  const editorFocusedRef = useRef(new Set<string>())
  const editDraftRestoreRef = useRef<string | null>(null)
  const t = useTranslation()
  const [rewindTarget, setRewindTarget] = useState<{
    userMessageIndex: number

    content: string
    attachments?: Extract<UIMessage, { type: 'user_text' }>['attachments']

    pendingNewContent?: string
    pendingNewAttachments?: AttachmentRef[]
  } | null>(null)
  const [rewindPreview, setRewindPreview] = useState<SessionRewindResponse | null>(null)
  const [rewindError, setRewindError] = useState<string | null>(null)
  const [isLoadingPreview, setIsLoadingPreview] = useState(false)
  const [isExecutingRewind, setIsExecutingRewind] = useState(false)

  const [executingRewindChoice, setExecutingRewindChoice] = useState<
    'revert' | 'no-revert' | null
  >(null)
  const [restoreConfirmOpen, setRestoreConfirmOpen] = useState(false)
  const [isRestoring, setIsRestoring] = useState(false)
  const [isCommittingSendAfterRewind, setIsCommittingSendAfterRewind] = useState(false)

  const [editingMessage, setEditingMessage] = useState<{
    messageId: string
    userMessageIndex: number
    content: string
    attachments?: Extract<UIMessage, { type: 'user_text' }>['attachments']
  } | null>(null)

  const [showScrollToBottom, setShowScrollToBottom] = useState(false)

  const [firstItemIndex, setFirstItemIndex] = useState(FIRST_ITEM_INDEX_BASE)

  const setFollow = useCallback((value: boolean) => {
    followRef.current = value
    setChatFollowing(value)
  }, [])

  const persistScrollFor = useCallback((sessionId: string | null) => {
    if (!sessionId) return
    const keys = renderKeysRef.current
    const items = renderItemsRef.current
    const firstKey = keys[0] ?? null
    const count = keys.length
    if (followRef.current) {
      rememberChatScroll(sessionId, {
        atBottom: true,
        firstKey,
        firstStableKey: null,
        count,
        snapshot: null,
        anchor: null,
      })
      return
    }
    const handle = virtuosoRef.current
    if (!handle) return
    const userIndexByMsgId = buildUserIndexMap(items)
    const firstItem = items[0]
    const firstStableKey = firstItem ? stableItemKey(firstItem, userIndexByMsgId) : null
    const anchor = captureScrollAnchor(scrollerElRef.current, items, keys, userIndexByMsgId)
    handle.getState((snapshot) => {
      rememberChatScroll(sessionId, {
        atBottom: false,
        firstKey,
        firstStableKey,
        count,
        snapshot,
        anchor,
      })
    })
  }, [])

  const scheduleScrollSave = useCallback(() => {
    if (saveScrollTimerRef.current !== null) window.clearTimeout(saveScrollTimerRef.current)
    const sessionId = sessionIdRef.current
    saveScrollTimerRef.current = window.setTimeout(() => {
      saveScrollTimerRef.current = null
      if (sessionIdRef.current !== sessionId) return
      persistScrollFor(sessionId)
    }, 180)
  }, [persistScrollFor])

  const scrollFollowToBottom = useCallback((force = false) => {
    if (!force && !followRef.current) return
    if (!force && selectionActiveRef.current) return
    if (typeof document !== 'undefined' && document.hidden) return
    if (force) followForceRef.current = true
    if (followRafRef.current != null) return
    followRafRef.current = requestAnimationFrame(() => {
      followRafRef.current = null
      const useForce = followForceRef.current
      followForceRef.current = false
      if (typeof document !== 'undefined' && document.hidden) return
      const node = scrollerElRef.current
      if (!node) return
      if (!useForce && (!followRef.current || selectionActiveRef.current)) return
      const target = node.scrollHeight - node.clientHeight
      if (target - node.scrollTop <= 1) return
      programmaticScrollRef.current = true
      node.scrollTop = target
      if (scrollRafRef.current != null) cancelAnimationFrame(scrollRafRef.current)
      scrollRafRef.current = requestAnimationFrame(() => {
        scrollRafRef.current = null
        programmaticScrollRef.current = false
      })
    })
  }, [])

  const handleScrollerRef = useCallback((el: HTMLElement | Window | null) => {
    if (scrollerCleanupRef.current) {
      scrollerCleanupRef.current()
      scrollerCleanupRef.current = null
    }
    scrollerElRef.current = el instanceof HTMLElement ? el : null
    const next = scrollerElRef.current
    if (!next) return

    lastScrollTopRef.current = next.scrollTop
    userInteractingRef.current = false
    selectionActiveRef.current = false
    let dragUpAccum = 0

    const cancelFollow = () => {
      initialSettleRef.current = false
      layoutReleasedFollowRef.current = false
      if (!followRef.current) return
      setFollow(false)
      setShowScrollToBottom(true)
    }

    const pinNow = () => {
      const target = next.scrollHeight - next.clientHeight
      if (target - next.scrollTop <= 1) return
      programmaticScrollRef.current = true
      next.scrollTop = target
      lastScrollTopRef.current = next.scrollTop
      if (scrollRafRef.current != null) cancelAnimationFrame(scrollRafRef.current)
      scrollRafRef.current = requestAnimationFrame(() => {
        scrollRafRef.current = null
        programmaticScrollRef.current = false
      })
    }

    const onScroll = () => {
      const st = next.scrollTop
      const prevSt = lastScrollTopRef.current
      if (userInteractingRef.current) notifyScrollActivity()
      if (userInteractingRef.current && !programmaticScrollRef.current) {
        if (st < prevSt) dragUpAccum += prevSt - st
        else if (st > prevSt) dragUpAccum = 0
      }
      const distanceFromBottom = next.scrollHeight - st - next.clientHeight
      const draggedUp =
        userInteractingRef.current &&
        !programmaticScrollRef.current &&
        dragUpAccum > USER_SCROLL_UP_CANCEL_PX
      const chainedWheelUp =
        st < prevSt &&
        performance.now() - wheelUpIntentAtRef.current <= NESTED_WHEEL_CHAIN_WINDOW_MS
      if ((draggedUp || chainedWheelUp) && followRef.current) {
        cancelFollow()
      } else if (st > prevSt && distanceFromBottom <= AUTO_SCROLL_REARM_THRESHOLD_PX) {
        if (!followRef.current) setFollow(true)
        setShowScrollToBottom((prev) => (prev ? false : prev))
      } else if (distanceFromBottom <= AUTO_SCROLL_BOTTOM_THRESHOLD_PX && followRef.current) {
        setShowScrollToBottom((prev) => (prev ? false : prev))
      }
      lastScrollTopRef.current = st
      if (!programmaticScrollRef.current) scheduleScrollSave()
    }

    const offHeightChange = onChatScrollerHeightChange((height, previousHeight) => {
      if (scrollerElRef.current !== next || getChatScroller() !== next) return
      if (height >= previousHeight) return
      if (!followRef.current || selectionActiveRef.current) return
      if (typeof document !== 'undefined' && document.hidden) return
      pinNow()
    })

    const onSelectionChange = () => {
      const selection = document.getSelection()
      const active =
        !!selection &&
        !selection.isCollapsed &&
        selection.rangeCount > 0 &&
        selection.anchorNode !== null &&
        next.contains(selection.anchorNode)
      if (active === selectionActiveRef.current) return
      selectionActiveRef.current = active
      if (!active && followRef.current) scrollFollowToBottom()
    }

    const isInsideNestedScroller = (target: EventTarget | null): boolean => {
      let node = target instanceof Element ? target : null
      while (node && node !== next) {
        if (node instanceof HTMLElement && node.scrollHeight - node.clientHeight > 1) {
          const overflowY = window.getComputedStyle(node).overflowY
          if (overflowY === 'auto' || overflowY === 'scroll') return true
        }
        node = node.parentElement
      }
      return false
    }

    const onWheel = (e: WheelEvent) => {
      initialSettleRef.current = false
      notifyScrollActivity()
      if (e.deltaY >= 0) return
      if (next.scrollTop <= 0 || next.scrollHeight - next.clientHeight <= 1) return
      if (isInsideNestedScroller(e.target)) {
        wheelUpIntentAtRef.current = performance.now()
        return
      }
      cancelFollow()
    }
    const onPointerDown = () => {
      initialSettleRef.current = false
      userInteractingRef.current = true
      dragUpAccum = 0
    }
    const endPointerInteraction = () => {
      userInteractingRef.current = false
    }
    const onActivate = () => {
      userIntentAtRef.current = performance.now()
    }
    const onKeyDown = (e: KeyboardEvent) => {
      onActivate()
      if (e.key === 'PageUp' || e.key === 'Home' || e.key === 'ArrowUp') {
        notifyScrollActivity()
        cancelFollow()
      } else if (e.key === 'PageDown' || e.key === 'End' || e.key === 'ArrowDown' || e.key === ' ') {
        notifyScrollActivity()
        initialSettleRef.current = false
      }
    }

    next.addEventListener('scroll', onScroll, { passive: true })
    next.addEventListener('wheel', onWheel, { passive: true })
    next.addEventListener('pointerdown', onPointerDown, { passive: true })
    next.addEventListener('touchstart', onPointerDown, { passive: true })
    next.addEventListener('click', onActivate, { capture: true, passive: true })
    next.addEventListener('input', onActivate, { capture: true, passive: true })
    next.addEventListener('keydown', onKeyDown)
    window.addEventListener('pointerup', endPointerInteraction, { passive: true })
    window.addEventListener('pointercancel', endPointerInteraction, { passive: true })
    window.addEventListener('touchend', endPointerInteraction, { passive: true })
    window.addEventListener('touchcancel', endPointerInteraction, { passive: true })
    document.addEventListener('selectionchange', onSelectionChange)

    registerChatScroller(next)
    setChatFollowing(followRef.current)

    scrollerCleanupRef.current = () => {
      offHeightChange()
      unregisterChatScroller(next)
      next.removeEventListener('scroll', onScroll)
      next.removeEventListener('wheel', onWheel)
      next.removeEventListener('pointerdown', onPointerDown)
      next.removeEventListener('touchstart', onPointerDown)
      next.removeEventListener('click', onActivate, { capture: true })
      next.removeEventListener('input', onActivate, { capture: true })
      next.removeEventListener('keydown', onKeyDown)
      window.removeEventListener('pointerup', endPointerInteraction)
      window.removeEventListener('pointercancel', endPointerInteraction)
      window.removeEventListener('touchend', endPointerInteraction)
      window.removeEventListener('touchcancel', endPointerInteraction)
      document.removeEventListener('selectionchange', onSelectionChange)
      selectionActiveRef.current = false
    }
  }, [setFollow, scheduleScrollSave, scrollFollowToBottom])

  const flushScrollPosition = useCallback(() => {
    if (saveScrollTimerRef.current !== null) {
      window.clearTimeout(saveScrollTimerRef.current)
      saveScrollTimerRef.current = null
    }
    persistScrollFor(sessionIdRef.current ?? null)
    flushChatScrollMemory()
  }, [persistScrollFor])

  useLayoutEffect(() => {
    return () => {
      flushScrollPosition()
    }
  }, [flushScrollPosition])

  useEffect(() => {
    if (typeof window === 'undefined' || typeof document === 'undefined') return
    const onVisibilityChange = () => {
      if (document.visibilityState === 'hidden') flushScrollPosition()
    }
    window.addEventListener('pagehide', flushScrollPosition)
    document.addEventListener('visibilitychange', onVisibilityChange)
    return () => {
      window.removeEventListener('pagehide', flushScrollPosition)
      document.removeEventListener('visibilitychange', onVisibilityChange)
    }
  }, [flushScrollPosition])

  useEffect(() => {
    return () => {
      if (scrollerCleanupRef.current) {
        scrollerCleanupRef.current()
        scrollerCleanupRef.current = null
      }
      if (saveScrollTimerRef.current !== null) {
        window.clearTimeout(saveScrollTimerRef.current)
        saveScrollTimerRef.current = null
      }
    }
  }, [])

  const pinToLatestProgrammatically = useCallback(() => {
    programmaticScrollRef.current = true
    virtuosoRef.current?.scrollToIndex({ index: 'LAST', align: 'end', behavior: 'auto' })
    if (scrollRafRef.current != null) cancelAnimationFrame(scrollRafRef.current)
    scrollRafRef.current = requestAnimationFrame(() => {
      scrollRafRef.current = null
      programmaticScrollRef.current = false
      if (followRef.current) scrollFollowToBottom(true)
    })
  }, [scrollFollowToBottom])

  const scrollToBottomNow = useCallback(() => {
    setFollow(true)
    atBottomRef.current = true
    initialSettleRef.current = true
    settleDeadlineRef.current = Date.now() + INITIAL_SETTLE_MAX_MS
    setShowScrollToBottom(false)
    pinToLatestProgrammatically()
    scheduleScrollSave()
  }, [pinToLatestProgrammatically, setFollow, scheduleScrollSave])

  const isInitialSettleActive = useCallback(() => {
    if (!initialSettleRef.current) return false
    const deadline = settleDeadlineRef.current
    if (deadline > 0 && Date.now() >= deadline) {
      initialSettleRef.current = false
      return false
    }
    return true
  }, [])

  useLayoutEffect(() => {
    setFollow(true)
    atBottomRef.current = true
    atTopRef.current = false
    userInteractingRef.current = false
    layoutReleasedFollowRef.current = false
    userIntentAtRef.current = Number.NEGATIVE_INFINITY
    wheelUpIntentAtRef.current = Number.NEGATIVE_INFINITY
    initialPinPendingRef.current = true
    initialSettleRef.current = true
    settleDeadlineRef.current = 0
    stickyAskIdsRef.current = pendingAskToolUseId
      ? new Set([pendingAskToolUseId])
      : new Set()
    setShowScrollToBottom(false)
  }, [resolvedSessionId])

  const handleLiveThinkingGrow = useCallback(() => {
    if (!followRef.current) return
    if (typeof document !== 'undefined' && document.hidden) return
    scrollFollowToBottom()
  }, [scrollFollowToBottom])

  const turnEndPinUntilRef = useRef(0)
  const prevChatStateRef = useRef(chatState)
  useLayoutEffect(() => {
    const prev = prevChatStateRef.current
    prevChatStateRef.current = chatState
    if (prev !== 'idle' && chatState === 'idle') {
      turnEndPinUntilRef.current = Date.now() + TURN_END_PIN_GRACE_MS
      if (followRef.current) {
        scrollFollowToBottom()
      }
    }
  }, [chatState, scrollFollowToBottom])

  const loadOlderRetryRef = useRef<number | null>(null)
  const maybeLoadOlderRef = useRef<() => void>(() => {})
  const maybeLoadOlder = useCallback(() => {
    if (!resolvedSessionId) return
    if (isInitialSettleActive()) return
    const st = useChatStore.getState().sessions[resolvedSessionId]
    if (!st || st.historyHasMore !== true || st.historyLoadingOlder === true) return
    const scroller = scrollerElRef.current
    if (scroller !== null && scroller.scrollTop > LOAD_OLDER_THRESHOLD_PX + 800) return
    const nearWall = scroller !== null && scroller.scrollTop < 600
    if (isScrollActive() && !nearWall) {
      if (loadOlderRetryRef.current === null) {
        loadOlderRetryRef.current = window.setTimeout(() => {
          loadOlderRetryRef.current = null
          maybeLoadOlderRef.current()
        }, 180)
      }
      return
    }
    void useChatStore.getState().loadOlderHistory(resolvedSessionId)
  }, [resolvedSessionId, isInitialSettleActive])
  maybeLoadOlderRef.current = maybeLoadOlder

  useEffect(() => {
    return () => {
      if (loadOlderRetryRef.current !== null) {
        window.clearTimeout(loadOlderRetryRef.current)
        loadOlderRetryRef.current = null
      }
    }
  }, [resolvedSessionId])

  useEffect(() => {
    if (historyLoadingOlder) return
    if (!historyHasMore) return
    if (!atTopRef.current) return
    maybeLoadOlder()
  }, [historyLoadingOlder, historyHasMore, maybeLoadOlder])

  useEffect(() => {
    if (!resolvedSessionId) return
    if (target || messages.length <= MAX_IN_MEMORY_MESSAGES) return
    if (!atBottomRef.current || !followRef.current) return
    if (historyLoadingOlder) return
    useChatStore.getState().capMessageWindow(resolvedSessionId)
  }, [resolvedSessionId, chatState, messages.length, historyLoadingOlder, target])

  useEffect(() => {
    setRewindTarget(null)
    setRewindPreview(null)
    setRewindError(null)
    setIsLoadingPreview(false)
    setIsExecutingRewind(false)
    setExecutingRewindChoice(null)
    setRestoreConfirmOpen(false)
    setIsRestoring(false)
    setIsCommittingSendAfterRewind(false)
    setEditingMessage(null)
    editorFocusedRef.current.clear()
    editDraftRestoreRef.current = null
  }, [resolvedSessionId])

  useEffect(() => {
    if (typeof document === 'undefined') return
    const onVisibility = () => {
      if (document.hidden) return
      if (!followRef.current) return
      requestAnimationFrame(() => {
        if (document.hidden) return
        if (!followRef.current) return
        scrollFollowToBottom()
      })
    }
    document.addEventListener('visibilitychange', onVisibility)
    return () => {
      document.removeEventListener('visibilitychange', onVisibility)
    }
  }, [scrollFollowToBottom])

  useEffect(() => {
    if (!resolvedSessionId || !rewindTarget) return

    if (chatState !== 'idle') {
      setIsLoadingPreview(false)
      setRewindPreview(null)
      setRewindError(null)
      return
    }

    let cancelled = false
    setIsLoadingPreview(true)
    setRewindPreview(null)
    setRewindError(null)

    void sessionsApi
      .rewind(resolvedSessionId, {
        userMessageIndex: rewindTarget.userMessageIndex,
        dryRun: true,
      })
      .then((preview) => {
        if (!cancelled) {
          setRewindPreview(preview)
        }
      })
      .catch((error) => {
        if (cancelled) return
        setRewindError(resolveRewindApiError(error, t))
      })
      .finally(() => {
        if (!cancelled) {
          setIsLoadingPreview(false)
        }
      })

    return () => {
      cancelled = true
    }
  }, [resolvedSessionId, rewindTarget, chatState, t])

  const childResultsByParentRef = useRef<Map<string, Map<string, Extract<UIMessage, { type: 'tool_result' }>>>>(new Map())

  const baseMessages = useMemo(() => {
    if (!activeThinkingId) return messages
    let hasActive = false
    for (let i = messages.length - 1; i >= 0; i--) {
      const m = messages[i]
      if (!m) continue
      if (m.type === 'thinking' && m.id === activeThinkingId) {
        hasActive = true
        break
      }
    }
    if (!hasActive) return messages
    return messages.filter(
      (m) => !(m.type === 'thinking' && m.id === activeThinkingId),
    )
  }, [messages, activeThinkingId])

  const pendingAskToolUseId = useMemo(() => {
    if (!pendingPermission) return null
    return isAskQuestionToolName(pendingPermission.toolName)
      ? (pendingPermission.toolUseId ?? null)
      : null
  }, [pendingPermission])

  const stickyAskIdsRef = useRef<Set<string>>(new Set())
  if (pendingAskToolUseId) stickyAskIdsRef.current.add(pendingAskToolUseId)

  const { toolResultMap, renderItems, childToolCallsByParent } = useMemo(
    () => buildRenderModel(baseMessages, pendingAskToolUseId, stickyAskIdsRef.current),
    [baseMessages, pendingAskToolUseId],
  )

  const childResultsByParent = useMemo(() => {
    const cache = childResultsByParentRef.current
    const next = new Map<
      string,
      Map<string, Extract<UIMessage, { type: 'tool_result' }>>
    >()
    for (const [parentId, calls] of childToolCallsByParent.entries()) {
      const built = new Map<string, Extract<UIMessage, { type: 'tool_result' }>>()
      let signature = `${calls.length}`
      for (const c of calls) {
        const r = toolResultMap.get(c.toolUseId)
        if (r) {
          built.set(c.toolUseId, r)
          signature += `|${c.toolUseId}=${r.id}`
        } else {
          signature += `|${c.toolUseId}=∅`
        }
      }
      const previous = cache.get(parentId)
      if (
        previous &&
        previous.size === built.size &&
        signatureMatches(previous, built)
      ) {
        next.set(parentId, previous)
      } else {
        next.set(parentId, built)
        void signature
      }
    }
    childResultsByParentRef.current = next
    return next
  }, [childToolCallsByParent, toolResultMap])

  const subagentTimelineKeys = useChatStore(
    useShallow((s) => {
      const rec = resolvedSessionId
        ? s.sessions[resolvedSessionId]?.subagentTimelines
        : undefined
      return rec ? Object.keys(rec) : EMPTY_TIMELINE_KEYS
    }),
  )
  const foldedParentIds = useMemo(
    () => new Set(subagentTimelineKeys),
    [subagentTimelineKeys],
  )

  const prevListRenderItemsRef = useRef<RenderItem[]>([])
  const listRenderItems = useMemo(() => {
    let end = renderItems.length
    if (chatState === 'idle' && !hasStreamingText) {
      while (end > 0) {
        const item = renderItems[end - 1]!
        if (
          item.kind === 'message' &&
          item.message.type === 'thinking' &&
          !item.message.content.trim()
        ) {
          end -= 1
        } else {
          break
        }
      }
    }
    const trimmed = end === renderItems.length ? renderItems : renderItems.slice(0, end)
    const isFoldedSubagentChunk = (item: RenderItem) =>
      item.kind === 'message' &&
      item.message.type === 'subagent_chunk' &&
      !!item.message.parentToolUseId &&
      foldedParentIds.has(item.message.parentToolUseId)
    const result = trimmed.some(isFoldedSubagentChunk)
      ? trimmed.filter((item) => !isFoldedSubagentChunk(item))
      : trimmed
    const prev = prevListRenderItemsRef.current
    if (prev !== result && prev.length === result.length) {
      let identical = true
      for (let i = 0; i < result.length; i++) {
        if (prev[i] !== result[i]) {
          identical = false
          break
        }
      }
      if (identical) return prev
    }
    prevListRenderItemsRef.current = result
    return result
  }, [renderItems, chatState, hasStreamingText, foldedParentIds])

  const renderKeys = useMemo(() => listRenderItems.map(renderItemKey), [listRenderItems])

  const [scrollRestore, setScrollRestore] = useState<ScrollRestorePlan>(() =>
    planScrollRestore(resolvedSessionId ?? null, listRenderItems, renderKeys, 0),
  )
  const scrollReplanRef = useRef<{ sessionId: string | null; awaitingHistory: boolean }>({
    sessionId: resolvedSessionId ?? null,
    awaitingHistory: scrollRestore.decided && scrollRestore.missed && !historyLoaded,
  })
  if (
    !scrollRestore.decided &&
    scrollRestore.sessionId === (resolvedSessionId ?? null) &&
    renderKeys.length > 0
  ) {
    const plan = planScrollRestore(
      resolvedSessionId ?? null,
      listRenderItems,
      renderKeys,
      scrollRestore.mountNonce,
    )
    scrollReplanRef.current = {
      sessionId: resolvedSessionId ?? null,
      awaitingHistory: plan.missed && !historyLoaded,
    }
    setScrollRestore(
      plan.snapshot || plan.anchor ? { ...plan, mountNonce: plan.mountNonce + 1 } : plan,
    )
  } else if (
    scrollRestore.decided &&
    scrollRestore.sessionId === (resolvedSessionId ?? null) &&
    scrollReplanRef.current.sessionId === (resolvedSessionId ?? null) &&
    scrollReplanRef.current.awaitingHistory &&
    historyLoaded
  ) {
    scrollReplanRef.current = { sessionId: resolvedSessionId ?? null, awaitingHistory: false }
    if (followRef.current && initialSettleRef.current) {
      const plan = planScrollRestore(
        resolvedSessionId ?? null,
        listRenderItems,
        renderKeys,
        scrollRestore.mountNonce,
      )
      if (plan.snapshot || plan.anchor) {
        initialPinPendingRef.current = true
        setScrollRestore({ ...plan, mountNonce: plan.mountNonce + 1 })
      }
    }
  }

  useLayoutEffect(() => {
    renderKeysRef.current = renderKeys
    renderItemsRef.current = listRenderItems
  }, [renderKeys, listRenderItems])

  useLayoutEffect(() => {
    if (!initialPinPendingRef.current) return
    if (listRenderItems.length === 0) return
    if (!scrollRestore.decided || scrollRestore.sessionId !== (resolvedSessionId ?? null)) return
    initialPinPendingRef.current = false
    if (scrollRestore.snapshot || scrollRestore.anchor) {
      initialSettleRef.current = false
      setFollow(false)
      atBottomRef.current = false
      setShowScrollToBottom(true)
      return
    }
    initialSettleRef.current = true
    settleDeadlineRef.current = Date.now() + INITIAL_SETTLE_MAX_MS
    setFollow(true)
    atBottomRef.current = true
    setShowScrollToBottom(false)
    requestAnimationFrame(() => {
      pinToLatestProgrammatically()
    })
  }, [resolvedSessionId, listRenderItems.length, pinToLatestProgrammatically, scrollRestore, setFollow])

  const lastUserMessageId = useMemo(() => {
    for (let i = messages.length - 1; i >= 0; i--) {
      const m = messages[i]
      if (m?.type === 'user_text') return m.id
    }
    return null
  }, [messages])
  const lastUserMessageRef = useRef<{ sessionId: string | null; id: string | null }>({
    sessionId: resolvedSessionId ?? null,
    id: lastUserMessageId,
  })
  useLayoutEffect(() => {
    const previous = lastUserMessageRef.current
    lastUserMessageRef.current = { sessionId: resolvedSessionId ?? null, id: lastUserMessageId }
    if (previous.sessionId !== (resolvedSessionId ?? null)) return
    if (previous.id === null) return
    if (!lastUserMessageId || lastUserMessageId === previous.id) return
    if (initialPinPendingRef.current) return
    scrollToBottomNow()
  }, [lastUserMessageId, resolvedSessionId, scrollToBottomNow])

  const lastHistoryReloadNonceRef = useRef(historyReloadNonce)
  const prevRenderKeysRef = useRef<string[]>(renderKeys)
  const [renderedSessionId, setRenderedSessionId] = useState(resolvedSessionId)
  if (renderedSessionId !== resolvedSessionId) {
    if (saveScrollTimerRef.current !== null) {
      window.clearTimeout(saveScrollTimerRef.current)
      saveScrollTimerRef.current = null
      persistScrollFor(renderedSessionId ?? null)
    }
    setRenderedSessionId(resolvedSessionId)
    setFirstItemIndex(FIRST_ITEM_INDEX_BASE)
    const switchedPlan = planScrollRestore(
      resolvedSessionId ?? null,
      listRenderItems,
      renderKeys,
      0,
    )
    scrollReplanRef.current = {
      sessionId: resolvedSessionId ?? null,
      awaitingHistory: switchedPlan.decided && switchedPlan.missed && !historyLoaded,
    }
    setScrollRestore(switchedPlan)
    prevRenderKeysRef.current = renderKeys
    lastHistoryReloadNonceRef.current = historyReloadNonce
  } else if (prevRenderKeysRef.current !== renderKeys) {
    const prevKeys = prevRenderKeysRef.current
    prevRenderKeysRef.current = renderKeys
    const firstKey = renderKeys[0]
    const prevFirstKey = prevKeys[0]
    if (prevFirstKey !== undefined && firstKey !== undefined && firstKey !== prevFirstKey) {
      const prevIndexByKey = new Map<string, number>()
      for (let i = 0; i < prevKeys.length; i++) {
        const k = prevKeys[i]
        if (k !== undefined && !prevIndexByKey.has(k)) prevIndexByKey.set(k, i)
      }
      let delta: number | null = null
      for (let i = 0; i < renderKeys.length; i++) {
        const k = renderKeys[i]
        if (k === undefined) continue
        const prevIdx = prevIndexByKey.get(k)
        if (prevIdx !== undefined) {
          delta = i - prevIdx
          break
        }
      }
      if (delta !== null && delta !== 0) {
        setFirstItemIndex((v) => v - delta)
        atTopRef.current = false
      }
    }
  }
  useLayoutEffect(() => {
    if (historyReloadNonce === lastHistoryReloadNonceRef.current) return
    lastHistoryReloadNonceRef.current = historyReloadNonce
    if (!followRef.current) return
    initialSettleRef.current = true
    settleDeadlineRef.current = Date.now() + INITIAL_SETTLE_MAX_MS
    atBottomRef.current = true
    setShowScrollToBottom(false)
    requestAnimationFrame(() => {
      pinToLatestProgrammatically()
    })
  }, [historyReloadNonce, pinToLatestProgrammatically])

  const rewindIndexByMsgId = useMemo(() => buildUserIndexMap(listRenderItems), [listRenderItems])

  const restoreAnchorMsgId = useMemo(() => {
    if (!pendingRewind) return null
    for (const item of listRenderItems) {
      if (item.kind !== 'message') continue
      const msg = item.message
      if (msg.type === 'user_text' && msg.superseded) {
        return msg.id
      }
    }
    return null
  }, [listRenderItems, pendingRewind])

  const assistantTurnCopyByMsgId = useMemo(
    () => buildAssistantTurnCopyMap(messages),
    [messages],
  )

  const lastAssistantTextMsgId = useMemo(() => {
    for (let i = messages.length - 1; i >= 0; i--) {
      const m = messages[i]
      if (m && m.type === 'assistant_text') return m.id
    }
    return null
  }, [messages])

  const latestTurnToolUseIds = useMemo(() => {
    const ids = new Set<string>()
    for (let i = messages.length - 1; i >= 0; i--) {
      const m = messages[i]
      if (!m) continue
      if (m.type === 'user_text') break
      if (m.type === 'tool_use') ids.add(m.toolUseId)
    }
    return ids
  }, [messages])

  const sessionIdle = chatState === 'idle'

  const closeRewindModal = useCallback(() => {
    if (isExecutingRewind) return
    setRewindTarget(null)
    setRewindPreview(null)
    setRewindError(null)
    setIsLoadingPreview(false)
  }, [isExecutingRewind])

  const handleConfirmRewind = useCallback(async (revertFiles: boolean) => {
    if (!resolvedSessionId || !rewindTarget || isExecutingRewind) return

    setIsExecutingRewind(true)
    setExecutingRewindChoice(revertFiles ? 'revert' : 'no-revert')
    setRewindError(null)

    try {
      if (chatState !== 'idle') {
        stopGeneration(resolvedSessionId)
        await waitForSessionIdle(resolvedSessionId, 15_000)
      }

      const result = await sessionsApi.rewind(resolvedSessionId, {
        userMessageIndex: rewindTarget.userMessageIndex,
        revertFiles,
      })

      const isInlineEditPath = rewindTarget.pendingNewContent !== undefined

      if (isInlineEditPath) {

        if (result.rewindId) {
          try {
            await sessionsApi.commitRewind(resolvedSessionId, result.rewindId)
          } catch {
            addToast({
              type: 'error',
              message: t('chat.rewindCommitFailed'),
              duration: 5000,
            })
          }
        }

        await reloadHistory(resolvedSessionId)

        sendMessage(
          resolvedSessionId,
          rewindTarget.pendingNewContent ?? '',
          rewindTarget.pendingNewAttachments,
        )
        clearInlineEditDraft(resolvedSessionId, rewindTarget.userMessageIndex)

        addToast({
          type: 'success',
          message: result.code.available
            ? t('chat.rewindSuccessWithCode', {
                count: result.conversation.messagesRemoved,
              })
            : t('chat.rewindSuccessConversationOnly', {
                count: result.conversation.messagesRemoved,
              }),
        })

        setEditingMessage(null)
      } else {

        await reloadHistory(resolvedSessionId)
        queueComposerPrefill(resolvedSessionId, {
          text: rewindTarget.content,
          attachments: rewindTarget.attachments,
        })

        addToast({
          type: 'success',
          message: result.code.available
            ? t('chat.rewindSuccessWithCode', {
                count: result.conversation.messagesRemoved,
              })
            : t('chat.rewindSuccessConversationOnly', {
                count: result.conversation.messagesRemoved,
              }),
        })
      }

      setRewindTarget(null)
      setRewindPreview(null)
    } catch (error) {
      setRewindError(resolveRewindApiError(error, t))
    } finally {
      setIsExecutingRewind(false)
      setExecutingRewindChoice(null)
    }
  }, [
    addToast,
    chatState,
    isExecutingRewind,
    queueComposerPrefill,
    reloadHistory,
    resolvedSessionId,
    rewindTarget,
    sendMessage,
    stopGeneration,
    t,
  ])

  const sessionWorkDir = activeSessionMeta?.workDir ?? null

  const footerContext = useMemo<ListFooterContext>(
    () => ({
      resolvedSessionId: resolvedSessionId ?? null,
      workDir: sessionWorkDir,
      onLiveThinkingGrow: handleLiveThinkingGrow,
    }),
    [resolvedSessionId, sessionWorkDir, handleLiveThinkingGrow],
  )

  const handleEditorDraftChange = useCallback(
    (userMessageIndex: number, original: string, text: string) => {
      if (!resolvedSessionId) return
      saveInlineEditDraft(resolvedSessionId, userMessageIndex, original, text)
    },
    [resolvedSessionId],
  )

  const handleEditorAutoFocused = useCallback((messageId: string) => {
    editorFocusedRef.current.add(messageId)
  }, [])

  const handleEditorCancel = useCallback(
    (messageId: string, userMessageIndex: number) => {
      if (resolvedSessionId) clearInlineEditDraft(resolvedSessionId, userMessageIndex)
      editorFocusedRef.current.delete(messageId)
      setEditingMessage(null)
    },
    [resolvedSessionId],
  )

  useEffect(() => {
    if (!resolvedSessionId || isMemberSession) return
    if (editDraftRestoreRef.current === resolvedSessionId) return
    if (editingMessage) return
    if (rewindIndexByMsgId.size === 0) return
    const drafts = listInlineEditDrafts(resolvedSessionId)
    if (drafts.length === 0) {
      editDraftRestoreRef.current = resolvedSessionId
      return
    }
    const userMessageByIndex = new Map<number, Extract<UIMessage, { type: 'user_text' }>>()
    for (const item of listRenderItems) {
      if (item.kind !== 'message' || item.message.type !== 'user_text') continue
      const index = rewindIndexByMsgId.get(item.message.id)
      if (index !== undefined) userMessageByIndex.set(index, item.message)
    }
    for (const draft of drafts) {
      const target = userMessageByIndex.get(draft.userMessageIndex)
      if (!target) continue
      if (!inlineEditDraftMatches(draft, target.content)) {
        clearInlineEditDraft(resolvedSessionId, draft.userMessageIndex)
        continue
      }
      editDraftRestoreRef.current = resolvedSessionId
      editorFocusedRef.current.add(target.id)
      setEditingMessage({
        messageId: target.id,
        userMessageIndex: draft.userMessageIndex,
        content: target.content,
        attachments: target.attachments,
      })
      return
    }
    if (historyLoaded) editDraftRestoreRef.current = resolvedSessionId
  }, [
    resolvedSessionId,
    isMemberSession,
    editingMessage,
    rewindIndexByMsgId,
    listRenderItems,
    historyLoaded,
  ])

  const handleRequestRewindCb = useCallback(
    (
      message: Extract<UIMessage, { type: 'user_text' }>,
      userMessageIndex: number,
    ) => {
      setRewindTarget({
        userMessageIndex,
        content: message.content,
        attachments: message.attachments,
      })
    },
    [],
  )
  const handleRequestRestoreCb = useCallback(() => {
    setRestoreConfirmOpen(true)
  }, [])
  const handleEditAsDraftCb = useCallback(
    (
      message: Extract<UIMessage, { type: 'user_text' }>,
      userMessageIndex: number,
    ) => {
      setEditingMessage({
        messageId: message.id,
        userMessageIndex,
        content: message.content,
        attachments: message.attachments,
      })
    },
    [],
  )

  const onRequestRewindHandler = !isMemberSession ? handleRequestRewindCb : undefined
  const onRequestRestoreHandler = !isMemberSession ? handleRequestRestoreCb : undefined
  const onEditAsDraftHandler =
    !isMemberSession && resolvedSessionId ? handleEditAsDraftCb : undefined

  const renderListItem = useCallback((item: RenderItem) => {
          if (item.kind === 'explored') {
            const stillStreaming = item.items.some((entry) => {
              if (entry.type === 'thinking') return !sessionIdle && entry.id === activeThinkingId
              if (entry.type === 'tool_use') {
                if (toolResultMap.has(entry.toolUseId)) return false
                return inFlightTools
                  ? entry.toolUseId in inFlightTools
                  : !sessionIdle && latestTurnToolUseIds.has(entry.toolUseId)
              }
              return false
            })
            return (
              <SectionErrorBoundary
                key={item.id}
                label="explored"
                resetKeys={[item.id]}
              >
                <ExploredCard
                  items={item.items}
                  resultMap={toolResultMap}
                  summary={item.summary}
                  isStreaming={stillStreaming}
                  inFlightTools={inFlightTools}
                  awaitingApprovalTools={awaitingApprovalTools}
                  activeThinkingId={activeThinkingId}
                  sessionId={resolvedSessionId}
                  onLiveThinkingGrow={handleLiveThinkingGrow}
                />
              </SectionErrorBoundary>
            )
          }

          const msg = item.message

          const rewindableUserIndex: number | null =
            msg.type === 'user_text' ? rewindIndexByMsgId.get(msg.id) ?? null : null
          const isRestoreAnchor =
            !!restoreAnchorMsgId &&
            msg.type === 'user_text' &&
            msg.id === restoreAnchorMsgId

          if (
            msg.type === 'user_text' &&
            editingMessage &&
            editingMessage.messageId === msg.id &&
            resolvedSessionId
          ) {
            const editingId = msg.id
            const original = editingMessage.content
            const editingIndex = editingMessage.userMessageIndex
            return (
              <InlineUserMessageEditor
                key={msg.id}
                sessionId={resolvedSessionId}
                initialContent={original}
                draftContent={recallInlineEditDraft(resolvedSessionId, editingIndex, original)}
                initialAttachments={editingMessage.attachments}
                autoFocus={!editorFocusedRef.current.has(editingId)}
                onAutoFocused={() => handleEditorAutoFocused(editingId)}
                onDraftChange={(text) => handleEditorDraftChange(editingIndex, original, text)}
                onCancel={() => handleEditorCancel(editingId, editingIndex)}
                onSubmit={(newContent, newAttachments) => {
                  if (!editingMessage) return
                  setRewindTarget({
                    userMessageIndex: editingMessage.userMessageIndex,
                    content: editingMessage.content,
                    attachments: editingMessage.attachments,
                    pendingNewContent: newContent,
                    pendingNewAttachments: newAttachments,
                  })
                }}
              />
            )
          }

          const turnCopy =
            msg.type === 'assistant_text'
              ? assistantTurnCopyByMsgId.get(msg.id) ?? null
              : null

          const resolvedToolResult =
            msg.type === 'tool_use'
              ? (() => {
                  const r = toolResultMap.get(msg.toolUseId)
                  return r ? { content: r.content, isError: r.isError, meta: r.meta } : null
                })()
              : null
          const toolPending = msg.type === 'tool_use' && resolvedToolResult == null
          const toolInLatestTurn =
            msg.type === 'tool_use' && latestTurnToolUseIds.has(msg.toolUseId)
          const toolFlight =
            msg.type === 'tool_use' && inFlightTools ? inFlightTools[msg.toolUseId] : undefined
          const toolLive =
            toolPending &&
            (inFlightTools ? toolFlight !== undefined : toolInLatestTurn && !sessionIdle)
          const toolAwaitingApproval =
            toolLive && msg.type === 'tool_use' && msg.toolUseId in awaitingApprovalTools
          const toolStreaming = toolLive && !toolAwaitingApproval
          const toolInterrupted = toolPending && !toolLive
          const tailMenuEnabled =
            msg.type === 'assistant_text' &&
            chatState === 'idle' &&
            Boolean(turnCopy?.isLastAssistantSegmentInTurn) &&
            Boolean((turnCopy?.fullText ?? '').trim())
          const showThumbs = tailMenuEnabled && msg.id === lastAssistantTextMsgId

          const block = (
            <SectionErrorBoundary key={msg.id} label="message" resetKeys={[msg.id]}>
            <MessageBlock
              message={msg}
              activeThinkingId={activeThinkingId}
              toolStreaming={toolStreaming}
              toolInterrupted={toolInterrupted}
              toolAwaitingApproval={toolAwaitingApproval}
              toolRunStartedAt={toolFlight?.startedAt}
              tailMenuEnabled={tailMenuEnabled}
              showThumbs={showThumbs}
              assistantTurnCopy={turnCopy}
              sessionId={resolvedSessionId}
              sessionWorkDir={sessionWorkDir}
              disableFork={isMemberSession}
              childCalls={
                msg.type === 'tool_use'
                  ? childToolCallsByParent.get(msg.toolUseId) ?? undefined
                  : undefined
              }
              childResults={
                msg.type === 'tool_use'
                  ? childResultsByParent.get(msg.toolUseId) ?? undefined
                  : undefined
              }
              toolResult={resolvedToolResult}
              rewindableUserIndex={rewindableUserIndex}
              isRestoreAnchor={isRestoreAnchor}
              onRequestRewind={onRequestRewindHandler}
              onRequestRestore={onRequestRestoreHandler}
              onEditAsDraft={
                typeof rewindableUserIndex === 'number'
                  ? onEditAsDraftHandler
                  : undefined
              }
              onLiveThinkingGrow={handleLiveThinkingGrow}
            />
            </SectionErrorBoundary>
          )

          return block
  }, [
    chatState,
    sessionIdle,
    activeThinkingId,
    latestTurnToolUseIds,
    inFlightTools,
    awaitingApprovalTools,
    toolResultMap,
    resolvedSessionId,
    handleLiveThinkingGrow,
    rewindIndexByMsgId,
    restoreAnchorMsgId,
    editingMessage,
    assistantTurnCopyByMsgId,
    lastAssistantTextMsgId,
    childToolCallsByParent,
    childResultsByParent,
    sessionWorkDir,
    isMemberSession,
    onRequestRewindHandler,
    onRequestRestoreHandler,
    onEditAsDraftHandler,
    handleEditorAutoFocused,
    handleEditorDraftChange,
    handleEditorCancel,
  ])

  const hitId = target?.id
  const hitIndex = useMemo(() => hitId ? listRenderItems.findIndex(item => item.kind === 'message' && item.message.id === hitId) : -1, [listRenderItems, hitId])
  useEffect(() => {
    const scroller = scrollerElRef.current
    if (!scroller || !target?.query || hitIndex < 0) return
    initialSettleRef.current = false
    layoutReleasedFollowRef.current = false
    setFollow(false)
    const frame = requestAnimationFrame(() => {
      virtuosoRef.current?.scrollToIndex({ index: hitIndex, align: 'center', behavior: 'auto' })
    })
    const cleanup = highlightConversationMatch(scroller, target.query, target.occurrence)
    return () => { cancelAnimationFrame(frame); cleanup() }
  }, [target, hitIndex, setFollow, scrollRestore.mountNonce])

  const itemContent = useCallback(
    (_: number, item: RenderItem) => (
      <div data-conversation-hit={item.kind === 'message' && item.message.id === hitId ? '' : undefined}
        className="mx-auto w-full min-w-0 max-w-[860px] flow-root rounded-xl px-4 data-[conversation-hit]:bg-[var(--color-brand)]/10">
        {renderListItem(item)}
      </div>
    ),
    [renderListItem, hitId],
  )

  return (
    <div className="relative flex flex-1 min-h-0 min-w-0 flex-col">
      {target && <style>{'::highlight(conversation-hit) { color: #231700; background: #ffcc56; }'}</style>}
      <CuratorDocumentViewer />
      <Virtuoso<RenderItem, ListFooterContext>
        key={`${resolvedSessionId ?? '__none__'}:${scrollRestore.mountNonce}`}
        ref={virtuosoRef}
        scrollerRef={handleScrollerRef}
        className="flex-1 message-list-scroll"
        data={listRenderItems}
        context={footerContext}
        computeItemKey={(_, item) => renderItemKey(item)}
        firstItemIndex={firstItemIndex}
        restoreStateFrom={scrollRestore.snapshot ?? undefined}
        initialTopMostItemIndex={
          scrollRestore.snapshot
            ? undefined
            : scrollRestore.anchor
              ? {
                  index: Math.min(
                    scrollRestore.anchor.index,
                    Math.max(0, listRenderItems.length - 1),
                  ),
                  align: 'start',
                  offset: scrollRestore.anchor.offset,
                }
              : Math.max(0, listRenderItems.length - 1)
        }
        followOutput={false}
        totalListHeightChanged={() => {
          if (!followRef.current) return
          if (typeof document !== 'undefined' && document.hidden) return
          if (isInitialSettleActive()) {
            pinToLatestProgrammatically()
            return
          }
          if (selectionActiveRef.current) return
          if (
            chatState === 'idle' &&
            Date.now() >= turnEndPinUntilRef.current &&
            performance.now() - userIntentAtRef.current <= USER_LAYOUT_INTENT_WINDOW_MS
          ) {
            const node = scrollerElRef.current
            if (
              node &&
              node.scrollHeight - node.scrollTop - node.clientHeight >
                AUTO_SCROLL_REARM_THRESHOLD_PX
            ) {
              setFollow(false)
              layoutReleasedFollowRef.current = true
              setShowScrollToBottom(true)
            }
            return
          }
          scrollFollowToBottom()
        }}
        atBottomStateChange={(atBottom) => {
          atBottomRef.current = atBottom
          if (atBottom) {
            if (layoutReleasedFollowRef.current) {
              layoutReleasedFollowRef.current = false
              if (!followRef.current) setFollow(true)
            }
            setShowScrollToBottom(false)
          } else if (!followRef.current) {
            setShowScrollToBottom(true)
          }
        }}
        atTopStateChange={(atTop) => {
          atTopRef.current = atTop
          if (atTop) maybeLoadOlder()
        }}
        atTopThreshold={LOAD_OLDER_THRESHOLD_PX}
        atBottomThreshold={AUTO_SCROLL_BOTTOM_THRESHOLD_PX}
        defaultItemHeight={64}
        increaseViewportBy={{ top: 800, bottom: 320 }}
        startReached={maybeLoadOlder}
        components={VIRTUOSO_COMPONENTS}
        itemContent={itemContent}
      />

      {}
      <Modal
        open={Boolean(rewindTarget)}
        onClose={closeRewindModal}
        title={t('chat.rewindModalTitleSubmit')}

        width={580}
        footer={
          <>
            <Button
              variant="ghost"
              onClick={closeRewindModal}
              disabled={isExecutingRewind}
            >
              {t('common.cancel')}
            </Button>
            <Button
              variant="secondary"
              className="whitespace-nowrap"
              onClick={() => {
                void handleConfirmRewind(false)
              }}
              loading={executingRewindChoice === 'no-revert'}
              disabled={
                isLoadingPreview ||
                Boolean(rewindError) ||
                (isExecutingRewind && executingRewindChoice !== 'no-revert')
              }
            >
              {t('chat.rewindContinueOnly')}
            </Button>
            <Button
              variant="primary"
              className="whitespace-nowrap"
              onClick={() => {
                void handleConfirmRewind(true)
              }}
              loading={executingRewindChoice === 'revert'}
              disabled={
                isLoadingPreview ||
                Boolean(rewindError) ||
                (isExecutingRewind && executingRewindChoice !== 'revert')
              }
              icon={
                executingRewindChoice !== 'revert' ? (
                  <span className="material-symbols-outlined text-[16px]">undo</span>
                ) : undefined
              }
            >
              {t('chat.rewindContinueAndRevert')}
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          {chatState !== 'idle' && !rewindPreview ? (
            <p className="text-sm leading-relaxed text-[var(--color-text-secondary)]">
              {t('chat.rewindWaitingIdle')}
            </p>
          ) : isLoadingPreview && !rewindPreview ? (
            <p className="text-sm leading-relaxed text-[var(--color-text-secondary)]">
              {t('chat.rewindLoading')}
            </p>
          ) : (
            <p className="text-sm leading-relaxed text-[var(--color-text-secondary)]">
              {(() => {
                const messageCount = rewindPreview?.conversation.messagesRemoved ?? 0
                const fileCount = rewindPreview?.code.filesChanged.length ?? 0
                return fileCount > 0
                  ? t('chat.rewindModalBody', { fileCount, messageCount })
                  : t('chat.rewindModalBodyNoFiles', { messageCount })
              })()}
            </p>
          )}

          {rewindError && (
            <div className="rounded-[var(--radius-md)] border border-[var(--color-error)]/30 bg-[var(--color-error-container)]/22 px-3 py-2 text-xs text-[var(--color-error)]">
              {rewindError}
            </div>
          )}
        </div>
      </Modal>

      <Modal
        open={restoreConfirmOpen}
        onClose={() => {
          if (!isRestoring) setRestoreConfirmOpen(false)
        }}
        title={t('chat.restoreConfirmTitle')}
        footer={
          <>
            <Button
              variant="ghost"
              onClick={() => setRestoreConfirmOpen(false)}
              disabled={isRestoring}
            >
              {t('common.cancel')}
            </Button>
            <Button
              loading={isRestoring}
              onClick={() => {
                if (!resolvedSessionId) return
                setIsRestoring(true)
                void restoreRewindAction(resolvedSessionId)
                  .then(() => {
                    setRestoreConfirmOpen(false)
                  })
                  .finally(() => {
                    setIsRestoring(false)
                  })
              }}
              icon={
                !isRestoring ? (
                  <span className="material-symbols-outlined text-[16px]">restore</span>
                ) : undefined
              }
            >
              {t('chat.restoreConfirmConfirm')}
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <p className="text-sm leading-relaxed text-[var(--color-text-secondary)]">
            {(() => {
              const fileCount = pendingRewind?.filesChanged.length ?? 0
              return fileCount > 0
                ? t('chat.restoreConfirmBody', { fileCount })
                : t('chat.restoreConfirmBodyNoFiles')
            })()}
          </p>
          {pendingRewind && pendingRewind.filesChanged.length > 0 && (
            <div className="rounded-[var(--radius-lg)] border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-4 py-3">
              <div className="flex flex-wrap gap-2">
                {pendingRewind.filesChanged.slice(0, 8).map((p) => (
                  <span
                    key={p}
                    className="rounded-full border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 py-1 text-[11px] text-[var(--color-text-secondary)]"
                  >
                    {p}
                  </span>
                ))}
                {pendingRewind.filesChanged.length > 8 && (
                  <span className="rounded-full border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 py-1 text-[11px] text-[var(--color-text-secondary)]">
                    {t('chat.rewindFilesMore', {
                      count: pendingRewind.filesChanged.length - 8,
                    })}
                  </span>
                )}
              </div>
            </div>
          )}
        </div>
      </Modal>

      <Modal
        open={Boolean(pendingSendAfterRewind)}
        onClose={() => {
          if (!isCommittingSendAfterRewind && resolvedSessionId) {
            cancelSendAfterRewind(resolvedSessionId)
          }
        }}
        title={t('chat.sendAfterRewindTitle')}
        footer={
          <>
            <Button
              variant="ghost"
              onClick={() => {
                if (resolvedSessionId) cancelSendAfterRewind(resolvedSessionId)
              }}
              disabled={isCommittingSendAfterRewind}
            >
              {t('common.cancel')}
            </Button>
            <Button
              loading={isCommittingSendAfterRewind}
              onClick={() => {
                if (!resolvedSessionId) return
                setIsCommittingSendAfterRewind(true)
                void confirmSendAfterRewind(resolvedSessionId).finally(() => {
                  setIsCommittingSendAfterRewind(false)
                })
              }}
              icon={
                !isCommittingSendAfterRewind ? (
                  <span className="material-symbols-outlined text-[16px]">send</span>
                ) : undefined
              }
            >
              {t('chat.sendAfterRewindConfirm')}
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <p className="text-sm leading-relaxed text-[var(--color-text-secondary)]">
            {(() => {
              const fileCount = pendingRewind?.filesChanged.length ?? 0
              return fileCount > 0
                ? t('chat.sendAfterRewindBody', { fileCount })
                : t('chat.sendAfterRewindBodyNoFiles')
            })()}
          </p>
          {pendingRewind && pendingRewind.filesChanged.length > 0 && (
            <div className="rounded-[var(--radius-lg)] border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-4 py-3">
              <div className="flex flex-wrap gap-2">
                {pendingRewind.filesChanged.slice(0, 8).map((p) => (
                  <span
                    key={p}
                    className="rounded-full border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 py-1 text-[11px] text-[var(--color-text-secondary)]"
                  >
                    {p}
                  </span>
                ))}
                {pendingRewind.filesChanged.length > 8 && (
                  <span className="rounded-full border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 py-1 text-[11px] text-[var(--color-text-secondary)]">
                    {t('chat.rewindFilesMore', {
                      count: pendingRewind.filesChanged.length - 8,
                    })}
                  </span>
                )}
              </div>
            </div>
          )}
        </div>
      </Modal>
    {showScrollToBottom && (
      <button
        type="button"
        onClick={scrollToBottomNow}
        title={t('chat.scrollToLatestTooltip')}
        aria-label={t('chat.scrollToLatest')}
        className="absolute bottom-4 right-6 z-20 flex h-9 items-center gap-1.5 rounded-full border border-[var(--color-border)] bg-[var(--color-surface)] px-3 text-xs font-medium text-[var(--color-text-primary)] shadow-md hover:bg-[var(--color-surface-hover)] hover:shadow-lg active:scale-95 transition-[background-color,box-shadow,transform] duration-150"
        style={{ backdropFilter: 'blur(6px)' }}
      >
        <span className="material-symbols-outlined text-[16px]">arrow_downward</span>
        <span>{t('chat.scrollToLatest')}</span>
      </button>
    )}
    </div>
  )
}

type MessageBlockProps = {
  message: UIMessage
  activeThinkingId: string | null
  toolResult?: { content: unknown; isError: boolean; meta?: ToolRunMeta } | null
  toolStreaming: boolean
  toolInterrupted?: boolean
  toolAwaitingApproval?: boolean
  toolRunStartedAt?: number
  tailMenuEnabled: boolean
  showThumbs?: boolean
  assistantTurnCopy: AssistantTurnCopyInfo | null
  sessionId?: string | null
  sessionWorkDir?: string | null
  disableFork?: boolean
  rewindableUserIndex?: number | null
  isRestoreAnchor?: boolean
  onRequestRewind?: (
    message: Extract<UIMessage, { type: 'user_text' }>,
    userMessageIndex: number,
  ) => void
  onRequestRestore?: () => void
  onEditAsDraft?: (
    message: Extract<UIMessage, { type: 'user_text' }>,
    userMessageIndex: number,
  ) => void
  childCalls?: Extract<UIMessage, { type: 'tool_use' }>[]
  childResults?: Map<string, Extract<UIMessage, { type: 'tool_result' }>>
  onLiveThinkingGrow?: () => void
}

function areMessageBlockPropsEqual(
  prev: MessageBlockProps,
  next: MessageBlockProps,
): boolean {
  if (prev.message !== next.message) return false
  if (
    (prev.message.id === prev.activeThinkingId) !==
    (next.message.id === next.activeThinkingId)
  )
    return false
  if (prev.onLiveThinkingGrow !== next.onLiveThinkingGrow) return false
  if (prev.toolStreaming !== next.toolStreaming) return false
  if (Boolean(prev.toolInterrupted) !== Boolean(next.toolInterrupted)) return false
  if (Boolean(prev.toolAwaitingApproval) !== Boolean(next.toolAwaitingApproval)) return false
  if (prev.toolRunStartedAt !== next.toolRunStartedAt) return false
  if (prev.tailMenuEnabled !== next.tailMenuEnabled) return false
  if (prev.showThumbs !== next.showThumbs) return false
  if (prev.sessionId !== next.sessionId) return false
  if (prev.sessionWorkDir !== next.sessionWorkDir) return false
  if (prev.disableFork !== next.disableFork) return false
  if (prev.rewindableUserIndex !== next.rewindableUserIndex) return false
  if (prev.isRestoreAnchor !== next.isRestoreAnchor) return false
  if (prev.toolResult !== next.toolResult) {
    if (!prev.toolResult || !next.toolResult) return false
    if (
      prev.toolResult.content !== next.toolResult.content ||
      prev.toolResult.isError !== next.toolResult.isError ||
      prev.toolResult.meta !== next.toolResult.meta
    )
      return false
  }
  if (prev.assistantTurnCopy !== next.assistantTurnCopy) {
    if (
      !prev.assistantTurnCopy ||
      !next.assistantTurnCopy ||
      prev.assistantTurnCopy.fullText !== next.assistantTurnCopy.fullText ||
      prev.assistantTurnCopy.isLastAssistantSegmentInTurn !==
        next.assistantTurnCopy.isLastAssistantSegmentInTurn
    ) {
      return false
    }
  }
  if (prev.childCalls !== next.childCalls) {
    if (
      !prev.childCalls ||
      !next.childCalls ||
      prev.childCalls.length !== next.childCalls.length
    ) {
      return false
    }
    for (let i = 0; i < prev.childCalls.length; i++) {
      if (prev.childCalls[i] !== next.childCalls[i]) return false
    }
  }
  if (prev.childResults !== next.childResults) {
    if (
      !prev.childResults ||
      !next.childResults ||
      prev.childResults.size !== next.childResults.size
    ) {
      return false
    }
    for (const [key, value] of prev.childResults) {
      if (next.childResults.get(key) !== value) return false
    }
  }
  if (prev.onRequestRewind !== next.onRequestRewind) return false
  if (prev.onRequestRestore !== next.onRequestRestore) return false
  if (prev.onEditAsDraft !== next.onEditAsDraft) return false
  return true
}

export const MessageBlock = memo(function MessageBlock({
  message,
  activeThinkingId,
  toolResult,
  toolStreaming,
  toolInterrupted = false,
  toolAwaitingApproval = false,
  toolRunStartedAt,
  tailMenuEnabled,
  showThumbs,
  assistantTurnCopy,
  sessionId,
  sessionWorkDir,
  disableFork,
  rewindableUserIndex,
  isRestoreAnchor,
  onRequestRewind,
  onRequestRestore,
  onEditAsDraft,
  childCalls,
  childResults,
  onLiveThinkingGrow,
}: MessageBlockProps) {
  const t = useTranslation()

  const supersededWrap = (node: React.ReactNode) =>
    message.superseded ? (
      <div className="opacity-60 saturate-50 pointer-events-none select-none">
        {node}
      </div>
    ) : (
      node
    )

  switch (message.type) {
    case 'user_text':
      return (
        <UserMessage
          content={message.content}
          attachments={message.attachments}
          pending={message.pending}
          clientMsgId={message.clientMsgId}
          sessionId={sessionId}
          onRewind={
            !isRestoreAnchor &&
            typeof rewindableUserIndex === 'number' &&
            onRequestRewind &&
            !message.superseded
              ? () => onRequestRewind(message, rewindableUserIndex)
              : undefined
          }
          onRestore={isRestoreAnchor && onRequestRestore ? onRequestRestore : undefined}
          rewindLabel={t('chat.rewindActionShort')}
          restoreLabel={t('chat.restoreLastConversation')}
          onEditAsDraft={
            onEditAsDraft &&
            !message.pending &&
            typeof rewindableUserIndex === 'number'
              ? () => onEditAsDraft(message, rewindableUserIndex)
              : undefined
          }
          superseded={message.superseded}
        />
      )
    case 'assistant_text': {
      const fullTurn = assistantTurnCopy?.fullText ?? ''
      const allowTailMenu = tailMenuEnabled
      return supersededWrap(
        <AssistantMessage
          content={message.content}
          assistantTurnCopyText={allowTailMenu ? fullTurn : undefined}
          showThumbs={showThumbs}
          sessionId={sessionId}
          workDir={sessionWorkDir}
          disableFork={disableFork}
        />
      )
    }
    case 'thinking':
      if (message.id === activeThinkingId) {
        return supersededWrap(
          <ActiveThinkingBlock
            sessionId={sessionId ?? null}
            onContentGrow={onLiveThinkingGrow}
          />
        )
      }
      return supersededWrap(
        <ThinkingBlock
          content={message.content}
          isActive={false}
          startedAt={message.startedAt}
          completedAt={message.completedAt}
          sessionId={sessionId ?? null}
          expansionId={message.id}
        />
      )
    case 'tool_use': {
      if (isAskQuestionToolName(message.toolName)) {
        return supersededWrap(
          <AskUserQuestion
            toolUseId={message.toolUseId}
            input={message.input}
            result={toolResult?.content}
            sessionId={sessionId}
          />
        )
      }
      return supersededWrap(
        <ToolCard
          toolName={message.toolName}
          toolUseId={message.toolUseId}
          input={message.input}
          result={toolResult ?? null}
          isStreaming={toolStreaming}
          interrupted={toolInterrupted}
          awaitingApproval={toolAwaitingApproval}
          runStartedAt={toolRunStartedAt}
          argsStreaming={message.pendingArgs !== undefined && !toolInterrupted}
          codingMode={message.codingMode ?? null}
          codingModeAuto={message.codingModeAuto === true}
          debugSubmode={message.debugSubmode ?? null}
          parentSessionId={sessionId}
          toolTimestamp={message.timestamp}
          childCalls={childCalls}
          childResults={childResults}
        />
      )
    }
    case 'tool_result': {
      if (!message.isError) return null
      const errorSummary = orphanErrorSummary(message.content)
      return supersededWrap(
        <div
          role="status"
          className="mb-2 flex min-w-0 items-start gap-2 rounded-lg border border-[var(--color-error)]/20 bg-[var(--color-error-container)]/20 px-3 py-1.5 text-[12px] text-[var(--color-error)]"
        >
          <span className="material-symbols-outlined shrink-0 text-[14px] leading-[18px]" aria-hidden>
            error
          </span>
          <span className="shrink-0 font-medium leading-[18px]">{t('chat.orphanToolError')}</span>
          {errorSummary && (
            <span
              className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[11px] leading-[18px] text-[var(--color-on-error-container)]/85"
              title={errorSummary}
            >
              {errorSummary}
            </span>
          )}
        </div>
      )
    }
    case 'permission_request':
      return supersededWrap(
        <PermissionDialog
          requestId={message.requestId}
          toolName={message.toolName}
          input={message.input}
          description={message.description}
          sessionId={sessionId}
        />
      )
    case 'error': {
      const { friendly, technicalDetail } = resolveErrorDisplay(message, t)
      return supersededWrap(
        <div className="mb-2 min-w-0 px-4 py-2 rounded-lg border border-[var(--color-error)]/20 bg-[var(--color-error-container)]/28 text-sm text-[var(--color-error)] [overflow-wrap:anywhere]">
          <strong>{t('chat.errorLabel')}</strong> {friendly}
          {technicalDetail && (
            <details className="mt-1 group">
              <summary className="cursor-pointer text-xs text-[var(--color-on-error-container)]/75 hover:text-[var(--color-on-error-container)] select-none">
                {t('chat.errorDetails')}
              </summary>
              <pre className="mt-1 whitespace-pre-wrap break-words font-[var(--font-mono)] text-[11px] leading-[1.5] text-[var(--color-on-error-container)]/85 max-h-64 overflow-y-auto">
                {technicalDetail}
              </pre>
            </details>
          )}
        </div>
      )
    }
    case 'task_summary':
      return supersededWrap(<InlineTaskSummary tasks={message.tasks} />)
    case 'system': {
      const systemContent = message.content ?? ''
      if (systemContent.startsWith('[Pair Checkpoint]')) {
        return supersededWrap(
          <PairCheckpointCard superseded={message.superseded} />
        )
      }
      return supersededWrap(
        <div className="mb-2 min-w-0 text-center text-xs text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">
          {systemContent}
        </div>
      )
    }
    case 'file_edit':
      return supersededWrap(
        <FileEditNotification
          path={message.path}
          additions={message.additions}
          deletions={message.deletions}
          diff={message.diff}
          editBatchId={message.editBatchId}
        />
      )
    case 'command_preview':
      return supersededWrap(
        <CommandPreviewCard
          toolName={message.toolName}
          input={message.input}
        />
      )
    case 'subagent_chunk':
      return supersededWrap(
        <SubagentChunkBlock
          agentId={message.agentId}
          delta={message.delta}
          chunkKind={message.chunkKind}
          taskId={message.taskId}
        />
      )
    case 'plan_question_answers':
      return (
        <AnswersCard
          items={message.items}
          details={message.details}
          superseded={message.superseded}
        />
      )
    case 'plan_card':
      return (
        <PlanCard
          messageId={message.id}
          planPath={message.planPath}
          fileName={message.fileName}
          title={message.title}
          overview={message.overview}
          todos={message.todos}
          markdown={message.markdown}
          modelLabel={message.modelLabel}
          status={message.status}
          error={message.error}
          superseded={message.superseded}
          sessionId={sessionId}
        />
      )
    case 'mode_switch_card':
      return (
        <ModeSwitchCard
          messageId={message.id}
          planPath={message.planPath}
          targetMode={message.targetMode}
          status={message.status}
          superseded={message.superseded}
          sessionId={sessionId}
          handoffKind={message.handoffKind}
        />
      )
    case 'plan_progress':
      return (
        <PlanProgressCard
          planPath={message.planPath}
          title={message.title}
          todos={message.todos}
          superseded={message.superseded}
          handoffKind={message.handoffKind}
        />
      )
    case 'curator_card':
      return supersededWrap(
        <CuratorCard
          messageId={message.id}
          sessionId={sessionId}
          slug={message.slug}
          template={message.template}
          templateId={message.templateId}
          finalMdPath={message.finalMdPath}
          implBlueprintPath={message.implBlueprintPath}
          docxPath={message.docxPath}
          title={message.title}
          summary={message.summary}
          finalChars={message.finalChars}
          fallbackBody={message.fallbackBody}
          fallbackTruncated={message.fallbackTruncated}
        />
      )
    case 'plan_mode_blocked':
      return (
        <PlanModeBlockedNotice
          tools={message.tools}
          superseded={message.superseded}
          mode={(message.mode as never) ?? 'plan'}
          reason={message.reason ?? 'plan'}
          detail={message.detail}
        />
      )
    case 'context_compressed':
      return (
        <ContextCompressedNotice
          tokensBefore={message.tokensBefore}
          tokensAfter={message.tokensAfter}
          superseded={message.superseded}
        />
      )
  }
}, areMessageBlockPropsEqual)
