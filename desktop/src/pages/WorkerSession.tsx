// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useState } from 'react'
import { useChatStore } from '../stores/chatStore'
import { useWorkersStore } from '../stores/workersStore'
import { useTabStore } from '../stores/tabStore'
import { useTranslation } from '../i18n'
import { workersApi } from '../api/workers'
import { workerActivityText } from '../lib/workerActivity'
import { MessageList } from '../components/chat/MessageList'
import { SectionErrorBoundary } from '../components/layout/SectionErrorBoundary'
import type { WorkerSnapshot } from '../types/chat'

type Props = {
  workerId: string
}

function statusColor(status: WorkerSnapshot['status']): string {
  switch (status) {
    case 'running':
    case 'pending':
      return 'var(--color-warning)'
    case 'completed':
      return 'var(--color-success)'
    case 'failed':
      return 'var(--color-error)'
    case 'stopped':
      return 'var(--color-text-tertiary)'
    default:
      return 'var(--color-text-tertiary)'
  }
}

export function WorkerSession({ workerId }: Props) {
  const t = useTranslation()
  const connectToWorker = useChatStore((s) => s.connectToWorker)
  const disconnectSession = useChatStore((s) => s.disconnectSession)
  const closeTab = useTabStore((s) => s.closeTab)
  const stopWorker = useWorkersStore((s) => s.stopWorker)
  const upsertWorker = useWorkersStore((s) => s.upsertWorker)
  const snapshot = useWorkersStore((s) => s.workersById[workerId])
  const [stopping, setStopping] = useState(false)
  const [hydrated, setHydrated] = useState(false)

  useEffect(() => {
    let cancelled = false
    setHydrated(false)
    void workersApi
      .get(workerId)
      .then((res) => {
        if (!cancelled) upsertWorker(res.snapshot)
      })
      .catch(() => {})
      .finally(() => {
        if (!cancelled) setHydrated(true)
      })
    return () => {
      cancelled = true
    }
  }, [workerId, upsertWorker])

  useEffect(() => {
    connectToWorker(workerId)
    return () => {
      disconnectSession(workerId)
    }
  }, [workerId, connectToWorker, disconnectSession])

  const status = snapshot?.status ?? 'pending'
  const title = snapshot?.title ?? workerId
  const model = snapshot?.model ?? ''
  const activity = snapshot ? workerActivityText(snapshot, t) : ''
  const isTerminal =
    status === 'completed' || status === 'failed' || status === 'stopped'

  const handleStop = async () => {
    if (stopping || isTerminal) return
    setStopping(true)
    try {
      await stopWorker(workerId)
    } finally {
      setStopping(false)
    }
  }

  const handleClose = () => {
    disconnectSession(workerId)
    closeTab(workerId)
  }

  return (
    <div className="flex-1 flex flex-col relative overflow-hidden bg-background text-on-surface">
      <div className="shrink-0 border-b border-[var(--color-border)] bg-[var(--color-surface-container)]">
        <div className="mx-auto max-w-[860px] flex flex-wrap items-center justify-between gap-x-4 gap-y-2 px-4 py-2 sm:px-8">
          <div className="min-w-0 flex-[1_1_15rem]">
            <div className="flex items-center gap-2">
              <span
                className="h-2 w-2 rounded-full flex-shrink-0"
                style={{
                  backgroundColor: statusColor(status),
                  animation:
                    status === 'running' || status === 'pending'
                      ? 'pulse-dot 1.4s ease-in-out infinite'
                      : undefined,
                }}
              />
              <span className="material-symbols-outlined text-[14px] text-[var(--color-text-tertiary)]">
                smart_toy
              </span>
              <span className="text-sm font-semibold text-[var(--color-text-primary)] truncate">
                {title}
              </span>
              {model && (
                <span className="text-xs text-[var(--color-text-secondary)] truncate">
                  {model}
                </span>
              )}
              <span className="text-xs text-[var(--color-text-secondary)] uppercase">
                {t(`chat.workers.status.${status}`)}
              </span>
            </div>
            {activity && (
              <p className="mt-1 text-xs text-[var(--color-text-tertiary)] truncate">
                {activity}
              </p>
            )}
          </div>
          <div className="flex items-center gap-2 flex-shrink-0">
            {!isTerminal && (
              <button
                type="button"
                onClick={handleStop}
                disabled={stopping}
                className="inline-flex min-h-8 items-center gap-1 px-2.5 py-1 text-[13px] rounded-md border border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-50"
              >
                <span className="material-symbols-outlined text-[14px]">stop</span>
                {t('chat.workers.stopWorker') || 'Stop'}
              </button>
            )}
            <button
              type="button"
              onClick={handleClose}
              className="inline-flex min-h-8 items-center gap-1 px-2.5 py-1 text-[13px] rounded-md border border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
            >
              <span className="material-symbols-outlined text-[14px]">close</span>
              {t('tabs.close') || 'Close'}
            </button>
          </div>
        </div>
      </div>

      {hydrated || snapshot ? (
        <div className="relative flex flex-1 min-h-0 flex-col">
          <SectionErrorBoundary label="MessageList" resetKeys={[workerId]}>
            <MessageList sessionId={workerId} />
          </SectionErrorBoundary>
        </div>
      ) : (
        <div className="flex flex-1 items-center justify-center text-[var(--color-text-tertiary)] text-sm">
          {t('common.loading') || 'Loading...'}
        </div>
      )}
    </div>
  )
}
