// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo, useRef, useState, type ReactNode } from 'react'
import { EMPTY_WORKERS, useWorkersStore } from '../../stores/workersStore'
import { useTabStore } from '../../stores/tabStore'
import { useTranslation } from '../../i18n'
import { truncate } from '../../utils/toolFormatters'
import { workerActivityText } from '../../lib/workerActivity'
import { Collapse } from '../shared/Collapse'
import type { WorkerSnapshot } from '../../types/chat'

type Props = {
  sessionId: string | null
}

function statusDot(status: WorkerSnapshot['status']): string {
  switch (status) {
    case 'running':
    case 'pending':
      return 'bg-[var(--color-warning)] animate-pulse'
    case 'completed':
      return 'bg-[var(--color-success)]'
    case 'failed':
      return 'bg-[var(--color-error)]'
    case 'stopped':
      return 'bg-[var(--color-text-tertiary)]'
    default:
      return 'bg-[var(--color-outline)]'
  }
}

export function WorkersStrip({ sessionId }: Props) {
  const t = useTranslation()
  const [expanded, setExpanded] = useState(false)
  const workers = useWorkersStore((s) =>
    sessionId ? s.workersByParent[sessionId] ?? EMPTY_WORKERS : EMPTY_WORKERS,
  )
  const openWorkerTab = useTabStore((s) => s.openWorkerTab)
  const stopWorker = useWorkersStore((s) => s.stopWorker)
  const lastContentRef = useRef<ReactNode>(null)

  const running = useMemo(
    () =>
      workers.filter(
        (w) => w.status === 'running' || w.status === 'pending',
      ),
    [workers],
  )

  const awaitingApproval = useMemo(
    () => running.filter((w) => w.lastAction === 'awaiting_approval'),
    [running],
  )
  const firstAwaiting = awaitingApproval[0]

  const open = !!sessionId && running.length > 0

  const content = open ? (
    <div className="mx-auto w-full max-w-[860px] px-8 pb-1">
      <div className="overflow-hidden rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)]">
        <div className="flex w-full items-center gap-2 pr-3 hover:bg-[var(--color-surface-hover)]/50">
          <button
            type="button"
            onClick={() => setExpanded((v) => !v)}
            className="flex min-w-0 flex-1 items-center gap-2 py-1.5 pl-3 text-left"
            aria-expanded={expanded}
          >
            <span className="material-symbols-outlined shrink-0 text-[14px] text-[var(--color-outline)]">
              smart_toy
            </span>
            <span className="min-w-0 truncate text-[11px] font-semibold text-[var(--color-text-secondary)]">
              {t('chat.workers.runningCount', { count: running.length }) ||
                `${running.length} subagents running`}
            </span>
          </button>
          {firstAwaiting && (
            <button
              type="button"
              onClick={() =>
                openWorkerTab(firstAwaiting.workerId, firstAwaiting.title || firstAwaiting.workerId)
              }
              className="inline-flex shrink-0 items-center gap-1 rounded-md border px-1.5 py-0.5 text-[10px] font-medium text-[var(--color-warning)] hover:bg-[var(--color-surface-hover)]"
              style={{
                borderColor: 'color-mix(in srgb, var(--color-warning) 45%, transparent)',
              }}
              title={t('chat.workers.reviewApproval')}
            >
              <span className="material-symbols-outlined text-[12px]" aria-hidden>
                gpp_maybe
              </span>
              {t('chat.workers.awaitingApprovalCount', { count: awaitingApproval.length })}
            </button>
          )}
          <button
            type="button"
            onClick={() => setExpanded((v) => !v)}
            className="inline-flex shrink-0 items-center py-1.5"
            tabIndex={-1}
            aria-hidden
          >
            <span className="material-symbols-outlined text-[14px] text-[var(--color-outline)]">
              {expanded ? 'expand_less' : 'expand_more'}
            </span>
          </button>
        </div>
        {expanded && (
          <ul className="border-t border-[var(--color-border)]/60 px-2 py-1.5 space-y-1">
            {running.map((w) => (
              <li
                key={w.workerId}
                className="flex items-center gap-2 rounded-md px-2 py-1 hover:bg-[var(--color-surface-hover)]/50"
              >
                <span className={`shrink-0 size-2 rounded-full ${statusDot(w.status)}`} />
                <button
                  type="button"
                  onClick={() => openWorkerTab(w.workerId, w.title || w.workerId)}
                  className="min-w-0 flex-1 truncate text-left text-[12px] text-[var(--color-text-primary)] hover:underline"
                  title={t('chat.workers.openDetail') || 'Open detail'}
                >
                  {truncate(w.title || w.workerId, 60)}
                </button>
                {(w.lastAction || w.lastDetail) && (
                  <span
                    className={`hidden sm:inline-block min-w-0 max-w-[200px] truncate text-[10px] ${
                      w.lastAction === 'awaiting_approval'
                        ? 'text-[var(--color-warning)]'
                        : 'text-[var(--color-text-tertiary)]'
                    }`}
                    title={workerActivityText(w, t)}
                  >
                    {workerActivityText(w, t)}
                  </span>
                )}
                <button
                  type="button"
                  onClick={() => {
                    void stopWorker(w.workerId)
                  }}
                  className="shrink-0 inline-flex items-center gap-1 rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)]"
                  title={t('chat.workers.stopWorker') || 'Stop'}
                >
                  <span className="material-symbols-outlined text-[12px]">stop</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  ) : null
  if (open) lastContentRef.current = content
  return (
    <Collapse open={open}>{open ? content : lastContentRef.current}</Collapse>
  )
}
