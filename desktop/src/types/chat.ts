// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { PermissionMode } from './settings'
import type { CodingModeId } from './codingMode'
import type { RuntimeSelection } from './runtime'

export type ClientMessage =
  | { type: 'prewarm_session' }
  | {
      type: 'user_message'
      content: string
      attachments?: AttachmentRef[]
      displayContent?: string
      clientMsgId?: string
    }
  | {
      type: 'permission_response'
      requestId: string
      allowed: boolean
      rule?: string
      pattern?: string
      feedback?: string
      toolName?: string
      updatedInput?: Record<string, unknown>
    }
  | { type: 'set_permission_mode'; mode: PermissionMode }
  | { type: 'set_coding_mode'; mode: CodingModeId; scope?: 'session' | 'global'; confirmed?: boolean }
  | ({ type: 'set_runtime_config'; persist?: boolean; requestId?: string } & RuntimeSelection)
  | { type: 'set_pii_config'; data: { enabled: boolean; disabledKinds: string[] } }
  | { type: 'stop_generation' }
  | { type: 'cancel_tool'; sessionId?: string; toolUseId?: string }

  | {
      type: 'start_plan_execution'
      planPath: string
      resume?: boolean
      kind?: 'plan' | 'curator'
    }
  | { type: 'set_debug_submode'; submode: string; params: Record<string, unknown> }
  | { type: 'debug_bind_tab'; tab_id: number }
  | { type: 'debug_unbind_tab'; tab_id: number }
  | { type: 'debug_bind_prototype_ref'; tab_id?: number; figma_url?: string }
  | { type: 'debug_unbind_prototype_ref' }
  | { type: 'ping' }

export type AttachmentRef = {
  type: 'file' | 'image'
  name?: string
  path?: string
  data?: string
  mimeType?: string
}

export type UIAttachment = {
  type: 'file' | 'image'
  name: string
  path?: string
  data?: string
  mimeType?: string
}

export type ServerMessage = ServerMessagePayload & {
  seq?: number
  feedSeq?: number
  turnSeq?: number
  replayTruncated?: boolean
}

export type PermissionSuggestedRule = {
  tool: string
  pattern?: string | null
}

type ServerMessagePayload =
  | { type: 'connected'; sessionId: string }
  | { type: 'user_message_ack'; clientMsgId: string; sessionId?: string }
  | { type: 'content_start'; blockType: 'text' | 'tool_use'; toolName?: string; toolUseId?: string; parentToolUseId?: string }
  | { type: 'content_delta'; text?: string }
  | { type: 'content_reset' }
  | { type: 'content_checkpoint' }
  | {
      type: 'tool_use_complete'
      toolName: string
      toolUseId: string
      input: unknown
      parentToolUseId?: string
      sessionId?: string
      codingMode?: string
      codingModeAuto?: boolean
      debugSubmode?: string
    }
  | {
      type: 'tool_use_args_delta'
      toolName: string
      callIndex: number
      toolUseId?: string
      offset?: number
      text?: string
      argsSnapshot?: string
      resync?: boolean
      sessionId?: string
    }
  | { type: 'tool_output_delta'; toolUseId: string; stream: 'stdout' | 'stderr'; text: string; sessionId?: string }
  | { type: 'tool_result'; toolUseId: string; content: unknown; isError: boolean; parentToolUseId?: string; meta?: ToolRunMeta }
  | {
      type: 'permission_resolved'
      requestId: string
      reason: 'approved' | 'denied' | 'timeout' | 'cancelled' | string
      sessionId?: string
    }
  | {
      type: 'tool_blocked'
      toolName: string
      toolUseId?: string
      input?: unknown
      mode?: string
      reason: 'plan' | 'read_only' | 'tool_not_allowed' | 'truncated' | string
      detail?: string
      sessionId?: string
    }
  | { type: 'plan_progress'; planPath: string; title: string; todos: unknown; timestampMs?: number; handoffKind?: 'plan' | 'curator' }
  | {
      type: 'plan_execution_rejected'
      sessionId?: string
      reason: 'busy' | 'missing_plan' | 'empty_path' | string
      planPath?: string
      kind?: 'plan' | 'curator' | string
    }
  | {
      type: 'permission_request'
      requestId: string
      toolName: string
      toolUseId?: string
      input: unknown
      description?: string
      suggestedRules?: PermissionSuggestedRule[]
      preview?: unknown
      sessionId?: string
    }
  | {
      type: 'approval_rules_updated'
      sessionId?: string
      requestId?: string
      decision?: string
      rules?: unknown[]
      error?: string | null
    }
  | { type: 'message_complete'; usage: TokenUsage }
  | { type: 'thinking'; text: string }
  | { type: 'status'; state: ChatState; verb?: string; elapsed?: number; tokens?: number; detail?: string }
  | { type: 'error'; message: string; code: string; detail?: string; retryable?: boolean }
  | {
      type: 'provider_retry'
      attempt: number
      maxAttempts: number
      waitMs: number
      class: 'engine_overloaded' | 'account_rate_limited' | 'transient' | string
      provider: string
      model: string
      message: string
      discardPendingThinking?: boolean
    }
  | {
      type: 'workspace_busy'
      workspaceKey: string
      currentSessionId?: string | null
    }
  | {
      type: 'system_notification'
      subtype: string
      level?: 'info' | 'warning' | 'error'
      code?: string
      section?: string
      message?: string
      data?: unknown
    }
  | {
      type: 'usage_updated'
      sessionId?: string | null
      codingMode?: string | null
      model?: string
      inputTokens?: number
      outputTokens?: number
      totalTokens?: number
      costUsd?: number
      timestamp?: string
    }
  | {
      type: 'debug_pii_stats'
      total?: number
      counts?: Record<string, number>
    }
  | {
      type: 'debug_submode_set'
      submode?: string
      params?: Record<string, unknown>
    }
  | { type: 'pong' }
  | { type: 'context_compressed'; tokens_before?: number; tokens_after?: number; sessionId?: string }
  | {
      type: 'buddy_event'
      sessionId?: string
      event:
        | { type: 'mood_changed'; mood: string }
        | { type: 'notification'; message: string }
        | { type: 'tip'; tip: string }
      greeting?: string
      showNotifications?: boolean
    }
  | { type: 'task_update'; taskId: string; status: string; progress?: string }
  | {
      type: 'todo_snapshot'
      sessionId: string
      todos: Array<{
        id?: string
        content: string
        status: 'pending' | 'in_progress' | 'completed' | 'cancelled'
        activeForm?: string
        priority?: string | null
      }>
    }
  | { type: 'session_title_updated'; sessionId: string; title: string }
  | {
      type: 'session_history_changed'
      sessionId: string
      reason?: 'rewind' | 'rewind_restore' | 'rewind_commit' | string
      rewindId?: string
      userMessageIndex?: number
    }
  | { type: 'persist_lag'; sessionId: string }
  | {
      type: 'worker_spawned'
      sessionId?: string
      parentToolUseId: string
      workerId: string
      title: string
      model: string
    }
  | {
      type: 'worker_status'
      sessionId?: string
      workerId: string
      status: WorkerStatus
      detail?: string | null
    }
  | {
      type: 'worker_progress'
      sessionId?: string
      workerId: string
      action: string
      detail: string
    }
  | {
      type: 'worker_completed'
      sessionId?: string
      workerId: string
      success: boolean
      summary: string
    }
  | {
      type: 'worker_stopped'
      sessionId?: string
      workerId: string
      reason: string
    }
  | {
      type: 'parent_resumed'
      sessionId?: string
      reason: string
    }

  | {
      type: 'lsp_diagnostics'
      serverId: string
      uri: string
      version?: number | null
      diagnostics: unknown[]
    }
  | { type: 'lsp_install_progress'; serverId: string; phase: string; [key: string]: unknown }
  | {
      type: 'lsp_server_status'
      serverId: string
      languageId: string
      status: string
      reason?: string | null
    }

export type TokenUsage = {
  input_tokens: number
  output_tokens: number
  cache_read_tokens?: number
  cache_creation_tokens?: number
}

export type ChatState =
  | 'idle'
  | 'thinking'
  | 'tool_executing'
  | 'streaming'
  | 'permission_pending'
  | 'awaiting_workers'

export type WorkerStatus = 'pending' | 'running' | 'completed' | 'failed' | 'stopped'

export type WorkerSnapshot = {
  workerId: string
  parentSessionId: string
  parentToolUseId: string
  title: string
  model: string
  status: WorkerStatus
  lastAction?: string | null
  lastDetail?: string | null
  startedAt: number
  finishedAt?: number | null
}

export type WorkerSummaryPayload = {
  worker_id: string
  parent_session_id: string
  parent_tool_use_id: string
  title: string
  model: string
  status: WorkerStatus
  last_action?: string | null
  last_detail?: string | null
  started_at: string
  finished_at?: string | null
}

export type TeamMemberStatus = {
  agentId: string
  role: string
  status: 'running' | 'idle' | 'completed' | 'error'
  currentTask?: string
}

export type AgentTaskNotification = {
  taskId: string
  toolUseId: string
  status: 'completed' | 'failed' | 'stopped'
  summary?: string
  outputFile?: string
}

export type TaskSummaryItem = {
  id: string
  subject: string
  status: 'pending' | 'in_progress' | 'completed'
  activeForm?: string
}

export type ToolResultImage = {
  path: string
  mime?: string
  width?: number
  height?: number
  bytes?: number
}

export type ToolRunMeta = {
  exitCode?: number
  durationMs?: number
  truncated?: boolean
  fullOutputRef?: string
  cwd?: string
  timedOut?: boolean
  interrupted?: boolean
  images?: ToolResultImage[]
}

export type UIMessageCommon = {

  superseded?: boolean

  rawId?: string
}

export type UIMessage =
  | (UIMessageCommon & { id: string; type: 'user_text'; content: string; timestamp: number; attachments?: UIAttachment[]; pending?: boolean; clientMsgId?: string; userMessageIndex?: number })
  | (UIMessageCommon & { id: string; type: 'assistant_text'; content: string; timestamp: number; model?: string })
  | (UIMessageCommon & {
      id: string
      type: 'thinking'
      content: string
      timestamp: number

      startedAt?: number

      completedAt?: number
    })
  | (UIMessageCommon & {
      id: string
      type: 'tool_use'
      toolName: string
      toolUseId: string
      input: unknown
      timestamp: number
      parentToolUseId?: string
      codingMode?: string
      codingModeAuto?: boolean
      debugSubmode?: string
      pendingArgs?: string
      callIndex?: number
    })
  | (UIMessageCommon & {
      id: string
      type: 'tool_result'
      toolUseId: string
      content: unknown
      isError: boolean
      timestamp: number
      parentToolUseId?: string
      meta?: ToolRunMeta
    })
  | (UIMessageCommon & { id: string; type: 'system'; content: string; timestamp: number })
  | (UIMessageCommon & {
      id: string
      type: 'permission_request'
      requestId: string
      toolName: string
      toolUseId?: string
      input: unknown
      description?: string
      timestamp: number
    })
  | (UIMessageCommon & { id: string; type: 'error'; message: string; code: string; detail?: string; timestamp: number })
  | (UIMessageCommon & { id: string; type: 'task_summary'; tasks: TaskSummaryItem[]; timestamp: number })

  | (UIMessageCommon & {
      id: string
      type: 'file_edit'
      path: string
      additions: number
      deletions: number
      diff?: string | null
      editBatchId?: string | null
      reverted?: boolean
      toolUseId?: string
      timestamp: number
    })

  | (UIMessageCommon & {
      id: string
      type: 'command_preview'
      toolName: string
      input: unknown
      timestamp: number
    })

  | (UIMessageCommon & {
      id: string
      type: 'subagent_chunk'
      agentId: string
      delta: string
      chunkKind: string
      taskId?: string
      parentToolUseId?: string
      timestamp: number
    })

  | (UIMessageCommon & {
      id: string
      type: 'plan_question_answers'
      timestamp: number
      items: Array<{ question: string; answer: string | string[] }>
      details?: string
    })

  | (UIMessageCommon & {
      id: string
      type: 'plan_card'
      timestamp: number
      planPath: string
      fileName: string
      title: string
      overview: string
      todos: Array<{
        id: string
        content: string
        status: 'pending' | 'in_progress' | 'completed' | 'cancelled'
        notes?: string | null
      }>

      markdown?: string
      modelLabel?: string
      status: 'writing' | 'completed' | 'failed'
      error?: string

      pendingHydration?: boolean

      sourceToolUseId?: string

      source?: 'update_plan_save' | 'exit_plan_mode'

      wasExecuted?: boolean
    })

  | (UIMessageCommon & {
      id: string
      type: 'mode_switch_card'
      timestamp: number
      planPath: string
      targetMode: CodingModeId
      status: 'pending' | 'switched' | 'dismissed'
      handoffKind?: 'plan' | 'curator'
      awaitingStart?: boolean
      resumed?: boolean
    })

  | (UIMessageCommon & {
      id: string
      type: 'plan_progress'
      timestamp: number
      planPath: string
      title: string
      todos: Array<{
        id: string
        content: string
        status: 'pending' | 'in_progress' | 'completed' | 'cancelled'
        notes?: string | null
      }>
      handoffKind?: 'plan' | 'curator'
    })

  | (UIMessageCommon & {
      id: string
      type: 'curator_card'
      timestamp: number
      slug: string
      template: string
      templateId?: string
      finalMdPath: string
      implBlueprintPath: string
      docxPath?: string
      title: string
      summary?: string
      finalChars?: number
      fallbackBody: string
      fallbackTruncated?: boolean
      sourceToolUseId?: string

      todos?: Array<{
        id: string
        content: string
        status: 'pending' | 'in_progress' | 'completed' | 'cancelled'
        notes?: string | null
      }>

      pendingHydration?: boolean

      wasExecuted?: boolean
    })

  | (UIMessageCommon & {
      id: string
      type: 'plan_mode_blocked'
      timestamp: number
      tools: Array<{ name: string; input?: unknown; toolUseId?: string }>
      mode?: string
      reason?: 'plan' | 'read_only' | 'tool_not_allowed' | 'truncated'
      detail?: string
    })

  | (UIMessageCommon & {
      id: string
      type: 'context_compressed'
      timestamp: number
      tokensBefore?: number
      tokensAfter?: number
    })

export type PendingEdit = {
  path: string
  additions: number
  deletions: number
  editBatchIds: string[]
  firstSeenAt: number
  lastSeenAt: number
}

export type AgentTimelineEntry =
  | { kind: 'text'; text: string }
  | { kind: 'thinking'; text: string }
  | { kind: 'tool_call'; name: string; summary: string }
  | { kind: 'tool_result'; name: string; preview: string; isError: boolean }
  | { kind: 'status'; text: string }

export type AgentTimeline = {
  agentId: string
  taskId?: string
  status: 'running' | 'completed' | 'error'
  entries: AgentTimelineEntry[]
  startedAt: number
  updatedAt: number
  finalOutput?: string
}

export type SubagentTimelineBucket = {
  parentToolUseId: string
  parentToolName: string
  agents: Record<string, AgentTimeline>
}
