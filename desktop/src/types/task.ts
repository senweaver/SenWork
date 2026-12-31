// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { CodingModeId } from './codingMode'
import type { PermissionMode } from './settings'

export type TaskNotificationConfig = {
  enabled: boolean
  channels: ('telegram' | 'feishu')[]
}

export type TaskTriggerType = 'cron' | 'interval' | 'once' | 'idle' | 'session_end'

export type TaskPriority = 'low' | 'normal' | 'high'

export type TaskType = 'agent' | 'shell' | 'computer'

export type ComputerTaskSpec = {
  mode: 'replay' | 'agent'
  recording?: string
  task?: string
  smart?: boolean
  values?: Record<string, string>
  loop_count?: number
  interval_ms?: number
  max_steps?: number
  step_delay_ms?: number
}

export type CronTask = {
  id: string
  name: string
  description?: string
  cron: string
  prompt: string
  command?: string
  type?: TaskType
  computer?: ComputerTaskSpec | null
  enabled: boolean
  recurring?: boolean
  permanent?: boolean
  createdAt: number
  lastRunAt?: number
  lastFiredAt?: string | null
  nextRunAt?: number | null
  nextRun?: string | null
  lastResult?: string | null
  permissionMode?: PermissionMode | string
  codingMode?: CodingModeId | string
  model?: string
  folderPath?: string
  useWorktree?: boolean
  notification?: TaskNotificationConfig | null
  triggerType?: TaskTriggerType
  everyMs?: number
  runAt?: string
  afterIdleMs?: number
  maxDurationMs?: number
  requireIdleMs?: number
  priority?: TaskPriority
  allowedTools?: string[]
  deleteAfterRun?: boolean
}

export type CreateTaskInput = {
  name: string
  description?: string
  cron?: string
  prompt?: string
  command?: string
  type?: TaskType
  computer?: ComputerTaskSpec
  enabled?: boolean
  recurring?: boolean
  permanent?: boolean
  permissionMode?: PermissionMode | string
  codingMode?: CodingModeId | string
  model?: string
  folderPath?: string
  useWorktree?: boolean
  notification?: TaskNotificationConfig | null
  triggerType?: TaskTriggerType
  everyMs?: number
  runAt?: string
  afterIdleMs?: number
  maxDurationMs?: number
  requireIdleMs?: number
  priority?: TaskPriority
  allowedTools?: string[]
}

export type TaskRunStatus = 'running' | 'completed' | 'failed' | 'timeout' | 'interrupted'

export type TaskRun = {
  id: string
  taskId: string
  taskName: string
  taskType?: TaskType
  startedAt: string
  completedAt?: string
  status: TaskRunStatus
  prompt?: string
  output?: string
  error?: string
  exitCode?: number
  durationMs?: number
  sessionId?: string
}

export type BatchTaskAction = 'enable' | 'pause' | 'delete'

export type BatchTaskResult = {
  id: string
  ok: boolean
  error?: string
}

export type BatchTaskResponse = {
  ok: boolean
  results: BatchTaskResult[]
}
