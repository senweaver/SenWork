// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo, useState } from 'react'
import { useShallow } from 'zustand/react/shallow'
import { useChatStore } from '../../stores/chatStore'
import { useTranslation } from '../../i18n'
import {
  selectActiveExecutingPlan,
  type PlanExecutionState,
} from '../../utils/activePlanSelector'
import {
  selectActiveExecutingCurator,
  type CuratorExecutionState,
} from '../../utils/activeCuratorSelector'

type Props = {
  sessionId?: string | null
}

const EMPTY_TODOS: ActiveTracker['todos'] = []

type AccentStyle = {
  frame: string
  icon: string
  iconName: string
  bar: string
  barPending: string
  button: string
  notice: string
  activeDot: string
  activeSpinner: string
}

const PLAN_ACCENT: AccentStyle = {
  frame:
    'border-[var(--color-plan-accent)]/55 ring-1 ring-[var(--color-plan-accent)]/25 shadow-[0_4px_22px_-10px_var(--color-plan-accent)]',
  icon: 'text-[var(--color-plan-accent)]',
  iconName: 'description',
  bar: 'bg-[var(--color-plan-accent)]',
  barPending: 'bg-[var(--color-plan-accent)]/40',
  button:
    'bg-[var(--color-plan-accent)] text-[var(--color-on-plan-accent)] hover:bg-[var(--color-plan-accent-hover)]',
  notice: 'border-[var(--color-plan-accent)]/40 bg-[var(--color-plan-accent-container)]',
  activeDot: 'border-[var(--color-plan-accent)] bg-[var(--color-plan-accent)]/20',
  activeSpinner: 'text-[var(--color-plan-accent)]',
}

const CURATOR_ACCENT: AccentStyle = {
  frame:
    'border-[var(--color-curator-accent)]/55 ring-1 ring-[var(--color-curator-accent)]/25 shadow-[0_4px_22px_-10px_var(--color-curator-accent)]',
  icon: 'text-[var(--color-curator-accent)]',
  iconName: 'auto_stories',
  bar: 'bg-[var(--color-curator-accent)]',
  barPending: 'bg-[var(--color-curator-accent)]/40',
  button:
    'bg-[var(--color-curator-accent)] text-[var(--color-on-curator-accent)] hover:bg-[var(--color-curator-accent-hover)]',
  notice: 'border-[var(--color-curator-accent)]/40 bg-[var(--color-curator-accent-container)]',
  activeDot: 'border-[var(--color-curator-accent)] bg-[var(--color-curator-accent)]/20',
  activeSpinner: 'text-[var(--color-curator-accent)]',
}

type ActiveTracker = {
  kind: 'plan' | 'curator'
  title: string
  fileName: string
  overview: string
  todos: Array<{
    id: string
    content: string
    status: 'pending' | 'in_progress' | 'completed' | 'cancelled'
    notes?: string | null
  }>
  resumePath: string
  pendingHydration: boolean
  state: PlanExecutionState | CuratorExecutionState
}

export function ActivePlanStickyBar({ sessionId }: Props) {
  const t = useTranslation()
  const [expanded, setExpanded] = useState(false)
  const resumePlanExecution = useChatStore((s) => s.resumePlanExecution)
  const resumeCuratorExecution = useChatStore((s) => s.resumeCuratorExecution)

  const view = useChatStore(
    useShallow((s): ActiveTracker | null => {
      if (!sessionId) return null
      const session = s.sessions[sessionId]
      if (!session) return null
      const plan = selectActiveExecutingPlan(session.messages, session.chatState)
      if (plan) {
        return {
          kind: 'plan',
          title: plan.card.title || t('plan.untitledPlan'),
          fileName: plan.card.fileName || '',
          overview: plan.card.overview || '',
          todos: plan.card.todos,
          resumePath: plan.card.planPath,
          pendingHydration: !!plan.card.pendingHydration,
          state: plan.state,
        }
      }
      const curator = selectActiveExecutingCurator(session.messages, session.chatState)
      if (curator) {
        return {
          kind: 'curator',
          title: curator.card.title || t('curator.untitled'),
          fileName: curator.card.slug || '',
          overview: '',
          todos: curator.card.todos ?? EMPTY_TODOS,
          resumePath: curator.card.implBlueprintPath || curator.card.finalMdPath,
          pendingHydration: !!curator.card.pendingHydration,
          state: curator.state,
        }
      }
      return null
    }),
  )

  const stats = useMemo(() => {
    if (!view)
      return {
        total: 0,
        completed: 0,
        cancelled: 0,
        inProgress: 0,
        done: 0,
        ratio: 0,
      }
    const total = view.todos.length
    const completed = view.todos.filter((x) => x.status === 'completed').length
    const cancelled = view.todos.filter((x) => x.status === 'cancelled').length
    const inProgress = view.todos.filter((x) => x.status === 'in_progress').length
    const done = completed + cancelled
    return {
      total,
      completed,
      cancelled,
      inProgress,
      done,
      ratio: total > 0 ? done / total : 0,
    }
  }, [view])

  if (!view) return null

  const fileName = view.fileName
  const title = view.title
  const isIncomplete = view.state === 'incomplete_run'
  const isHydrating = !!view.pendingHydration && !isIncomplete
  const accent = view.kind === 'curator' ? CURATOR_ACCENT : PLAN_ACCENT

  return (
    <div className="shrink-0 px-8">
      <div
        className={[
          'mx-auto max-w-[860px] mb-2 overflow-hidden',
          'rounded-[var(--radius-lg)] border bg-[var(--color-surface-container-lowest)]',
          accent.frame,
          'transition-all',
        ].join(' ')}
      >
        <div className="flex w-full items-center gap-2 px-3 py-2 transition-colors hover:bg-[var(--color-surface-container-low)]">
          <button
            type="button"
            onClick={() => setExpanded((v) => !v)}
            className="flex min-w-0 flex-1 items-center gap-2 text-left"
            aria-expanded={expanded}
          >
            <span className={`material-symbols-outlined text-[16px] shrink-0 ${accent.icon}`}>
              {accent.iconName}
            </span>
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2 min-w-0">
                <span className="text-[12px] font-semibold text-[var(--color-text-primary)] truncate">
                  {title}
                </span>
                {fileName && (
                  <span className="font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)] truncate hidden sm:inline">
                    {fileName}
                  </span>
                )}
              </div>
              <div className="mt-1 h-1 w-full rounded-full bg-[var(--color-outline-variant)]/30 overflow-hidden">
                {isHydrating ? (
                  <div className={`h-full w-full rounded-full animate-pulse ${accent.barPending}`} />
                ) : (
                  <div
                    className={`h-full rounded-full transition-all duration-300 ${accent.bar}`}
                    style={{ width: `${Math.round(stats.ratio * 100)}%` }}
                  />
                )}
              </div>
            </div>
            <span
              className="flex items-baseline gap-1 text-[11px] tabular-nums text-[var(--color-text-secondary)] shrink-0"
              title={
                isHydrating
                  ? t('plan.hydratingDetail')
                  : t('plan.stickyProgressTitle', {
                      completed: stats.completed,
                      cancelled: stats.cancelled,
                      total: stats.total,
                    })
              }
            >
              {isHydrating ? (
                <span className="text-[var(--color-text-tertiary)]">—/—</span>
              ) : (
                <>
                  <span>
                    {t('plan.stickyProgress', {
                      completed: stats.done,
                      total: stats.total,
                    })}
                  </span>
                  {stats.cancelled > 0 && (
                    <span className="text-[10px] text-[var(--color-text-tertiary)]">
                      {t('plan.stickySucceeded', {
                        succeeded: stats.completed,
                      })}
                    </span>
                  )}
                </>
              )}
            </span>
          </button>
          {isIncomplete ? (
            <button
              type="button"
              onClick={() => {
                if (!sessionId || !view.resumePath) return
                if (view.kind === 'curator') {
                  resumeCuratorExecution(sessionId, view.resumePath)
                } else {
                  resumePlanExecution(sessionId, view.resumePath)
                }
              }}
              disabled={!sessionId || !view.resumePath}
              title={t('plan.resumeTitle')}
              className={`flex items-center gap-1 shrink-0 rounded-[var(--radius-md)] px-2 py-0.5 text-[11px] font-semibold disabled:opacity-40 disabled:cursor-not-allowed transition-all ${accent.button}`}
            >
              <span className="material-symbols-outlined text-[14px]">
                play_arrow
              </span>
              {t('plan.resume')}
            </button>
          ) : (
            <span className="flex items-center gap-1 shrink-0 rounded-[var(--radius-md)] bg-[var(--color-surface-container-low)] px-2 py-0.5 text-[11px] font-medium text-[var(--color-text-tertiary)]">
              <span className="material-symbols-outlined text-[14px] animate-spin">
                progress_activity
              </span>
              {isHydrating ? t('plan.hydrating') : t('plan.executing')}
            </span>
          )}
          <button
            type="button"
            onClick={() => setExpanded((v) => !v)}
            aria-expanded={expanded}
            aria-label={expanded ? t('plan.stickyCollapse') : t('plan.stickyExpand')}
            title={expanded ? t('plan.stickyCollapse') : t('plan.stickyExpand')}
            className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--color-surface-container)] hover:text-[var(--color-text-primary)]"
          >
            <span className="material-symbols-outlined text-[16px]">
              {expanded ? 'expand_more' : 'expand_less'}
            </span>
          </button>
        </div>

        {expanded && (
          <div className="border-t border-[var(--color-outline-variant)]/30 bg-[var(--color-surface-container-low)]/40 px-3 py-2 max-h-[40vh] overflow-y-auto">
            {isHydrating && (
              <div className={`mb-2 flex items-start gap-2 rounded-[var(--radius-md)] border px-2 py-1.5 text-[11px] leading-relaxed text-[var(--color-text-primary)] ${accent.notice}`}>
                <span className={`material-symbols-outlined text-[14px] animate-spin shrink-0 ${accent.icon}`}>
                  progress_activity
                </span>
                <span>{t('plan.hydratingDetail')}</span>
              </div>
            )}
            {view.overview && (
              <div className="mb-2 text-[11px] leading-relaxed text-[var(--color-text-secondary)]">
                {view.overview}
              </div>
            )}
            <ul className={isHydrating ? 'space-y-1 opacity-60' : 'space-y-1'}>
              {view.todos.map((todo) => (
                <li
                  key={todo.id}
                  className="flex items-start gap-2 text-[12px] leading-snug"
                >
                  <span
                    className={`shrink-0 mt-[3px] inline-flex items-center justify-center h-3 w-3 rounded-full border ${todo.status === 'in_progress' ? accent.activeDot : todoDotClass(todo.status)}`}
                    aria-label={t(todoStatusLabelKey(todo.status))}
                    title={t(todoStatusLabelKey(todo.status))}
                  >
                    {todo.status === 'in_progress' && (
                      <span className={`material-symbols-outlined text-[10px] animate-spin ${accent.activeSpinner}`}>
                        progress_activity
                      </span>
                    )}
                  </span>
                  <span
                    className={
                      todo.status === 'completed'
                        ? 'line-through text-[var(--color-text-tertiary)]'
                        : todo.status === 'cancelled'
                          ? 'line-through text-[var(--color-text-tertiary)] opacity-70'
                          : todo.status === 'in_progress'
                            ? 'text-[var(--color-text-primary)] font-medium'
                            : 'text-[var(--color-text-primary)]'
                    }
                  >
                    {todo.content}
                  </span>
                  {todo.status === 'cancelled' && (
                    <span className="shrink-0 rounded-full bg-[var(--color-surface-container-high)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-tertiary)]">
                      {t('plan.todoStatus.skipped')}
                    </span>
                  )}
                </li>
              ))}
            </ul>
          </div>
        )}
      </div>
    </div>
  )
}

function todoStatusLabelKey(
  status: 'pending' | 'in_progress' | 'completed' | 'cancelled',
): 'plan.todoStatus.pending' | 'plan.todoStatus.inProgress' | 'plan.todoStatus.completed' | 'plan.todoStatus.skipped' {
  switch (status) {
    case 'completed':
      return 'plan.todoStatus.completed'
    case 'in_progress':
      return 'plan.todoStatus.inProgress'
    case 'cancelled':
      return 'plan.todoStatus.skipped'
    case 'pending':
    default:
      return 'plan.todoStatus.pending'
  }
}

function todoDotClass(status: 'pending' | 'completed' | 'cancelled'): string {
  switch (status) {
    case 'completed':
      return 'border-[var(--color-success)] bg-[var(--color-success)]'
    case 'cancelled':
      return 'border-[var(--color-text-tertiary)] bg-[var(--color-text-tertiary)]/30'
    case 'pending':
    default:
      return 'border-[var(--color-outline-variant)] bg-transparent'
  }
}
