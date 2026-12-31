// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api } from './client'
import type {
  BatchTaskAction,
  BatchTaskResponse,
  CronTask,
  CreateTaskInput,
  TaskRun,
  TaskRunStatus,
} from '../types/task'

type TasksResponse = { tasks: CronTask[] }
type TaskResponse = { task: CronTask }
type RunsResponse = { runs: TaskRun[] }

type RunWire = Partial<TaskRun> & {
  id: string | number
  endedAt?: string
  summary?: string
}

function normalizeStatus(raw: unknown): TaskRunStatus {
  if (raw === 'running' || raw === 'completed' || raw === 'failed' || raw === 'timeout' || raw === 'interrupted') {
    return raw
  }
  if (raw === 'ok' || raw === 'success') return 'completed'
  return 'failed'
}

function normalizeRun(r: RunWire): TaskRun {
  const base = r as TaskRun
  return {
    ...base,
    id: String(r.id),
    status: normalizeStatus(r.status),
    completedAt: base.completedAt ?? r.endedAt,
    output: base.output ?? r.summary,
    error: base.error ?? undefined,
  }
}

export const tasksApi = {
  list() {
    return api.get<TasksResponse>('/api/scheduled-tasks')
  },

  create(input: CreateTaskInput) {
    return api.post<TaskResponse>('/api/scheduled-tasks', input)
  },

  update(id: string, updates: Partial<CronTask>) {
    return api.put<TaskResponse>(`/api/scheduled-tasks/${id}`, updates)
  },

  delete(id: string) {
    return api.delete<{ ok: true }>(`/api/scheduled-tasks/${id}`)
  },

  runTask(id: string) {
    return api.post<{ ok: boolean; started: boolean }>(`/api/scheduled-tasks/${id}/run`, {})
  },

  async getTaskRuns(taskId: string) {
    const res = await api.get<RunsResponse>(`/api/scheduled-tasks/${taskId}/runs`)
    return { runs: res.runs.map((x) => normalizeRun(x as RunWire)) }
  },

  async getAllRuns(limit = 50) {
    const res = await api.get<RunsResponse>(`/api/scheduled-tasks/runs?limit=${limit}`)
    return { runs: res.runs.map((x) => normalizeRun(x as RunWire)) }
  },

  batch(action: BatchTaskAction, ids: string[]) {
    return api.post<BatchTaskResponse>('/api/scheduled-tasks/batch', { action, ids })
  },
}
