// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useRef, useState } from 'react'
import { useTaskStore } from '../../stores/taskStore'
import { useChatStore } from '../../stores/chatStore'
import { useTabStore } from '../../stores/tabStore'
import { useTranslation } from '../../i18n'
import { parseRunOutput } from '../../lib/parseRunOutput'
import type { TaskRun } from '../../types/task'

const STATUS_CONFIG: Record<string, { icon: string; color: string }> = {
  running: { icon: 'sync', color: 'var(--color-warning)' },
  completed: { icon: 'check_circle', color: 'var(--color-success)' },
  failed: { icon: 'error', color: 'var(--color-error)' },
  timeout: { icon: 'timer_off', color: 'var(--color-error)' },
  interrupted: { icon: 'block', color: 'var(--color-warning)' },
}

export function RunOutput({ run }: { run: TaskRun }) {
  const t = useTranslation()

  if (run.error) {
    return (
      <div className="mt-2 max-h-40 overflow-y-auto whitespace-pre-wrap break-words rounded-xl border border-[var(--color-error)]/20 bg-[var(--color-error-container)]/28 p-2.5 text-xs text-[var(--color-error)]">
        {run.error}
      </div>
    )
  }

  const text = parseRunOutput(run.output || '')

  if (!text) {
    return (
      <div className="mt-2 rounded-xl bg-[var(--color-surface-container)] p-2.5 text-xs italic text-[var(--color-text-tertiary)]">
        {run.sessionId ? t('tasks.outputHintSession') : t('tasks.noOutputText')}
      </div>
    )
  }

  return (
    <div className="mt-2 max-h-48 overflow-y-auto whitespace-pre-wrap break-words rounded-xl bg-[var(--color-surface-container)] p-2.5 text-xs leading-relaxed text-[var(--color-text-tertiary)]">
      {text}
    </div>
  )
}

export function TaskRunItem({
  run,
  showTaskName = false,
  onAfterOpen,
}: {
  run: TaskRun
  showTaskName?: boolean
  onAfterOpen?: () => void
}) {
  const t = useTranslation()
  const connectToSession = useChatStore((s) => s.connectToSession)
  const openTab = useTabStore((s) => s.openTab)
  const [expanded, setExpanded] = useState(false)
  const cfg = STATUS_CONFIG[run.status] || STATUS_CONFIG.failed!
  const canOpen = !!run.sessionId

  const openSession = () => {
    if (!run.sessionId) return
    openTab(run.sessionId, run.taskName || 'Task Run')
    connectToSession(run.sessionId)
    onAfterOpen?.()
  }

  return (
    <div className="px-3 py-2.5">
      <div className="flex flex-wrap items-center gap-2">
        <span
          className={`material-symbols-outlined text-[16px] ${run.status === 'running' ? 'animate-spin' : ''}`}
          style={{ color: cfg.color, fontVariationSettings: "'FILL' 1" }}
        >
          {cfg.icon}
        </span>

        <span className="text-xs font-medium" style={{ color: cfg.color }}>
          {t(`tasks.runStatus.${run.status}` as any)}
        </span>

        {showTaskName && (
          <span className="max-w-[220px] truncate text-xs font-medium text-[var(--color-text-primary)]">
            {run.taskName}
          </span>
        )}

        <span className="text-xs text-[var(--color-text-tertiary)]">
          {new Date(run.startedAt).toLocaleString()}
        </span>

        {run.durationMs != null && (
          <span className="text-xs text-[var(--color-text-tertiary)]">
            {t('tasks.duration', { s: Math.max(1, Math.round(run.durationMs / 1000)) })}
          </span>
        )}

        <div className="ml-auto flex items-center gap-2">
          {canOpen && (
            <button
              type="button"
              onClick={openSession}
              className="inline-flex items-center gap-1 rounded-lg bg-[var(--color-brand)]/8 px-2 py-1 text-xs font-medium text-[var(--color-brand)] transition-colors hover:bg-[var(--color-brand)]/15"
            >
              <span className="material-symbols-outlined text-[14px]">open_in_new</span>
              {t('tasks.openSession')}
            </button>
          )}
          {(run.output || run.error) && (
            <button
              type="button"
              onClick={() => setExpanded((value) => !value)}
              className="text-xs text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-secondary)]"
            >
              {expanded ? t('tasks.hideOutput') : t('tasks.viewOutput')}
            </button>
          )}
        </div>
      </div>

      {expanded && <RunOutput run={run} />}
    </div>
  )
}

type Props = {
  taskId: string
  onClose: () => void
  refreshKey?: number
  onRunFinished?: () => void
}

export function TaskRunsPanel({ taskId, onClose, refreshKey, onRunFinished }: Props) {
  const t = useTranslation()
  const fetchTaskRuns = useTaskStore((s) => s.fetchTaskRuns)
  const [runs, setRuns] = useState<TaskRun[]>([])
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [manualRefresh, setManualRefresh] = useState(0)
  const hadRunningRef = useRef(false)

  const refresh = async () => {
    try {
      const result = await fetchTaskRuns(taskId)
      setRuns(result)
      setLoadError(null)
      const stillRunning = result.some((run) => run.status === 'running')
      if (hadRunningRef.current && !stillRunning) {
        onRunFinished?.()
      }
      hadRunningRef.current = stillRunning
    } catch (err) {
      setLoadError(err instanceof Error ? err.message : String(err))
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    setLoading(true)
    void refresh()
  }, [taskId, refreshKey, manualRefresh])

  const hasRunning = runs.some((run) => run.status === 'running')
  useEffect(() => {
    if (!hasRunning && refreshKey === 0 && manualRefresh === 0) return
    let timer = globalThis.setInterval(() => {
      void refresh()
    }, hasRunning ? 2000 : 4000)
    const stop = globalThis.setTimeout(() => {
      if (!hasRunning) {
        globalThis.clearInterval(timer)
      }
    }, 12000)
    return () => {
      globalThis.clearInterval(timer)
      globalThis.clearTimeout(stop)
    }
  }, [hasRunning, taskId, refreshKey, manualRefresh])

  return (
    <div className="overflow-hidden rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface)]">
      <div className="flex items-center justify-between border-b border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
        <span className="text-xs font-semibold text-[var(--color-text-primary)]">{t('tasks.logsTitle')}</span>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => setManualRefresh((value) => value + 1)}
            className="inline-flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
            title={t('tasks.refresh')}
          >
            <span className="material-symbols-outlined text-[15px]">refresh</span>
          </button>
          <button
            type="button"
            onClick={onClose}
            className="inline-flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
          >
            <span className="material-symbols-outlined text-[16px]">close</span>
          </button>
        </div>
      </div>

      <div className="max-h-72 overflow-y-auto">
        {loading ? (
          <div className="flex items-center justify-center py-6">
            <div className="h-4 w-4 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
          </div>
        ) : loadError ? (
          <div className="flex flex-col items-center gap-2 px-3 py-5 text-center">
            <span className="text-xs text-[var(--color-error)]">{loadError}</span>
            <button
              type="button"
              onClick={() => setManualRefresh((value) => value + 1)}
              className="rounded-lg border border-[var(--color-border)] px-2.5 py-1 text-xs text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
            >
              {t('common.retry')}
            </button>
          </div>
        ) : runs.length === 0 ? (
          <div className="px-3 py-6 text-center text-xs text-[var(--color-text-tertiary)]">
            {t('tasks.noLogs')}
          </div>
        ) : (
          <div className="divide-y divide-[var(--color-border)]">
            {runs.map((run) => (
              <TaskRunItem key={run.id} run={run} />
            ))}
          </div>
        )}
      </div>
    </div>
  )
}
