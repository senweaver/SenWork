// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useState } from 'react'
import { useChatStore } from '../../stores/chatStore'
import { useTranslation } from '../../i18n'

type Props = {
  sessionId: string
}

function formatCountdown(remainingMs: number): string {
  const secs = Math.max(0, Math.ceil(remainingMs / 1000))
  return `${secs}s`
}

function classLabel(klass: string, t: ReturnType<typeof useTranslation>): string {
  switch (klass) {
    case 'engine_overloaded':
      return t('chat.retry.engineOverloaded')
    case 'account_rate_limited':
      return t('chat.retry.accountRateLimited')
    case 'transient':
      return t('chat.retry.transient')
    default:
      return klass
  }
}

export function ProviderRetryBanner({ sessionId }: Props) {
  const t = useTranslation()
  const notice = useChatStore((s) => s.sessions[sessionId]?.providerRetry ?? null)
  const stopGeneration = useChatStore((s) => s.stopGeneration)
  const [now, setNow] = useState<number>(() => Date.now())

  useEffect(() => {
    if (!notice) return
    const id = window.setInterval(() => {
      setNow(Date.now())
    }, 250)
    return () => {
      window.clearInterval(id)
    }
  }, [notice?.receivedAt, notice?.attempt, notice])

  if (!notice) return null

  const remainingMs = Math.max(0, notice.waitDeadlineAt - now)
  const progressPct = notice.waitMs > 0
    ? Math.min(100, Math.max(0, 100 - (remainingMs / notice.waitMs) * 100))
    : 100

  const label = classLabel(notice.class, t)

  return (
    <div
      role="status"
      aria-live="polite"
      data-testid="provider-retry-banner"
      data-session-id={sessionId}
      className="mb-3 flex w-full min-w-0 max-w-[860px] flex-col gap-1.5 rounded-md border border-[var(--color-warning)]/40 bg-[var(--color-warning-container)]/45 px-3 py-2 text-sm text-[var(--color-text-primary)]"
    >
      <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
        <span
          aria-hidden="true"
          className="size-2 flex-shrink-0 rounded-full bg-[var(--color-warning)] animate-pulse"
        />
        <span className="min-w-0 font-medium [overflow-wrap:anywhere]">
          {t('chat.retry.title', { label })}
        </span>
        <span className="ml-auto flex shrink-0 items-center gap-2 text-xs text-[var(--color-text-secondary)]">
          <span>
            {t('chat.retry.attempt', {
              attempt: String(notice.attempt),
              max: String(notice.maxAttempts),
            })}
          </span>
          <span>·</span>
          <span className="tabular-nums">{formatCountdown(remainingMs)}</span>
          <button
            type="button"
            onClick={() => stopGeneration(sessionId)}
            className="ml-2 rounded border border-[var(--color-warning)]/60 px-2 py-0.5 text-xs font-medium text-[var(--color-text-primary)] transition-colors hover:bg-[var(--color-warning)]/15"
          >
            {t('chat.retry.stopButton')}
          </button>
        </span>
      </div>
      <div className="min-w-0 text-xs text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">
        {notice.message}
        {notice.provider && (
          <span className="ml-2 text-[var(--color-text-tertiary)]">
            ({notice.provider}/{notice.model})
          </span>
        )}
      </div>
      <div className="h-1 w-full overflow-hidden rounded-full bg-[var(--color-warning)]/20">
        <div
          className="h-full bg-[var(--color-warning)]/80 transition-[width] duration-200 ease-linear"
          style={{ width: `${progressPct}%` }}
        />
      </div>
    </div>
  )
}
