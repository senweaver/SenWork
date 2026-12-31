// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import { tasksApi } from '../api/tasks'
import type {
  BatchTaskAction,
  BatchTaskResponse,
  CronTask,
  CreateTaskInput,
  TaskRun,
} from '../types/task'

function errorMessage(err: unknown): string {
  if (err instanceof Error) return err.message
  if (typeof err === 'string') return err
  return String(err)
}

type TaskStore = {
  tasks: CronTask[]
  isLoading: boolean
  error: string | null
  busyIds: Record<string, boolean>
  batchBusy: boolean

  clearError: () => void
  fetchTasks: () => Promise<void>
  createTask: (input: CreateTaskInput) => Promise<CronTask>
  updateTask: (id: string, updates: Partial<CronTask>) => Promise<CronTask>
  deleteTask: (id: string) => Promise<void>
  runTask: (taskId: string) => Promise<void>
  fetchTaskRuns: (taskId: string) => Promise<TaskRun[]>
  fetchAllRuns: (limit?: number) => Promise<TaskRun[]>
  batchTasks: (action: BatchTaskAction, ids: string[]) => Promise<BatchTaskResponse>
}

export const useTaskStore = create<TaskStore>((set, get) => ({
  tasks: [],
  isLoading: false,
  error: null,
  busyIds: {},
  batchBusy: false,

  clearError: () => set({ error: null }),

  fetchTasks: async () => {
    set({ isLoading: true, error: null })
    try {
      const { tasks } = await tasksApi.list()
      set({ tasks, isLoading: false })
    } catch (err) {
      set({ error: errorMessage(err), isLoading: false })
    }
  },

  createTask: async (input) => {
    set({ error: null })
    try {
      const { task } = await tasksApi.create(input)
      set((s) => ({
        tasks: [task, ...s.tasks.filter((item) => item.id !== task.id)],
        error: null,
      }))
      return task
    } catch (err) {
      const message = errorMessage(err)
      set({ error: message })
      throw err
    }
  },

  updateTask: async (id, updates) => {
    set({ error: null })
    try {
      const { task } = await tasksApi.update(id, updates)
      set((s) => ({
        tasks: s.tasks.map((item) => (item.id === id ? task : item)),
        error: null,
      }))
      return task
    } catch (err) {
      const message = errorMessage(err)
      set({ error: message })
      throw err
    }
  },

  deleteTask: async (id) => {
    set({ error: null })
    try {
      await tasksApi.delete(id)
      set((s) => ({
        tasks: s.tasks.filter((item) => item.id !== id),
        error: null,
      }))
    } catch (err) {
      const message = errorMessage(err)
      set({ error: message })
      throw err
    }
  },

  runTask: async (taskId) => {
    set((s) => ({
      error: null,
      busyIds: { ...s.busyIds, [taskId]: true },
    }))
    try {
      await tasksApi.runTask(taskId)
      set((s) => ({
        busyIds: { ...s.busyIds, [taskId]: false },
      }))
      globalThis.setTimeout(() => {
        void get().fetchTasks()
      }, 900)
      globalThis.setTimeout(() => {
        void get().fetchTasks()
      }, 3200)
    } catch (err) {
      const message = errorMessage(err)
      set((s) => ({
        error: message,
        busyIds: { ...s.busyIds, [taskId]: false },
      }))
      throw err
    }
  },

  fetchTaskRuns: async (taskId) => {
    try {
      const { runs } = await tasksApi.getTaskRuns(taskId)
      return runs
    } catch (err) {
      const message = errorMessage(err)
      set({ error: message })
      throw err
    }
  },

  fetchAllRuns: async (limit = 50) => {
    try {
      const { runs } = await tasksApi.getAllRuns(limit)
      return runs
    } catch (err) {
      const message = errorMessage(err)
      set({ error: message })
      throw err
    }
  },

  batchTasks: async (action, ids) => {
    set({ batchBusy: true, error: null })
    try {
      const res = await tasksApi.batch(action, ids)
      const succeeded = new Set(res.results.filter((item) => item.ok).map((item) => item.id))
      if (action === 'delete') {
        set((s) => ({
          tasks: s.tasks.filter((item) => !succeeded.has(item.id)),
        }))
      } else {
        const enabled = action === 'enable'
        set((s) => ({
          tasks: s.tasks.map((item) =>
            succeeded.has(item.id) ? { ...item, enabled } : item,
          ),
        }))
      }
      const failed = res.results.filter((item) => !item.ok)
      if (failed.length > 0) {
        set({
          error: failed
            .map((item) => `${item.id}: ${item.error || 'failed'}`)
            .join('\n'),
        })
      }
      return res
    } catch (err) {
      const message = errorMessage(err)
      set({ error: message })
      throw err
    } finally {
      set({ batchBusy: false })
    }
  },
}))
