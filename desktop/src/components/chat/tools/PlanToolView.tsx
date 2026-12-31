// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { useTranslation, type TranslationKey } from '../../../i18n'
import { ToolResultBlock } from '../ToolResultBlock'
import { extractTextContent, inputArray, inputString } from '../../../utils/toolFormatters'
import { normalizeEol } from '../../../lib/diffParse'
import { CappedMarkdown, ErrorBanner, MetaRows, ToolChip, type MetaRow } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

type StepStatus = 'pending' | 'in_progress' | 'completed' | 'skipped' | 'cancelled'

type PlanStep = {
  id: string
  title: string
  status: StepStatus
  notes?: string
}

const PLAN_META_KEYS: ReadonlyArray<readonly [string, TranslationKey]> = [
  ['title', 'tool.meta.title'],
  ['name', 'tool.meta.name'],
  ['topic', 'tool.meta.topic'],
  ['query', 'tool.meta.query'],
  ['template', 'tool.meta.template'],
  ['slug', 'tool.meta.slug'],
  ['path', 'tool.meta.path'],
  ['url', 'tool.meta.url'],
  ['reason', 'tool.meta.reason'],
]

const UPDATE_RESULT_RE = /^(?:Updated step '(.+)': status=(\w+)|Plan todo '(.+)' annotated \(status=(\w+)\))/m
const CHECKLIST_RE = /^\s*[-*]\s+\[( |x|X|~|-)\]\s+(.*?)(?:\s+--\s+(.*))?$/

function normalizeStatus(raw: unknown): StepStatus {
  if (typeof raw !== 'string') return 'pending'
  const v = raw.trim().toLowerCase().replace(/[-\s]/g, '_')
  if (v === 'completed' || v === 'done' || v === 'finished') return 'completed'
  if (v === 'in_progress' || v === 'inprogress' || v === 'doing' || v === 'active') return 'in_progress'
  if (v === 'skipped') return 'skipped'
  if (v === 'cancelled' || v === 'canceled') return 'cancelled'
  return 'pending'
}

function statusLabel(status: StepStatus, t: Translator): string {
  switch (status) {
    case 'completed':
      return t('tool.plan.status.completed')
    case 'in_progress':
      return t('tool.plan.status.inProgress')
    case 'skipped':
      return t('tool.plan.status.skipped')
    case 'cancelled':
      return t('tool.plan.status.cancelled')
    default:
      return t('tool.plan.status.pending')
  }
}

function readSteps(input: unknown, key: 'steps' | 'todos'): PlanStep[] {
  const raw = inputArray(input, key)
  const out: PlanStep[] = []
  raw.forEach((item, idx) => {
    if (!item || typeof item !== 'object') return
    const obj = item as Record<string, unknown>
    const idRaw = obj.id ?? obj.step_id
    const titleRaw = obj.title ?? obj.content ?? obj.name ?? obj.text
    out.push({
      id: typeof idRaw === 'string' || typeof idRaw === 'number' ? String(idRaw) : String(idx + 1),
      title: typeof titleRaw === 'string' ? titleRaw : '',
      status: normalizeStatus(obj.status),
      notes: typeof obj.notes === 'string' && obj.notes.trim() ? obj.notes : undefined,
    })
  })
  return out
}

function parseChecklist(text: string): PlanStep[] {
  const out: PlanStep[] = []
  for (const line of normalizeEol(text).split('\n')) {
    const m = CHECKLIST_RE.exec(line)
    if (!m) continue
    const mark = m[1]
    out.push({
      id: String(out.length + 1),
      title: (m[2] ?? '').replace(/^\*\*Step \d+\*\*:\s*/, ''),
      status: mark === 'x' || mark === 'X' ? 'completed' : mark === '~' ? 'in_progress' : mark === '-' ? 'skipped' : 'pending',
      notes: m[3]?.trim() || undefined,
    })
  }
  return out
}

function markdownOf(input: unknown): string {
  return inputString(input, ['plan', 'markdown', 'content', 'body', 'text', 'message'])
}

function StatusIcon({ status }: { status: StepStatus }) {
  const map: Record<StepStatus, { icon: string; cls: string }> = {
    completed: { icon: 'check_circle', cls: 'text-[var(--color-success)]' },
    in_progress: { icon: 'progress_activity', cls: 'text-[var(--color-warning)]' },
    skipped: { icon: 'block', cls: 'text-[var(--color-text-tertiary)]' },
    cancelled: { icon: 'cancel', cls: 'text-[var(--color-text-tertiary)]' },
    pending: { icon: 'radio_button_unchecked', cls: 'text-[var(--color-outline)]' },
  }
  const entry = map[status]
  return <span className={`material-symbols-outlined mt-px shrink-0 text-[14px] ${entry.cls}`}>{entry.icon}</span>
}

function StepList({ steps }: { steps: PlanStep[] }) {
  const t = useTranslation()
  return (
    <ul className="space-y-1 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
      {steps.map((step, idx) => (
        <li key={`${idx}-${step.id}`} className="flex min-w-0 items-start gap-2 text-[12px] leading-snug">
          <StatusIcon status={step.status} />
          <div className="min-w-0 flex-1">
            <span
              className={`[overflow-wrap:anywhere] ${
                step.status === 'completed' || step.status === 'cancelled'
                  ? 'text-[var(--color-text-tertiary)] line-through'
                  : step.status === 'in_progress'
                    ? 'font-medium text-[var(--color-text-primary)]'
                    : 'text-[var(--color-text-secondary)]'
              }`}
            >
              {step.title || <span className="font-[var(--font-mono)] text-[var(--color-text-tertiary)]">#{step.id}</span>}
            </span>
            {step.notes && (
              <div className="text-[11px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">
                {t('tool.plan.notes', { notes: step.notes })}
              </div>
            )}
          </div>
        </li>
      ))}
    </ul>
  )
}

function actionLabel(action: string, t: Translator): string {
  switch (action) {
    case 'set':
      return t('tool.plan.action.set')
    case 'update':
      return t('tool.plan.action.update')
    case 'get':
      return t('tool.plan.action.get')
    case 'list':
      return t('tool.plan.action.list')
    case 'load':
      return t('tool.plan.action.load')
    case 'save':
      return t('tool.plan.action.save')
    default:
      return action
  }
}

function usePlanState(toolName: string, input: unknown, result: ToolViewProps['result']) {
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  return useMemo(() => {
    const action = inputString(input, ['action']) || (inputArray(input, 'steps').length > 0 ? 'set' : '')
    const steps = readSteps(input, 'steps')
    const todos = readSteps(input, 'todos')
    const update = text ? UPDATE_RESULT_RE.exec(text) : null
    const checklist = text && toolName === 'update_plan' && action !== 'set' && action !== 'update' ? parseChecklist(text) : []
    return {
      text,
      action,
      steps,
      todos,
      updateTitle: update ? update[1] ?? update[3] ?? '' : '',
      updateStatus: update ? normalizeStatus(update[2] ?? update[4]) : null,
      checklist,
      markdown: markdownOf(input),
    }
  }, [toolName, input, text])
}

export function PlanHeader({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const state = usePlanState(toolName, input, result)
  if (toolName === 'update_plan') {
    if (state.action === 'update') {
      const step = state.updateTitle || inputString(input, ['step_id', 'title', 'content'])
      const status = state.updateStatus ?? normalizeStatus(inputString(input, ['status']))
      return (
        <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
          <span className="min-w-0 truncate text-[12px] text-[var(--color-text-primary)]" title={step}>
            {t('tool.plan.stepUpdate', { step, status: statusLabel(status, t) })}
          </span>
        </span>
      )
    }
    const list = state.action === 'set' ? state.steps : state.checklist
    const completed = list.filter((s) => s.status === 'completed').length
    const planName = inputString(input, ['plan_name', 'title'])
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
        <span className="shrink-0 text-[12px] text-[var(--color-text-primary)]">{actionLabel(state.action, t) || toolName}</span>
        {planName && (
          <span className="min-w-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={planName}>
            {planName}
          </span>
        )}
        {list.length > 0 && <ToolChip tone="neutral">{t('tool.plan.progress', { completed, total: list.length })}</ToolChip>}
      </span>
    )
  }
  if (state.todos.length > 0) {
    const done = state.todos.filter((s) => s.status === 'completed').length
    return (
      <span className="min-w-0 flex-1 truncate text-[12px] text-[var(--color-text-secondary)]">
        {t('tool.todo.summary', { completed: done, total: state.todos.length })}
      </span>
    )
  }
  if (state.markdown) {
    const firstLine = state.markdown.split('\n').find((l) => l.trim()) ?? ''
    return (
      <span className="min-w-0 flex-1 truncate text-[12px] text-[var(--color-text-primary)]" title={firstLine}>
        {firstLine.replace(/^#+\s*/, '').slice(0, 160)}
      </span>
    )
  }
  const summary = inputString(input, ['title', 'name', 'topic', 'query', 'template', 'slug', 'path', 'url', 'reason'])
  return (
    <span className="min-w-0 flex-1 truncate text-[12px] text-[var(--color-text-secondary)]" title={summary || toolName}>
      <span className="font-[var(--font-mono)] text-[var(--color-text-primary)]">{toolName}</span>
      {summary && <span className="ml-2 text-[var(--color-text-tertiary)]">{summary}</span>}
    </span>
  )
}

function looksLikeMarkdown(text: string): boolean {
  return /^#{1,6}\s|^\s*[-*]\s|\*\*|^\|.*\|$/m.test(text)
}

function PlanDetailView({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const state = usePlanState(toolName, input, result)
  const errorBanner = result?.isError ? <ErrorBanner text={state.text || t('tool.status.failed')} /> : null

  if (toolName === 'update_plan') {
    if (state.action === 'update') {
      const step = state.updateTitle || inputString(input, ['title', 'content']) || inputString(input, ['step_id'])
      const stepId = inputString(input, ['step_id'])
      const status = state.updateStatus ?? normalizeStatus(inputString(input, ['status']))
      const notes = inputString(input, ['notes'])
      return (
        <div className="min-w-0 space-y-2">
          {errorBanner}
          <StepList steps={[{ id: stepId || '1', title: step, status, notes: notes || undefined }]} />
          {!result?.isError && state.text && !state.updateTitle && (
            <div className="text-[11px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">{state.text}</div>
          )}
        </div>
      )
    }
    if (state.action === 'set') {
      return (
        <div className="min-w-0 space-y-2">
          {errorBanner}
          {state.steps.length > 0 && <StepList steps={state.steps} />}
          {!result?.isError && state.text && (
            <div className="text-[11px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">{state.text}</div>
          )}
        </div>
      )
    }
    return (
      <div className="min-w-0 space-y-2">
        {errorBanner}
        {!result?.isError && state.checklist.length > 0 && <StepList steps={state.checklist} />}
        {!result?.isError && state.text && (
          <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
            <CappedMarkdown content={state.text} />
          </div>
        )}
      </div>
    )
  }

  if (state.todos.length > 0) {
    return (
      <div className="min-w-0 space-y-2">
        {errorBanner}
        <StepList steps={state.todos} />
      </div>
    )
  }

  const rows: MetaRow[] = []
  if (!state.markdown) {
    for (const [key, labelKey] of PLAN_META_KEYS) {
      const value = inputString(input, [key])
      if (value) rows.push({ label: t(labelKey), value, multiline: true })
    }
  }

  return (
    <div className="min-w-0 space-y-2">
      {errorBanner}
      {state.markdown && (
        <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
          <CappedMarkdown content={state.markdown} />
        </div>
      )}
      <MetaRows rows={rows} />
      {result && !result.isError && state.text.trim() && (
        looksLikeMarkdown(state.text) ? (
          <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
            <CappedMarkdown content={state.text} />
          </div>
        ) : (
          <ToolResultBlock content={result.content} isError={false} standalone={false} />
        )
      )}
    </div>
  )
}

export const PlanDetail = withToolLinkScope(PlanDetailView)
