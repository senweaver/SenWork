// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo, useState } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { CodeViewer } from '../CodeViewer'
import { extractTextContent, stringifyInput, truncate } from '../../../utils/toolFormatters'
import { useTabStore } from '../../../stores/tabStore'
import { useWorkersStore } from '../../../stores/workersStore'
import { useTranslation } from '../../../i18n'
import type { WorkerSnapshot } from '../../../types/chat'
import { workerActivityText } from '../../../lib/workerActivity'
import { CappedMarkdown } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

function statusDotColor(workers: WorkerSnapshot[], parentHasResult: boolean): string {
  if (workers.length === 0)
    return parentHasResult ? 'bg-[var(--color-success)]' : 'bg-[var(--color-outline)]'
  const anyFailed = workers.some((w) => w.status === 'failed')
  if (anyFailed) return 'bg-[var(--color-error)]'
  const anyRunning = workers.some(
    (w) => w.status === 'running' || w.status === 'pending',
  )
  if (anyRunning && !parentHasResult) return 'bg-[var(--color-warning)] animate-pulse'
  if (workers.every((w) => w.status === 'stopped')) return 'bg-[var(--color-text-tertiary)]'
  return 'bg-[var(--color-success)]'
}

function statusBadge(status: WorkerSnapshot['status'], t: Translator): {
  label: string
  className: string
  dot: string
} {
  switch (status) {
    case 'completed':
      return {
        label: t('task.subagent.completed'),
        className: 'bg-[var(--color-success)]/15 text-[var(--color-success)]',
        dot: 'bg-[var(--color-success)]',
      }
    case 'failed':
      return {
        label: t('task.subagent.failed'),
        className: 'bg-[var(--color-error)]/15 text-[var(--color-error)]',
        dot: 'bg-[var(--color-error)]',
      }
    case 'stopped':
      return {
        label: t('tool.workers.stopped'),
        className:
          'bg-[var(--color-surface-container-high)] text-[var(--color-text-tertiary)]',
        dot: 'bg-[var(--color-text-tertiary)]',
      }
    case 'pending':
      return {
        label: t('tool.workers.pending'),
        className: 'bg-[var(--color-warning)]/15 text-[var(--color-warning)]',
        dot: 'bg-[var(--color-warning)] animate-pulse',
      }
    default:
      return {
        label: t('task.subagent.running'),
        className: 'bg-[var(--color-warning)]/15 text-[var(--color-warning)]',
        dot: 'bg-[var(--color-warning)] animate-pulse',
      }
  }
}

function useWorkersForSpawnCard(
  toolUseId: string,
  parentSessionId: string | null | undefined,
  toolTimestamp?: number,
): WorkerSnapshot[] {
  const resolveForSpawnCard = useWorkersStore((s) => s.resolveForSpawnCard)
  const workersById = useWorkersStore((s) => s.workersById)
  const activeTabId = useTabStore((s) => s.activeTabId)
  const sessionId = parentSessionId ?? activeTabId
  return useMemo(() => {
    if (!sessionId) return []
    return resolveForSpawnCard(toolUseId, sessionId, toolTimestamp)
  }, [resolveForSpawnCard, workersById, toolUseId, sessionId, toolTimestamp])
}

export function SpawnWorkersHeader({
  toolName,
  toolUseId,
  result,
  parentSessionId,
  toolTimestamp,
}: ToolViewProps) {
  const t = useTranslation()
  const workers = useWorkersForSpawnCard(toolUseId, parentSessionId, toolTimestamp)
  const parentHasResult = Boolean(result)
  const color = statusDotColor(workers, parentHasResult)
  const completed = workers.filter((w) => w.status === 'completed').length
  const failed = workers.filter((w) => w.status === 'failed').length
  const running = workers.filter(
    (w) => w.status === 'running' || w.status === 'pending',
  )
  const latestProgress = running
    .map((w) => {
      const activity = workerActivityText(w, t)
      return activity ? `${w.title}: ${activity}` : null
    })
    .filter(Boolean)
    .slice(-2)

  return (
    <span className="min-w-0 flex-1 flex items-center gap-2 truncate text-[12px] text-[var(--color-text-secondary)]">
      <span className={`shrink-0 size-2 rounded-full ${color}`} aria-hidden />
      <span
        className="min-w-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]"
        title={toolName}
      >
        {workers.length === 0
          ? t('tool.workers.spawnGeneric')
          : workers.length === 1
            ? t('tool.workers.spawnOne')
            : t('tool.workers.spawnCount', { count: workers.length })}
      </span>
      {workers.length > 0 && (
        <span className="shrink-0 rounded-full bg-[var(--color-surface-container-high)] px-1.5 py-0.5 font-[var(--font-mono)] text-[10px] text-[var(--color-text-secondary)]">
          {completed}/{workers.length}
        </span>
      )}
      {failed > 0 && (
        <span className="shrink-0 rounded-full bg-[var(--color-error)]/15 px-1.5 py-0.5 font-[var(--font-mono)] text-[10px] text-[var(--color-error)]">
          {t('tool.task.failedCount', { count: failed })}
        </span>
      )}
      {latestProgress.length > 0 && (
        <span
          className="hidden md:inline min-w-0 truncate font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]"
          title={latestProgress.join(' | ')}
        >
          {latestProgress.join(' · ')}
        </span>
      )}
    </span>
  )
}

function SpawnWorkersDetailView({
  toolName,
  toolUseId,
  input,
  result,
  parentSessionId,
  toolTimestamp,
}: ToolViewProps) {
  const t = useTranslation()
  const workers = useWorkersForSpawnCard(toolUseId, parentSessionId, toolTimestamp)
  const openWorkerTab = useTabStore((s) => s.openWorkerTab)
  const stopWorker = useWorkersStore((s) => s.stopWorker)
  const [stoppingId, setStoppingId] = useState<string | null>(null)
  const [stoppingAll, setStoppingAll] = useState(false)
  const inputJson = useMemo(() => stringifyInput(input), [input])
  const finalText = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const hasWorkers = workers.length > 0
  const hasRunning = workers.some(
    (w) => w.status === 'running' || w.status === 'pending',
  )

  const stopAll = async () => {
    if (stoppingAll) return
    setStoppingAll(true)
    try {
      for (const w of workers) {
        if (w.status === 'running' || w.status === 'pending') {
          await stopWorker(w.workerId)
        }
      }
    } finally {
      setStoppingAll(false)
    }
  }

  return (
    <div className="space-y-2">
      {!hasWorkers && (
        <div className="overflow-hidden rounded-md border border-[var(--color-border)] bg-[var(--color-surface)]">
          <CodeViewer code={inputJson} language="json" maxLines={8} />
        </div>
      )}

      {hasWorkers && (
        <div className="space-y-1.5">
          {hasRunning && (
            <div className="flex items-center justify-end">
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation()
                  void stopAll()
                }}
                disabled={stoppingAll}
                className="inline-flex items-center gap-1 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-2 py-1 font-[var(--font-mono)] text-[11px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-50"
              >
                <span className="material-symbols-outlined text-[14px]">stop_circle</span>
                {t('chat.workers.stopAll')}
              </button>
            </div>
          )}
          {workers.map((w) => {
            const chip = statusBadge(w.status, t)
            const isStoppingThis = stoppingId === w.workerId
            const isTerminal =
              w.status === 'completed' ||
              w.status === 'failed' ||
              w.status === 'stopped'
            return (
              <div
                key={w.workerId}
                className="flex min-w-0 items-center overflow-hidden rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-lowest)]"
              >
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation()
                    openWorkerTab(w.workerId, w.title || w.workerId)
                  }}
                  title={t('chat.workers.openDetail')}
                  className="flex min-w-0 flex-1 items-center gap-2 px-3 py-1.5 text-left hover:bg-[var(--color-surface-hover)]/50"
                >
                  <span className={`shrink-0 size-2 rounded-full ${chip.dot}`} aria-hidden />
                  <span className="material-symbols-outlined shrink-0 text-[14px] text-[var(--color-outline)]">
                    smart_toy
                  </span>
                  <span className="min-w-0 max-w-[40%] shrink-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={w.title || w.workerId}>
                    {truncate(w.title || w.workerId, 60)}
                  </span>
                  {w.model && (
                    <span className="min-w-0 max-w-[20%] shrink truncate font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]">
                      {w.model}
                    </span>
                  )}
                  <span
                    className={`shrink-0 rounded-full px-1.5 py-0.5 font-[var(--font-mono)] text-[10px] ${chip.className}`}
                  >
                    {chip.label}
                  </span>
                  {(w.lastAction || w.lastDetail) && (
                    <span
                      className={`ml-auto min-w-0 truncate font-[var(--font-mono)] text-[10px] ${
                        !isTerminal && w.lastAction === 'awaiting_approval'
                          ? 'text-[var(--color-warning)]'
                          : 'text-[var(--color-text-tertiary)]'
                      }`}
                      title={workerActivityText(w, t)}
                    >
                      {workerActivityText(w, t)}
                    </span>
                  )}
                  <span className="material-symbols-outlined shrink-0 text-[14px] text-[var(--color-outline)]">
                    open_in_new
                  </span>
                </button>
                {!isTerminal && (
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation()
                      if (isStoppingThis) return
                      setStoppingId(w.workerId)
                      void stopWorker(w.workerId).finally(() => {
                        setStoppingId(null)
                      })
                    }}
                    disabled={isStoppingThis}
                    className="mr-2 inline-flex shrink-0 items-center gap-1 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-1.5 py-0.5 font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-50"
                    title={t('chat.workers.stopWorker')}
                    aria-label={t('chat.workers.stopWorker')}
                  >
                    <span className="material-symbols-outlined text-[12px]">stop</span>
                  </button>
                )}
              </div>
            )
          })}
        </div>
      )}

      {finalText && (
        <div
          className={`rounded-md border px-3 py-2 ${
            result?.isError
              ? 'border-[var(--color-error)]/30 bg-[var(--color-error-container)]/40'
              : 'border-[var(--color-border)] bg-[var(--color-surface-container-low)]'
          }`}
        >
          <div className="mb-1 text-[10px] uppercase tracking-[0.18em] text-[var(--color-outline)]">
            {t('task.subagent.finalOutput')}
          </div>
          <CappedMarkdown content={finalText} />
        </div>
      )}

      <span className="sr-only">{toolName}</span>
    </div>
  )
}

export const SpawnWorkersDetail = withToolLinkScope(SpawnWorkersDetailView)
