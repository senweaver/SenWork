// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useChatStore } from '../../stores/chatStore'
import { useTranslation } from '../../i18n'
import { isTauriRuntime } from '../../lib/desktopRuntime'
import type { AgentTaskNotification } from '../../types/chat'

type Props = {
  sessionId: string
}

async function openLocalPath(path: string): Promise<void> {
  if (!path) return
  if (!isTauriRuntime()) {
    window.open(path, '_blank')
    return
  }
  try {
    const mod = (await import(/* @vite-ignore */ '@tauri-apps/plugin-shell')) as {
      open: (target: string) => Promise<void>
    }
    await mod.open(path)
  } catch (err) {
    console.warn('[AgentTaskNotifications] open output file failed', err)
  }
}

function statusMeta(status: AgentTaskNotification['status']) {
  switch (status) {
    case 'completed':
      return {
        icon: 'task_alt',
        tone: 'border-[var(--color-success)]/40 bg-[var(--color-success-container)]/45',
        accent: 'text-[var(--color-success)]',
        dot: 'bg-[var(--color-success)]',
        key: 'chat.taskNotification.completed' as const,
      }
    case 'failed':
      return {
        icon: 'error',
        tone: 'border-[var(--color-error)]/40 bg-[var(--color-error-container)]/35',
        accent: 'text-[var(--color-error)]',
        dot: 'bg-[var(--color-error)]',
        key: 'chat.taskNotification.failed' as const,
      }
    default:
      return {
        icon: 'stop_circle',
        tone: 'border-[var(--color-warning)]/40 bg-[var(--color-warning-container)]/45',
        accent: 'text-[var(--color-warning)]',
        dot: 'bg-[var(--color-warning)]',
        key: 'chat.taskNotification.stopped' as const,
      }
  }
}

export function AgentTaskNotifications({ sessionId }: Props) {
  const t = useTranslation()
  const notifications = useChatStore(
    (s) => s.sessions[sessionId]?.agentTaskNotifications ?? null,
  )
  const dismiss = useChatStore((s) => s.dismissAgentTaskNotification)

  const items = notifications ? Object.values(notifications) : []
  if (items.length === 0) return null

  return (
    <div className="mb-3 flex w-full min-w-0 max-w-[860px] flex-col gap-2">
      {items.map((n) => {
        const meta = statusMeta(n.status)
        return (
          <div
            key={n.toolUseId}
            role="status"
            aria-live="polite"
            className={`flex min-w-0 flex-col gap-1.5 rounded-md border px-3 py-2 text-sm text-[var(--color-text-primary)] ${meta.tone}`}
          >
            <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
              <span aria-hidden className={`size-2 flex-shrink-0 rounded-full ${meta.dot}`} />
              <span className={`material-symbols-outlined text-[16px] ${meta.accent}`}>{meta.icon}</span>
              <span className="min-w-0 font-medium [overflow-wrap:anywhere]">{t(meta.key)}</span>
              <span className="ml-auto flex shrink-0 items-center gap-2">
                {n.outputFile && (
                  <button
                    type="button"
                    onClick={() => void openLocalPath(n.outputFile as string)}
                    title={n.outputFile}
                    className="rounded border border-[var(--color-border)] bg-[var(--color-surface)]/60 px-2 py-0.5 text-xs font-medium text-[var(--color-text-primary)] transition-colors hover:bg-[var(--color-surface-hover)]"
                  >
                    {t('chat.taskNotification.openResult')}
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => dismiss(sessionId, n.toolUseId)}
                  className="rounded border border-[var(--color-border)] bg-[var(--color-surface)]/60 px-2 py-0.5 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
                >
                  {t('chat.taskNotification.dismiss')}
                </button>
              </span>
            </div>
            {n.summary && (
              <div className="min-w-0 whitespace-pre-wrap text-xs text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">
                {n.summary}
              </div>
            )}
          </div>
        )
      })}
    </div>
  )
}
