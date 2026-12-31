// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import { cliTasksApi } from '../api/cliTasks'
import type { CLITask, TaskStatus } from '../types/cliTask'

export type TodoItem = {
  id?: string | number | null
  content?: string | null
  status?: string | null
  activeForm?: string | null
}

type CLITaskStore = {
  tasksBySessionId: Record<string, CLITask[]>
  resettingBySession: Record<string, boolean>
  expandedBySession: Record<string, boolean>
  completedAndDismissedBySession: Record<string, boolean>
  dismissedCompletionKeyBySession: Record<string, string | null>

  fetchSessionTasks: (sessionId: string) => Promise<void>
  refreshTasks: (sessionId: string) => Promise<void>
  setTasksFromTodos: (todos: TodoItem[], sessionId: string) => void
  mergeTasksFromTodos: (todos: TodoItem[], sessionId: string) => void
  markCompletedAndDismissed: (sessionId: string) => void
  resetCompletedTasks: (sessionId: string) => Promise<void>
  clearTasks: (sessionId: string) => void
  toggleExpanded: (sessionId: string) => void
  finalizeTasksOnTurnEnd: (sessionId: string, stopped?: boolean) => void
}

function buildCompletedTaskKey(tasks: CLITask[]): string | null {
  if (tasks.length === 0 || tasks.some((task) => task.status !== 'completed')) return null

  return tasks
    .map((task) => [
      task.taskListId,
      task.id,
      task.subject,
      task.status,
      task.activeForm ?? '',
      task.owner ?? '',
    ].join('::'))
    .join('|')
}

function resolveDismissState(
  tasks: CLITask[],
  dismissedCompletionKey: string | null,
): { completedAndDismissed: boolean; dismissedCompletionKey: string | null } {
  const completionKey = buildCompletedTaskKey(tasks)
  const keepDismissed = completionKey !== null && completionKey === dismissedCompletionKey

  return {
    completedAndDismissed: keepDismissed,
    dismissedCompletionKey: keepDismissed ? completionKey : null,
  }
}

function mergeKeepCompleted(prev: CLITask[], next: CLITask[]): CLITask[] {
  if (prev.length === 0) return next
  const prevById = new Map(prev.map((task) => [task.id, task]))
  let changed = false
  const merged = next.map((task) => {
    const prior = prevById.get(task.id)
    if (prior && prior.status === 'completed' && task.status !== 'completed') {
      changed = true
      return { ...task, status: 'completed' as TaskStatus }
    }
    return task
  })
  return changed ? merged : next
}

function todoId(todo: TodoItem): string {
  if (typeof todo.id === 'number' && Number.isFinite(todo.id)) return String(todo.id)
  if (typeof todo.id === 'string') return todo.id.trim()
  return ''
}

function todoStatus(todo: TodoItem): TaskStatus | null {
  const status = typeof todo.status === 'string' ? todo.status.trim() : ''
  if (status === 'pending' || status === 'in_progress' || status === 'completed') return status
  return status ? 'pending' : null
}

function todoText(value: string | null | undefined): string | null {
  return typeof value === 'string' && value.trim().length > 0 ? value : null
}

function mapTodosToTasks(todos: TodoItem[], sessionId: string): CLITask[] {
  return todos.map((todo, index) => ({
    id: todoId(todo) || String(index + 1),
    subject: typeof todo.content === 'string' ? todo.content : '',
    description: '',
    activeForm: todoText(todo.activeForm) ?? undefined,
    status: todoStatus(todo) ?? 'pending',
    blocks: [],
    blockedBy: [],
    taskListId: sessionId,
  }))
}

function mergeTodosIntoTasks(
  existing: CLITask[],
  todos: TodoItem[],
  sessionId: string,
): CLITask[] {
  const merged = existing.slice()
  const indexById = new Map<string, number>()
  merged.forEach((task, index) => indexById.set(task.id, index))
  let changed = false
  for (const todo of todos) {
    const id = todoId(todo)
    if (!id) continue
    const content = todoText(todo.content)
    const activeForm = todoText(todo.activeForm)
    const status = todoStatus(todo)
    const position = indexById.get(id)
    if (position === undefined) {
      if (content === null) continue
      indexById.set(id, merged.length)
      merged.push({
        id,
        subject: content,
        description: '',
        activeForm: activeForm ?? undefined,
        status: status ?? 'pending',
        blocks: [],
        blockedBy: [],
        taskListId: sessionId,
      })
      changed = true
      continue
    }
    const current = merged[position]!
    const next: CLITask = {
      ...current,
      ...(status !== null ? { status } : {}),
      ...(content !== null ? { subject: content } : {}),
      ...(activeForm !== null ? { activeForm } : {}),
    }
    if (
      next.status !== current.status ||
      next.subject !== current.subject ||
      next.activeForm !== current.activeForm
    ) {
      merged[position] = next
      changed = true
    }
  }
  return changed ? merged : existing
}

export function foldTodoItems(base: TodoItem[], incoming: TodoItem[]): TodoItem[] {
  const folded: TodoItem[] = base.map((todo, index) => ({
    ...todo,
    id: todoId(todo) || String(index + 1),
  }))
  const indexById = new Map<string, number>()
  folded.forEach((todo, index) => indexById.set(String(todo.id), index))
  for (const todo of incoming) {
    if (!todo || typeof todo !== 'object') continue
    const id = todoId(todo)
    if (!id) continue
    const content = todoText(todo.content)
    const activeForm = todoText(todo.activeForm)
    const status = todoText(todo.status)
    const position = indexById.get(id)
    if (position === undefined) {
      if (content === null) continue
      indexById.set(id, folded.length)
      folded.push({
        id,
        content,
        ...(status !== null ? { status } : {}),
        ...(activeForm !== null ? { activeForm } : {}),
      })
      continue
    }
    folded[position] = {
      ...folded[position],
      ...(content !== null ? { content } : {}),
      ...(status !== null ? { status } : {}),
      ...(activeForm !== null ? { activeForm } : {}),
    }
  }
  return folded
}

export const useCLITaskStore = create<CLITaskStore>((set, get) => ({
  tasksBySessionId: {},
  resettingBySession: {},
  expandedBySession: {},
  completedAndDismissedBySession: {},
  dismissedCompletionKeyBySession: {},

  fetchSessionTasks: async (sessionId) => {
    if (!sessionId) return
    try {
      const { tasks } = await cliTasksApi.getTasksForList(sessionId)
      if (get().resettingBySession[sessionId]) return
      const filtered = tasks.filter((task) => {
        const owner = (task as { taskListId?: string }).taskListId
        return !owner || owner === sessionId
      })
      const normalized = filtered.map((task) => ({
        ...task,
        taskListId: sessionId,
      }))
      set((state) => {
        const prevTasks = state.tasksBySessionId[sessionId] ?? []
        const effective = state.completedAndDismissedBySession[sessionId]
          ? mergeKeepCompleted(prevTasks, normalized)
          : normalized
        const prevKey = state.dismissedCompletionKeyBySession[sessionId] ?? null
        const { completedAndDismissed, dismissedCompletionKey } = resolveDismissState(
          effective,
          prevKey,
        )
        return {
          tasksBySessionId: { ...state.tasksBySessionId, [sessionId]: effective },
          completedAndDismissedBySession: {
            ...state.completedAndDismissedBySession,
            [sessionId]: completedAndDismissed,
          },
          dismissedCompletionKeyBySession: {
            ...state.dismissedCompletionKeyBySession,
            [sessionId]: dismissedCompletionKey,
          },
        }
      })
    } catch {
      if (get().resettingBySession[sessionId]) return
      set((state) => ({
        tasksBySessionId: { ...state.tasksBySessionId, [sessionId]: [] },
        completedAndDismissedBySession: {
          ...state.completedAndDismissedBySession,
          [sessionId]: false,
        },
        dismissedCompletionKeyBySession: {
          ...state.dismissedCompletionKeyBySession,
          [sessionId]: null,
        },
        expandedBySession: {
          ...state.expandedBySession,
          [sessionId]: false,
        },
      }))
    }
  },

  refreshTasks: async (sessionId) => {
    if (!sessionId) return
    try {
      const { tasks } = await cliTasksApi.getTasksForList(sessionId)
      if (get().resettingBySession[sessionId]) return
      const filtered = tasks.filter((task) => {
        const owner = (task as { taskListId?: string }).taskListId
        return !owner || owner === sessionId
      })
      const normalized = filtered.map((task) => ({
        ...task,
        taskListId: sessionId,
      }))
      set((state) => {
        const prevTasks = state.tasksBySessionId[sessionId] ?? []
        const effective = state.completedAndDismissedBySession[sessionId]
          ? mergeKeepCompleted(prevTasks, normalized)
          : normalized
        const prevKey = state.dismissedCompletionKeyBySession[sessionId] ?? null
        const { completedAndDismissed, dismissedCompletionKey } = resolveDismissState(
          effective,
          prevKey,
        )
        return {
          tasksBySessionId: { ...state.tasksBySessionId, [sessionId]: effective },
          completedAndDismissedBySession: {
            ...state.completedAndDismissedBySession,
            [sessionId]: completedAndDismissed,
          },
          dismissedCompletionKeyBySession: {
            ...state.dismissedCompletionKeyBySession,
            [sessionId]: dismissedCompletionKey,
          },
        }
      })
    } catch {

    }
  },

  setTasksFromTodos: (todos, sessionId) => {
    if (!sessionId) return
    const tasks = mapTodosToTasks(todos, sessionId)
    set((state) => {
      const prevKey = state.dismissedCompletionKeyBySession[sessionId] ?? null
      const { completedAndDismissed, dismissedCompletionKey } = resolveDismissState(
        tasks,
        prevKey,
      )
      return {
        tasksBySessionId: { ...state.tasksBySessionId, [sessionId]: tasks },
        completedAndDismissedBySession: {
          ...state.completedAndDismissedBySession,
          [sessionId]: completedAndDismissed,
        },
        dismissedCompletionKeyBySession: {
          ...state.dismissedCompletionKeyBySession,
          [sessionId]: dismissedCompletionKey,
        },
      }
    })
  },

  mergeTasksFromTodos: (todos, sessionId) => {
    if (!sessionId) return
    set((state) => {
      const existing = state.tasksBySessionId[sessionId] ?? []
      const tasks = mergeTodosIntoTasks(existing, todos, sessionId)
      if (tasks === existing) return state
      const prevKey = state.dismissedCompletionKeyBySession[sessionId] ?? null
      const { completedAndDismissed, dismissedCompletionKey } = resolveDismissState(
        tasks,
        prevKey,
      )
      return {
        tasksBySessionId: { ...state.tasksBySessionId, [sessionId]: tasks },
        completedAndDismissedBySession: {
          ...state.completedAndDismissedBySession,
          [sessionId]: completedAndDismissed,
        },
        dismissedCompletionKeyBySession: {
          ...state.dismissedCompletionKeyBySession,
          [sessionId]: dismissedCompletionKey,
        },
      }
    })
  },

  markCompletedAndDismissed: (sessionId) => {
    const tasks = get().tasksBySessionId[sessionId] ?? []
    const completionKey = buildCompletedTaskKey(tasks)
    if (!completionKey) return
    set((state) => ({
      completedAndDismissedBySession: {
        ...state.completedAndDismissedBySession,
        [sessionId]: true,
      },
      dismissedCompletionKeyBySession: {
        ...state.dismissedCompletionKeyBySession,
        [sessionId]: completionKey,
      },
      expandedBySession: { ...state.expandedBySession, [sessionId]: false },
    }))
  },

  resetCompletedTasks: async (sessionId) => {
    const tasks = get().tasksBySessionId[sessionId] ?? []
    const completionKey = buildCompletedTaskKey(tasks)
    if (!sessionId || !completionKey) return
    set((state) => ({
      tasksBySessionId: { ...state.tasksBySessionId, [sessionId]: [] },
      resettingBySession: { ...state.resettingBySession, [sessionId]: true },
      completedAndDismissedBySession: {
        ...state.completedAndDismissedBySession,
        [sessionId]: false,
      },
      dismissedCompletionKeyBySession: {
        ...state.dismissedCompletionKeyBySession,
        [sessionId]: null,
      },
      expandedBySession: { ...state.expandedBySession, [sessionId]: false },
    }))
    try {
      await cliTasksApi.resetTaskList(sessionId)
    } finally {
      set((state) => ({
        resettingBySession: { ...state.resettingBySession, [sessionId]: false },
      }))
    }
  },

  clearTasks: (sessionId) => {
    if (!sessionId) return
    set((state) => {
      const nextTasks = { ...state.tasksBySessionId }
      delete nextTasks[sessionId]
      const nextResetting = { ...state.resettingBySession }
      delete nextResetting[sessionId]
      const nextExpanded = { ...state.expandedBySession }
      delete nextExpanded[sessionId]
      const nextDismissed = { ...state.completedAndDismissedBySession }
      delete nextDismissed[sessionId]
      const nextKey = { ...state.dismissedCompletionKeyBySession }
      delete nextKey[sessionId]
      return {
        tasksBySessionId: nextTasks,
        resettingBySession: nextResetting,
        expandedBySession: nextExpanded,
        completedAndDismissedBySession: nextDismissed,
        dismissedCompletionKeyBySession: nextKey,
      }
    })
  },

  toggleExpanded: (sessionId) => {
    if (!sessionId) return
    set((state) => ({
      expandedBySession: {
        ...state.expandedBySession,
        [sessionId]: !(state.expandedBySession[sessionId] ?? false),
      },
    }))
  },

  finalizeTasksOnTurnEnd: (sessionId, stopped) => {
    if (!sessionId) return
    set((state) => {
      const tasks = state.tasksBySessionId[sessionId] ?? []
      if (tasks.length === 0) return state

      const hasIncomplete = tasks.some((task) => task.status !== 'completed')

      let nextTasks = tasks
      if (hasIncomplete && !stopped) {
        nextTasks = tasks.map((task) =>
          task.status === 'completed'
            ? task
            : { ...task, status: 'completed' as TaskStatus },
        )
      }

      const completionKey = buildCompletedTaskKey(nextTasks)
      if (!completionKey) {
        if (nextTasks === tasks) return state
        return {
          ...state,
          tasksBySessionId: { ...state.tasksBySessionId, [sessionId]: nextTasks },
        }
      }

      return {
        tasksBySessionId: { ...state.tasksBySessionId, [sessionId]: nextTasks },
        completedAndDismissedBySession: {
          ...state.completedAndDismissedBySession,
          [sessionId]: true,
        },
        dismissedCompletionKeyBySession: {
          ...state.dismissedCompletionKeyBySession,
          [sessionId]: completionKey,
        },
        expandedBySession: { ...state.expandedBySession, [sessionId]: false },
      }
    })
  },
}))
