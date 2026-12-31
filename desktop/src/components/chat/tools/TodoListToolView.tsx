// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { useChatStore } from '../../../stores/chatStore'
import { extractTextContent, inputArray, inputBool } from '../../../utils/toolFormatters'
import { ErrorBanner, ToolChip } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

type TodoStatus = 'pending' | 'in_progress' | 'completed' | 'cancelled'

type TodoEntry = {
  key: string
  id: string
  content: string
  activeForm?: string
  status: TodoStatus
  priority?: string
}

const TODO_TOOLS = new Set(['todo_write', 'TodoWrite'])

function normalizeStatus(raw: unknown): TodoStatus {
  if (typeof raw !== 'string') return 'pending'
  const v = raw.trim().toLowerCase()
  if (v === 'completed' || v === 'done' || v === 'finished') return 'completed'
  if (v === 'in_progress' || v === 'in-progress' || v === 'inprogress' || v === 'doing') return 'in_progress'
  if (v === 'cancelled' || v === 'canceled' || v === 'skipped') return 'cancelled'
  return 'pending'
}

function readTodos(input: unknown): TodoEntry[] {
  const out: TodoEntry[] = []
  inputArray(input, 'todos').forEach((raw, idx) => {
    if (!raw || typeof raw !== 'object') return
    const obj = raw as Record<string, unknown>
    const idRaw = obj.id
    const id = typeof idRaw === 'string' || typeof idRaw === 'number' ? String(idRaw) : ''
    const content =
      typeof obj.content === 'string' ? obj.content : typeof obj.title === 'string' ? obj.title : ''
    out.push({
      key: `${idx}:${id}`,
      id: id || String(idx + 1),
      content,
      activeForm: typeof obj.activeForm === 'string' && obj.activeForm.trim() ? obj.activeForm : undefined,
      status: normalizeStatus(obj.status),
      priority: typeof obj.priority === 'string' && obj.priority.trim() ? obj.priority : undefined,
    })
  })
  return out
}

function useResolvedContent(parentSessionId: string | null | undefined, toolUseId: string, todos: TodoEntry[]): Map<string, string> {
  const missing = useMemo(() => todos.filter((todo) => !todo.content).map((todo) => todo.id), [todos])
  return useMemo(() => {
    const resolved = new Map<string, string>()
    if (missing.length === 0 || !parentSessionId) return resolved
    const messages = useChatStore.getState().sessions[parentSessionId]?.messages
    if (!messages) return resolved
    const pending = new Set(missing)
    let reachedSelf = false
    for (let i = messages.length - 1; i >= 0 && pending.size > 0; i--) {
      const msg = messages[i]!
      if (msg.type !== 'tool_use' || !TODO_TOOLS.has(msg.toolName)) continue
      if (msg.toolUseId === toolUseId) {
        reachedSelf = true
        continue
      }
      if (!reachedSelf) continue
      for (const todo of readTodos(msg.input)) {
        if (todo.content && pending.has(todo.id)) {
          resolved.set(todo.id, todo.content)
          pending.delete(todo.id)
        }
      }
    }
    return resolved
  }, [missing, parentSessionId, toolUseId])
}

function parseNote(result: ToolViewProps['result']): { normalized: boolean; newCount?: number } | null {
  if (!result || result.isError) return null
  const text = extractTextContent(result.content).trim()
  if (!text.startsWith('{')) return null
  try {
    const obj = JSON.parse(text) as Record<string, unknown>
    return {
      normalized: obj.normalized === true,
      newCount: typeof obj.new_count === 'number' ? obj.new_count : undefined,
    }
  } catch {
    return null
  }
}

function dotClass(status: TodoStatus): string {
  switch (status) {
    case 'completed':
      return 'border-[var(--color-success)] bg-[var(--color-success)]'
    case 'in_progress':
      return 'border-[var(--color-warning)] bg-[var(--color-warning)]/30'
    case 'cancelled':
      return 'border-[var(--color-text-tertiary)] bg-[var(--color-text-tertiary)]/30'
    default:
      return 'border-[var(--color-outline-variant)] bg-transparent'
  }
}

function textClass(status: TodoStatus): string {
  switch (status) {
    case 'completed':
      return 'line-through text-[var(--color-text-tertiary)]'
    case 'cancelled':
      return 'line-through text-[var(--color-text-tertiary)] opacity-70'
    case 'in_progress':
      return 'text-[var(--color-text-primary)] font-medium'
    default:
      return 'text-[var(--color-text-primary)]'
  }
}

export function TodoListHeader({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const todos = useMemo(() => readTodos(input), [input])
  const merge = inputBool(input, 'merge') === true
  const note = useMemo(() => parseNote(result), [result])
  const completed = todos.filter((todo) => todo.status === 'completed').length
  const inProgress = todos.filter((todo) => todo.status === 'in_progress').length
  const cancelled = todos.filter((todo) => todo.status === 'cancelled').length

  if (merge) {
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
        <span className="min-w-0 truncate">
          {todos.length === 1 ? t('tool.todo.updateOne') : t('tool.todo.updateSummary', { count: todos.length })}
        </span>
        {completed > 0 && <ToolChip tone="success">{t('tool.todo.completedBadge', { count: completed })}</ToolChip>}
        {inProgress > 0 && <ToolChip tone="warning">{t('tool.todo.inProgressBadge', { count: inProgress })}</ToolChip>}
        {cancelled > 0 && <ToolChip tone="neutral">{t('tool.todo.cancelledBadge', { count: cancelled })}</ToolChip>}
      </span>
    )
  }
  const total = note?.newCount && note.normalized ? Math.max(note.newCount, todos.length) : todos.length
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      <span className="min-w-0 truncate">
        {todos.length > 0 ? t('tool.todo.summary', { total, completed }) : t('tool.todo.empty')}
      </span>
      {inProgress > 0 && <ToolChip tone="warning">{t('tool.todo.inProgressBadge', { count: inProgress })}</ToolChip>}
    </span>
  )
}

function TodoListDetailView({ input, result, parentSessionId, toolUseId }: ToolViewProps) {
  const t = useTranslation()
  const todos = useMemo(() => readTodos(input), [input])
  const resolved = useResolvedContent(parentSessionId, toolUseId, todos)
  const note = useMemo(() => parseNote(result), [result])
  const errorText = result?.isError ? extractTextContent(result.content) : ''

  return (
    <div className="min-w-0 space-y-2">
      {result?.isError && <ErrorBanner text={errorText || t('tool.status.failed')} />}
      {todos.length === 0 ? (
        <div className="text-[11px] text-[var(--color-text-tertiary)]">{t('tool.todo.emptyHint')}</div>
      ) : (
        <ul className="space-y-1">
          {todos.map((todo) => {
            const content = todo.content || resolved.get(todo.id) || ''
            return (
              <li key={todo.key} className="flex min-w-0 items-start gap-2 text-[12px] leading-snug">
                <span
                  className={`mt-[3px] inline-flex h-3 w-3 shrink-0 items-center justify-center rounded-full border ${dotClass(todo.status)}`}
                  aria-label={todo.status}
                />
                <div className="min-w-0 flex-1">
                  <div className={`[overflow-wrap:anywhere] ${textClass(todo.status)}`}>
                    {content || <span className="font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]">#{todo.id}</span>}
                  </div>
                  {todo.status === 'in_progress' && todo.activeForm && todo.activeForm !== content && (
                    <div className="text-[11px] italic text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">{todo.activeForm}</div>
                  )}
                </div>
                {!todo.content && (
                  <span className="shrink-0 font-[var(--font-mono)] text-[9.5px] text-[var(--color-text-tertiary)]">#{todo.id}</span>
                )}
                {todo.priority && (
                  <span className="max-w-[6rem] shrink-0 truncate rounded-full border border-[var(--color-border)] px-1.5 py-0.5 font-[var(--font-mono)] text-[9px] text-[var(--color-text-tertiary)]">
                    {todo.priority}
                  </span>
                )}
              </li>
            )
          })}
        </ul>
      )}
      {note?.normalized && (
        <div className="text-[10.5px] text-[var(--color-text-tertiary)]">{t('tool.todo.mergedNote')}</div>
      )}
    </div>
  )
}

export const TodoListDetail = withToolLinkScope(TodoListDetailView)
