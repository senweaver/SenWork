// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useMemo, useRef } from 'react'
import { createPortal } from 'react-dom'
import { useShallow } from 'zustand/react/shallow'
import { useUIStore } from '../../stores/uiStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useChatStore } from '../../stores/chatStore'
import { useTabStore } from '../../stores/tabStore'
import { useTranslation } from '../../i18n'
import { useDockSuspend } from '../../hooks/useDockSuspend'
import type { CodingModeId } from '../../types/codingMode'
import { VISIBLE_CODING_MODES } from '../../types/codingMode'
import type { TranslationKey } from '../../i18n'
import { CODING_MODE_GLYPH, resolveCodingModeTraits } from './codingModePresentation'

const QUICK_MODE_ORDER: CodingModeId[] = VISIBLE_CODING_MODES.filter(
  (id) => id !== 'auto',
)

const QUICK_MODE_HOTKEY: Partial<Record<CodingModeId, string>> = {
  agent: '1',
  plan: '2',
  curator: '3',
  ask: '4',
  debug: '5',
}

const ITEM_SELECTOR = '[data-quick-mode-item]'

export function QuickModeSwitcher() {
  const t = useTranslation()
  const { activeModal, closeModal } = useUIStore(
    useShallow((s) => ({ activeModal: s.activeModal, closeModal: s.closeModal })),
  )
  const { globalCodingMode, codingModes } = useSettingsStore(
    useShallow((s) => ({
      globalCodingMode: s.codingMode,
      codingModes: s.codingModes,
    })),
  )
  const activeTabId = useTabStore((s) => s.activeTabId)
  const sessionCodingMode = useChatStore((s) =>
    activeTabId ? s.sessionCodingMode[activeTabId] : undefined,
  )
  const hasSession = useChatStore((s) =>
    activeTabId ? Boolean(s.sessions[activeTabId]) : false,
  )
  const currentMode = sessionCodingMode ?? globalCodingMode
  const panelRef = useRef<HTMLDivElement>(null)

  const open = activeModal === 'quick-mode-switcher'
  useDockSuspend(open)

  const items = useMemo(
    () =>
      QUICK_MODE_ORDER.map((id) => {
        const backend = codingModes.find((m) => m.id === id)
        const traits = resolveCodingModeTraits(id, backend?.permissionMode)
        return {
          id,
          label: t(`codingMode.${id}.label` as TranslationKey) || backend?.label || id,
          description: t(`codingMode.${id}.description` as TranslationKey),
          hotkey: QUICK_MODE_HOTKEY[id],
          autonomous: traits.isAutonomous,
          readOnly: traits.isReadOnly,
        }
      }),
    [codingModes, t],
  )

  const applyMode = useCallback(
    (id: CodingModeId) => {
      closeModal()
      const tabId = useTabStore.getState().activeTabId
      const chat = useChatStore.getState()
      if (tabId && chat.sessions[tabId]) {
        if (chat.sessionCodingMode[tabId] !== id) {
          chat.setSessionCodingMode(tabId, id, 'session')
        }
        return
      }
      void useSettingsStore.getState().requestSetCodingMode(id)
    },
    [closeModal],
  )

  useEffect(() => {
    if (!open) return
    const previous =
      document.activeElement instanceof HTMLElement ? document.activeElement : null
    const frame = requestAnimationFrame(() => {
      const panel = panelRef.current
      if (!panel) return
      const target =
        panel.querySelector<HTMLElement>(`${ITEM_SELECTOR}[aria-current="true"]`) ??
        panel.querySelector<HTMLElement>(ITEM_SELECTOR)
      target?.focus({ preventScroll: true })
    })
    return () => {
      cancelAnimationFrame(frame)
      if (previous && previous.isConnected && previous !== document.body) {
        previous.focus({ preventScroll: true })
      }
    }
  }, [open])

  useEffect(() => {
    if (!open) return
    const moveFocus = (step: 1 | -1) => {
      const panel = panelRef.current
      if (!panel) return
      const buttons = Array.from(panel.querySelectorAll<HTMLElement>(ITEM_SELECTOR))
      if (buttons.length === 0) return
      const active = document.activeElement
      const index = active instanceof HTMLElement ? buttons.indexOf(active) : -1
      const next =
        index < 0
          ? step === 1
            ? 0
            : buttons.length - 1
          : (index + step + buttons.length) % buttons.length
      buttons[next]?.focus({ preventScroll: false })
    }
    const handler = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        closeModal()
        return
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || e.key === 'Tab') {
        e.preventDefault()
        e.stopPropagation()
        moveFocus(e.key === 'ArrowUp' || (e.key === 'Tab' && e.shiftKey) ? -1 : 1)
        return
      }
      const key = e.key.length === 1 ? e.key.toUpperCase() : e.key
      const target = items.find((it) => it.hotkey === key)
      if (!target) return
      e.preventDefault()
      e.stopPropagation()
      applyMode(target.id)
    }
    document.addEventListener('keydown', handler, { capture: true })
    return () =>
      document.removeEventListener('keydown', handler, {
        capture: true,
      } as EventListenerOptions)
  }, [open, items, applyMode, closeModal])

  if (!open) return null

  const hotkeys = items.map((item) => item.hotkey).filter((key): key is string => Boolean(key))
  const firstHotkey = hotkeys[0]
  const lastHotkey = hotkeys[hotkeys.length - 1]

  return createPortal(
    <div
      className="fixed inset-0 z-[120] flex items-start justify-center bg-black/40 pt-[12vh]"
      onClick={closeModal}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('quickMode.title')}
        className="w-[480px] max-h-[70vh] overflow-hidden rounded-2xl bg-[var(--color-surface-container-lowest)] border border-[var(--color-border)] shadow-[var(--shadow-dropdown)]"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2 px-4 py-3 border-b border-[var(--color-border)] bg-[var(--color-surface-container-low)]">
          <span className="material-symbols-outlined text-[18px] text-[var(--color-text-secondary)]">
            tune
          </span>
          <div className="min-w-0 flex-1">
            <div className="text-sm font-bold text-[var(--color-text-primary)]">
              {t('quickMode.title')}
            </div>
            <div className="mt-0.5 flex items-center gap-1 text-[11px] text-[var(--color-text-tertiary)]">
              <span className="material-symbols-outlined text-[12px]">
                {hasSession ? 'push_pin' : 'info'}
              </span>
              <span className="truncate">
                {hasSession ? t('quickMode.scopeSession') : t('quickMode.scopeDefault')}
              </span>
            </div>
          </div>
          <span className="shrink-0 text-[10px] uppercase tracking-wider text-[var(--color-text-tertiary)]">
            {t('quickMode.escHint')}
          </span>
        </div>
        <div className="overflow-y-auto max-h-[calc(70vh-104px)] py-2">
          {items.map((item) => {
            const selected = item.id === currentMode
            return (
              <button
                key={item.id}
                type="button"
                data-quick-mode-item=""
                aria-current={selected ? 'true' : undefined}
                onClick={() => applyMode(item.id)}
                className={`w-full flex items-start gap-3 px-4 py-2.5 text-left transition-colors hover:bg-[var(--color-surface-hover)] focus-visible:bg-[var(--color-surface-hover)] focus-visible:outline-none ${
                  selected ? 'bg-[var(--color-surface-selected)]' : ''
                }`}
              >
                <span className="shrink-0 w-7 h-7 inline-flex items-center justify-center rounded-md border border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container)] text-[11px] font-bold text-[var(--color-text-secondary)] tabular-nums">
                  {item.hotkey}
                </span>
                <span
                  className={`material-symbols-outlined text-[20px] mt-0.5 shrink-0 ${
                    item.autonomous
                      ? 'text-[var(--color-error)]'
                      : item.readOnly
                      ? 'text-[var(--color-text-tertiary)]'
                      : 'text-[var(--color-text-secondary)]'
                  }`}
                >
                  {CODING_MODE_GLYPH[item.id]}
                </span>
                <div className="flex-1 min-w-0">
                  <div className="text-sm font-semibold text-[var(--color-text-primary)] flex items-center gap-1.5">
                    <span className="truncate">
                      {item.label}
                    </span>
                    {item.autonomous && (
                      <span className="shrink-0 text-[9px] uppercase tracking-wider px-1.5 py-0.5 rounded-full bg-[var(--color-error)]/12 text-[var(--color-error)]">
                        {t('codingMode.tag.autonomous')}
                      </span>
                    )}
                    {item.readOnly && (
                      <span className="shrink-0 text-[9px] uppercase tracking-wider px-1.5 py-0.5 rounded-full bg-[var(--color-surface-container)] text-[var(--color-text-tertiary)]">
                        {t('codingMode.tag.readOnly')}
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
                {selected && (
                  <span
                    className="material-symbols-outlined text-[18px] text-[var(--color-brand)] mt-0.5 shrink-0"
                    style={{ fontVariationSettings: "'FILL' 1" }}
                  >
                    check_circle
                  </span>
                )}
              </button>
            )
          })}
        </div>
        <div className="flex items-center justify-between gap-2 px-4 py-2 border-t border-[var(--color-border)] bg-[var(--color-surface-container-low)] text-[10px] text-[var(--color-text-tertiary)]">
          <span>
            {firstHotkey && lastHotkey
              ? t('quickMode.selectKeys', { first: firstHotkey, last: lastHotkey })
              : ''}
          </span>
          <span>{t('quickMode.footerHint')}</span>
        </div>
      </div>
    </div>,
    document.body,
  )
}
