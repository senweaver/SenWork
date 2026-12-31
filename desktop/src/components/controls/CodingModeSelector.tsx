// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useSettingsStore } from '../../stores/settingsStore'
import { useChatStore, selectAgentEnteredPlanMode } from '../../stores/chatStore'
import { useTabStore } from '../../stores/tabStore'
import { useTranslation } from '../../i18n'
import { useAnchoredDropdown } from '../../hooks/useAnchoredDropdown'
import type { CodingModeId } from '../../types/codingMode'
import {
  isVisibleCodingMode,
  CODING_MODE_ACCENT,
  sortByCodingModeOrder,
} from '../../types/codingMode'
import type { TranslationKey } from '../../i18n'
import { CODING_MODE_GLYPH, resolveCodingModeTraits } from './codingModePresentation'

type Props = {
  value?: CodingModeId
  onChange?: (mode: CodingModeId) => void
}

const FALLBACK_MODES: { id: CodingModeId; label: string; descriptionKey: TranslationKey }[] = [
  { id: 'auto', label: 'Auto', descriptionKey: 'codingMode.auto.description' },
  { id: 'agent', label: 'Agent', descriptionKey: 'codingMode.agent.description' },
  { id: 'spec', label: 'Spec', descriptionKey: 'codingMode.spec.description' },
  { id: 'plan', label: 'Plan', descriptionKey: 'codingMode.plan.description' },
  { id: 'curator', label: 'Curator', descriptionKey: 'codingMode.curator.description' },
  { id: 'ask', label: 'Ask', descriptionKey: 'codingMode.ask.description' },
  { id: 'debug', label: 'Debug', descriptionKey: 'codingMode.debug.description' },
  { id: 'harness', label: 'Harness', descriptionKey: 'codingMode.harness.description' },
]

export function CodingModeSelector({ value, onChange }: Props = {}) {
  const t = useTranslation()
  const storeMode = useSettingsStore((s) => s.codingMode)
  const requestSetCodingMode = useSettingsStore((s) => s.requestSetCodingMode)
  const codingModes = useSettingsStore((s) => s.codingModes)
  const codingModeOrder = useSettingsStore((s) => s.codingModeOrder)
  const setSessionCodingMode = useChatStore((s) => s.setSessionCodingMode)
  const activeTabId = useTabStore((s) => s.activeTabId)
  const sessionMode = useChatStore((s) =>
    activeTabId ? s.sessionCodingMode[activeTabId] : undefined,
  )
  const autoResolvedMode = useChatStore((s) =>
    activeTabId ? s.sessionAutoResolvedMode[activeTabId] : undefined,
  )
  const autoRouteReason = useChatStore((s) =>
    activeTabId ? s.sessionAutoRouteReason[activeTabId] : undefined,
  )
  const pendingMode = useChatStore((s) =>
    activeTabId ? s.sessionPendingCodingMode[activeTabId] : undefined,
  )
  const agentPlanning = useChatStore((s) =>
    activeTabId ? selectAgentEnteredPlanMode(s.sessions[activeTabId]?.messages) : false,
  )
  const [open, setOpen] = useState(false)
  const [pinning, setPinning] = useState(false)
  const anchorRef = useRef<HTMLDivElement>(null)
  const closeMenu = useCallback(() => {
    setOpen(false)
    setPinning(false)
  }, [])
  const { triggerRef, menuRef, style, portalTarget } = useAnchoredDropdown<HTMLButtonElement>(
    open,
    closeMenu,
    { estimatedHeight: 420, anchorRef },
  )

  const isControlled = value !== undefined
  const currentMode: CodingModeId = isControlled
    ? value
    : activeTabId
      ? sessionMode ?? storeMode
      : storeMode

  const sourceModes =
    codingModes.length > 0
      ? codingModes.map((m) => ({ id: m.id, permissionMode: m.permissionMode }))
      : FALLBACK_MODES.map((m) => ({ id: m.id, permissionMode: undefined }))

  const visibleModes = sourceModes.filter((m) => isVisibleCodingMode(m.id))
  const items = sortByCodingModeOrder(visibleModes, codingModeOrder)
    .map((m) => {
      const traits = resolveCodingModeTraits(m.id, m.permissionMode)
      return {
        id: m.id,
        label: t(`codingMode.${m.id}.label` as TranslationKey),
        description: t(`codingMode.${m.id}.description` as TranslationKey),
        isAutonomous: traits.isAutonomous,
        isReadOnly: traits.isReadOnly,
      }
    })

  const labelFor = (id: CodingModeId): string =>
    items.find((i) => i.id === id)?.label ?? t(`codingMode.${id}.label` as TranslationKey)
  const baseLabel = items.find((i) => i.id === currentMode)?.label ?? currentMode
  const autoPickedMode: CodingModeId | undefined =
    !isControlled && currentMode === 'auto' && autoResolvedMode && autoResolvedMode !== 'auto'
      ? autoResolvedMode
      : undefined
  const resolvedLabel = autoPickedMode ? labelFor(autoPickedMode) : undefined
  const currentLabel = resolvedLabel ? `${baseLabel} → ${resolvedLabel}` : baseLabel
  const autoRouteReasonText = autoPickedMode ? (autoRouteReason ?? '').trim() : ''
  const autoRouteTitle = resolvedLabel
    ? autoRouteReasonText
      ? t('codingMode.autoRoutedWithReason', { mode: resolvedLabel, reason: autoRouteReasonText })
      : t('codingMode.autoRouted', { mode: resolvedLabel })
    : ''
  const showPending = !isControlled && !!pendingMode && pendingMode !== currentMode
  const showAgentPlanning = !isControlled && agentPlanning && currentMode !== 'plan'
  const triggerTitle = [
    t('codingMode.selectorTitle'),
    autoRouteTitle,
    showPending && pendingMode
      ? t('codingMode.pendingSwitch', { mode: labelFor(pendingMode) })
      : '',
    showAgentPlanning ? t('codingMode.agentPlanningHint') : '',
  ]
    .filter(Boolean)
    .join('\n')

  async function applyMode(modeId: CodingModeId) {
    if (isControlled) {
      onChange?.(modeId)
      return
    }
    if (activeTabId && useChatStore.getState().sessions[activeTabId]) {
      setSessionCodingMode(activeTabId, modeId)
      return
    }
    await requestSetCodingMode(modeId)
  }

  function pinSessionMode(modeId: CodingModeId) {
    if (!activeTabId || !useChatStore.getState().sessions[activeTabId]) return
    setSessionCodingMode(activeTabId, modeId, 'session')
  }

  function handleSelect(modeId: CodingModeId) {
    if (pinning) pinSessionMode(modeId)
    else void applyMode(modeId)
    closeMenu()
  }

  function toggleMenu() {
    if (open && !pinning) {
      closeMenu()
      return
    }
    setPinning(false)
    setOpen(true)
  }

  function togglePinMenu() {
    if (open && pinning) {
      closeMenu()
      return
    }
    setPinning(true)
    setOpen(true)
  }

  const menuItems = pinning ? items.filter((item) => item.id !== 'auto') : items
  const highlightedMode = pinning ? autoPickedMode : currentMode

  const accentTokens = CODING_MODE_ACCENT[currentMode]
  const triggerClass = accentTokens
    ? 'flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-xs font-medium transition-colors hover:brightness-95'
    : 'flex shrink-0 items-center gap-1 rounded-full bg-[var(--color-surface-container-low)] px-2 py-0.5 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)]'
  const triggerStyle = accentTokens
    ? { backgroundColor: accentTokens.container, color: accentTokens.onContainer }
    : undefined

  return (
    <div ref={anchorRef} className="relative flex min-w-0 max-w-full items-center gap-1">
      <button
        ref={triggerRef}
        type="button"
        onClick={toggleMenu}
        className={`${triggerClass} h-8 focus-visible:outline-2`}
        style={triggerStyle}
        title={triggerTitle}
        aria-haspopup="menu"
        aria-expanded={open && !pinning}
      >
        <span className="material-symbols-outlined text-[12px]">
          {CODING_MODE_GLYPH[currentMode] ?? 'tune'}
        </span>
        <span>{currentLabel}</span>
        {showPending && pendingMode && (
          <span className="inline-flex items-center gap-0.5 rounded-full bg-[var(--color-surface-container-high)]/70 px-1.5 text-[10px] font-medium text-[var(--color-text-secondary)]">
            <span className="material-symbols-outlined animate-pulse text-[11px]">schedule</span>
            {labelFor(pendingMode)}
          </span>
        )}
        {showAgentPlanning && (
          <span className="inline-flex items-center gap-0.5 rounded-full bg-[var(--color-plan-accent)]/15 px-1.5 text-[10px] font-medium text-[var(--color-plan-accent)]">
            <span className="material-symbols-outlined text-[11px]">architecture</span>
            {t('codingMode.agentPlanningBadge')}
          </span>
        )}
        <span className="material-symbols-outlined text-[12px]">expand_more</span>
      </button>

      {autoPickedMode && (
        <span className="inline-flex min-w-0 items-center gap-1 rounded-full border border-[var(--color-border)] bg-[var(--color-surface-container-low)] py-px pl-1.5 pr-0.5 text-[10px] leading-4 text-[var(--color-text-secondary)]">
          {autoRouteReasonText && (
            <>
              <span className="material-symbols-outlined shrink-0 text-[11px] text-[var(--color-text-tertiary)]">
                alt_route
              </span>
              <span className="min-w-0 max-w-[220px] truncate" title={autoRouteTitle}>
                {autoRouteReasonText}
              </span>
            </>
          )}
          <button
            type="button"
            onClick={togglePinMenu}
            title={t('codingMode.autoRouteReselectHint')}
            aria-haspopup="menu"
            aria-expanded={open && pinning}
            className="shrink-0 rounded-full px-1.5 text-[10px] font-medium leading-4 text-[var(--color-text-accent)] transition-colors hover:bg-[var(--color-surface-hover)]"
          >
            {t('codingMode.autoRouteReselect')}
          </button>
        </span>
      )}

      {open && style && createPortal(
        <div
          ref={menuRef}
          role="menu"
          className="sw-menu w-[300px] p-1"
          style={style}
        >
          <div className="px-3 py-1.5 text-[10px] font-bold uppercase tracking-widest text-[var(--color-outline)]">
            {pinning ? t('codingMode.pinForSession') : t('codingMode.title')}
          </div>
          {menuItems.map((item) => {
            const readOnly = item.isReadOnly
            const autonomous = item.isAutonomous
            const highlighted = item.id === highlightedMode
            const itemAccent = CODING_MODE_ACCENT[item.id]
            const iconColorClass = itemAccent
              ? ''
              : autonomous
                ? 'text-[var(--color-error)]'
                : readOnly
                  ? 'text-[var(--color-text-tertiary)]'
                  : 'text-[var(--color-text-secondary)]'
            return (
              <button
                key={item.id}
                type="button"
                role="menuitemradio"
                aria-checked={highlighted}
                onClick={() => handleSelect(item.id)}
                className="sw-menu-item flex w-full items-start gap-2 rounded-lg px-2 py-2 text-left hover:bg-neutral-500/10 focus-visible:outline-2 focus-visible:-outline-offset-2"
              >
                <span
                  className={`material-symbols-outlined text-[16px] mt-0.5 shrink-0 ${iconColorClass}`}
                  style={itemAccent ? { color: itemAccent.accent } : undefined}
                >
                  {CODING_MODE_GLYPH[item.id] ?? 'tune'}
                </span>
                <div className="flex-1 min-w-0">
                  <div className="text-xs font-semibold text-[var(--color-text-primary)] flex items-center gap-1.5">
                    <span className="truncate" title={item.label}>
                      {item.label}
                    </span>
                    {autonomous && (
                      <span className="shrink-0 text-[10px] uppercase tracking-wider px-1.5 py-0.5 rounded-full bg-[var(--color-error)]/12 text-[var(--color-error)]">
                        {t('codingMode.tag.autonomous')}
                      </span>
                    )}
                    {readOnly && (
                      <span className="shrink-0 text-[10px] uppercase tracking-wider px-1.5 py-0.5 rounded-full bg-[var(--color-surface-container)] text-[var(--color-text-tertiary)]">
                        {t('codingMode.tag.readOnly')}
                      </span>
                    )}
                    {pinning && highlighted && (
                      <span className="shrink-0 text-[10px] uppercase tracking-wider px-1.5 py-0.5 rounded-full bg-[var(--color-brand)]/12 text-[var(--color-brand)]">
                        {t('codingMode.tag.autoPick')}
                      </span>
                    )}
                  </div>
                  <div
                    className="text-xs text-[var(--color-text-tertiary)] mt-0.5 truncate"
                    title={item.description}
                  >
                    {item.description}
                  </div>
                </div>
                {!pinning && highlighted && (
                  <span
                    className="material-symbols-outlined text-[16px] text-[var(--color-brand)] mt-0.5 shrink-0"
                    style={{ fontVariationSettings: "'FILL' 1" }}
                  >
                    check_circle
                  </span>
                )}
              </button>
            )
          })}
        </div>,
        portalTarget,
      )}

    </div>
  )
}
