// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useRef, useState } from 'react'
import type { FocusEvent, KeyboardEvent } from 'react'
import { useChatStore } from '../../stores/chatStore'
import { useTranslation } from '../../i18n'
import type { CodingModeId } from '../../types/codingMode'
import { focusChatComposer } from './composerFocus'

type Props = {
  messageId: string
  planPath: string
  targetMode: CodingModeId
  status: 'pending' | 'switched' | 'dismissed'
  superseded?: boolean
  sessionId?: string | null
  handoffKind?: 'plan' | 'curator'
}

export function ModeSwitchCard({
  messageId,
  status,
  superseded,
  sessionId,
  planPath,
  handoffKind,
}: Props) {
  const t = useTranslation()
  const confirmModeSwitch = useChatStore((s) => s.confirmModeSwitch)
  const dismissModeSwitch = useChatStore((s) => s.dismissModeSwitch)
  const cardRef = useRef<HTMLDivElement>(null)
  const [focusWithin, setFocusWithin] = useState(false)
  const isPending = status === 'pending' && !superseded
  const shortcutsActive = isPending && focusWithin

  const resolveCard = useCallback(
    (confirm: boolean) => {
      if (!sessionId) return
      const card = cardRef.current
      const hadFocus = !!card && card.contains(document.activeElement)
      if (confirm) confirmModeSwitch(sessionId, messageId)
      else dismissModeSwitch(sessionId, messageId)
      if (!hadFocus) return
      const current = useChatStore
        .getState()
        .sessions[sessionId]?.messages.find((m) => m.id === messageId)
      if (current && current.type === 'mode_switch_card' && current.status === 'pending') return
      focusChatComposer()
    },
    [sessionId, messageId, confirmModeSwitch, dismissModeSwitch],
  )

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!isPending) return
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.repeat) return
    const confirmCombo =
      event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey
    const dismissKey =
      event.key === 'Escape' &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey &&
      !event.shiftKey
    if (!confirmCombo && !dismissKey) return
    event.preventDefault()
    event.stopPropagation()
    resolveCard(confirmCombo)
  }

  const handleFocus = () => setFocusWithin(true)

  const handleBlur = (event: FocusEvent<HTMLDivElement>) => {
    const next = event.relatedTarget
    if (next instanceof Node && event.currentTarget.contains(next)) return
    setFocusWithin(false)
  }

  const inferredKind: 'plan' | 'curator' =
    handoffKind ??
    (planPath && /impl_blueprint\.md$/i.test(planPath) ? 'curator' : 'plan')
  const isCurator = inferredKind === 'curator'

  const containerBaseCls = isCurator
    ? 'rounded-[var(--radius-lg)] border border-[var(--color-curator-accent)]/55 ring-1 ring-[var(--color-curator-accent)]/25 shadow-[0_2px_18px_-8px_var(--color-curator-accent)] bg-[var(--color-surface-container-lowest)] overflow-hidden'
    : 'rounded-[var(--radius-lg)] border border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container-lowest)] overflow-hidden'
  const containerCls = `${containerBaseCls} outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-brand)]/35`

  const iconCls = isCurator
    ? 'material-symbols-outlined text-[16px] text-[var(--color-curator-accent)]'
    : 'material-symbols-outlined text-[16px] text-[var(--color-text-secondary)]'

  const titleText = isCurator
    ? t('curator.modeSwitchTitle')
    : t('plan.modeSwitchTitle')

  const bodyText = isCurator
    ? t('curator.modeSwitchBody')
    : t('plan.modeSwitchBody')

  const switchBtnCls = isCurator
    ? 'flex items-center gap-1 rounded-[var(--radius-md)] px-3 py-1 text-[11px] font-semibold bg-[var(--color-curator-accent)] text-[var(--color-on-curator-accent)] hover:bg-[var(--color-curator-accent-hover)] transition-all'
    : 'flex items-center gap-1 rounded-[var(--radius-md)] px-3 py-1 text-[11px] font-semibold bg-[var(--color-text-primary)] text-[var(--color-surface)] hover:brightness-110 transition-all'

  return (
    <div
      className={`mb-3 ${superseded ? 'opacity-60 saturate-50 pointer-events-none' : ''}`}
    >
      <div
        ref={cardRef}
        role="group"
        aria-label={titleText}
        tabIndex={isPending ? 0 : undefined}
        onKeyDown={handleKeyDown}
        onFocus={handleFocus}
        onBlur={handleBlur}
        className={containerCls}
      >
        <div className="flex items-center gap-2 px-3 py-2">
          <span className={iconCls}>
            swap_horiz
          </span>
          <span className="text-[12px] font-semibold text-[var(--color-text-primary)]">
            {titleText}
          </span>
          {status === 'switched' && (
            <span className="ml-auto inline-flex items-center gap-1 rounded-full bg-[var(--color-success)]/12 px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider text-[var(--color-success)]">
              <span className="material-symbols-outlined text-[12px]">check</span>
              {t('plan.modeSwitchSwitched')}
            </span>
          )}
          {status === 'dismissed' && (
            <span className="ml-auto inline-flex items-center gap-1 rounded-full bg-[var(--color-surface-container)] px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider text-[var(--color-text-tertiary)]">
              {t('plan.modeSwitchDismissed')}
            </span>
          )}
        </div>
        <div className="px-3 pb-2 text-[12px] text-[var(--color-text-secondary)] leading-relaxed">
          {bodyText}
        </div>
        {isPending && (
          <div className="flex items-center justify-end gap-2 border-t border-[var(--color-outline-variant)]/30 bg-[var(--color-surface-container-low)] px-3 py-1.5">
            <button
              type="button"
              aria-keyshortcuts="Escape"
              onClick={() => resolveCard(false)}
              className="flex items-center gap-1 rounded-[var(--radius-md)] px-2 py-1 text-[11px] font-medium text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] transition-colors"
            >
              {t('plan.skip')}
              {shortcutsActive && (
                <span className="text-[10px] leading-none text-[var(--color-text-tertiary)] tabular-nums px-1 py-0.5 rounded bg-[var(--color-surface-container)]">
                  {t('plan.skipKey')}
                </span>
              )}
            </button>
            <button
              type="button"
              aria-keyshortcuts="Control+Enter Meta+Enter"
              onClick={() => resolveCard(true)}
              className={switchBtnCls}
            >
              {t('plan.modeSwitchSwitch')}
              {shortcutsActive && (
                <span className="text-[10px] leading-none px-1 py-0.5 rounded bg-[var(--color-text-secondary)]/20">
                  {t('plan.modeSwitchSwitchShortcut')}
                </span>
              )}
            </button>
          </div>
        )}
      </div>
    </div>
  )
}
