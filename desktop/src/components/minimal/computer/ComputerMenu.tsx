// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { navigateMinimalMenu, useMinimalMenu } from '../menuInteraction'
import { useEffect, type ReactNode } from 'react'
import { useSettingsStore } from '../../../stores/settingsStore'
import { useTranslation } from '../../../i18n'
import { useMinimalStore, MINIMAL_OPACITY_BOUNDS } from '../../../stores/minimalStore'
import { useMinimalComputerStore, isComputerBusy } from '../../../stores/minimalComputerStore'
import { useMinimalRecorderStore } from '../../../stores/minimalRecorderStore'
import { useVoiceControlStore } from '../../../stores/voiceControlStore'
import { useComputerUseStore } from '../../../stores/computerUseStore'
import { forceQuit } from '../../../lib/appClose'
import {
  MINIMAL_EVENT_COMPUTER_EXIT,
  MINIMAL_EVENT_COMPUTER_STOP,
  MINIMAL_EVENT_RECORDER_CONTROL,
  exitMinimalMode,
  hideMinimalToTray,
  requestMainSettings,
} from '../../../lib/minimalMode'

type ComputerMenuProps = {
  onClose: () => void
  onHeightChange: (height: number) => void
}

export function ComputerMenu({ onClose, onHeightChange }: ComputerMenuProps) {
  const t = useTranslation()
  const isChinese = useSettingsStore((s) => s.locale === 'zh')
  const { panelRef, contentsRef } = useMinimalMenu(onClose, onHeightChange)
  const opacityPct = useMinimalStore((s) => s.opacityPct)
  const setOpacityPct = useMinimalStore((s) => s.setOpacityPct)
  const voiceEnabled = useVoiceControlStore((s) => s.enabled)
  const voiceSettingsLoaded = useVoiceControlStore((s) => s.settingsLoaded)
  const active = useMinimalComputerStore((s) => isComputerBusy(s.status) || s.status === 'call_user')
  const recording = useMinimalRecorderStore((s) => s.status === 'recording')
  const decisionReady = useComputerUseStore((s) => Boolean(s.decision?.available))
  const loadDecision = useComputerUseStore((s) => s.loadDecision)

  useEffect(() => {
    void loadDecision()
  }, [loadDecision])

  return (
    <div
      ref={panelRef}
      id="minimal-actions"
      role="group"
      aria-label={t('minimal.menu.settings')}
      onKeyDown={navigateMinimalMenu}
      className="sw-menu w-[204px] max-w-full self-end rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-glass)] shadow-[var(--shadow-dropdown)] backdrop-blur-md"
      onContextMenu={(e) => e.preventDefault()}
      onMouseDown={(e) => e.stopPropagation()}
    >
      <div ref={contentsRef} className="py-1.5">
      <ComputerMenuRow
        icon="open_in_full"
        label={t('minimal.computer.menu.restore')}
        onClick={() => {
          onClose()
          void exitMinimalMode()
        }}
      />

      <div className="px-3 py-2">
        <div className="mb-1 flex items-center justify-between text-[11px] text-[var(--color-text-secondary)]">
          <span className="inline-flex items-center gap-1.5">
            <span className="material-symbols-outlined text-[15px]">opacity</span>
            {t('minimal.menu.opacity')}
          </span>
          <span className="font-mono">{opacityPct}%</span>
        </div>
        <input
          type="range"
          aria-label={t('minimal.menu.opacity')}
          aria-valuetext={`${opacityPct}%`}
          min={MINIMAL_OPACITY_BOUNDS.min}
          max={MINIMAL_OPACITY_BOUNDS.max}
          step={5}
          value={opacityPct}
          onChange={(e) => setOpacityPct(Number.parseInt(e.target.value, 10))}
          className="h-1 w-full cursor-pointer accent-[var(--color-brand)]"
        />
      </div>

      <div className="my-1 h-px bg-[var(--color-border-separator)]" />

      <ComputerMenuRow
        icon={voiceEnabled ? 'mic' : 'mic_off'}
        label={t('minimal.computer.menu.voice')}
        disabled={!voiceSettingsLoaded}
        trailing={
          <span
            className={`material-symbols-outlined text-[16px] ${
              voiceEnabled ? 'text-[var(--color-brand)]' : 'text-[var(--color-text-tertiary)]'
            }`}
          >
            {voiceEnabled ? 'toggle_on' : 'toggle_off'}
          </span>
        }
        onClick={() => {
          void useVoiceControlStore.getState().setEnabled(!voiceEnabled)
        }}
      />
      <ComputerMenuRow
        icon="settings_voice"
        label={t('minimal.computer.menu.voiceSettings')}
        disabled={active || recording}
        onClick={() => {
          onClose()
          void requestMainSettings('voice')
        }}
      />
      <ComputerMenuRow
        icon="bolt"
        label={t('computerUse.decision.openSettings')}
        disabled={active || recording}
        trailing={
          <span
            className={`h-2 w-2 shrink-0 rounded-full ${
              decisionReady ? 'bg-emerald-500' : 'bg-amber-500'
            }`}
            title={
              decisionReady
                ? t('computerUse.decision.connected')
                : t('computerUse.decision.disconnected')
            }
          />
        }
        onClick={() => {
          onClose()
          void requestMainSettings('decision')
        }}
      />

      <div className="my-1 h-px bg-[var(--color-border-separator)]" />

      <ComputerMenuRow
        icon="swap_horiz"
        label={isChinese ? '退出操控' : t('minimal.computer.menu.exit')}
        onClick={() => {
          onClose()
          void (async () => {
            try {
              const { emit } = await import('@tauri-apps/api/event')
              await emit(MINIMAL_EVENT_COMPUTER_EXIT)
            } catch (err) {
              console.warn('[minimal] exit computer scene failed', err)
              return
            }
            await exitMinimalMode()
          })()
        }}
      />
      <ComputerMenuRow
        icon="dock_to_bottom"
        label={t('minimal.menu.tray')}
        onClick={() => {
          onClose()
          void (async () => {
            const status = useMinimalComputerStore.getState().status
            const recording = useMinimalRecorderStore.getState().status === 'recording'
            try {
              const { emit } = await import('@tauri-apps/api/event')
              if (isComputerBusy(status) || status === 'call_user') await emit(MINIMAL_EVENT_COMPUTER_STOP)
              if (recording) await emit(MINIMAL_EVENT_RECORDER_CONTROL, { action: 'stop' })
            } catch (err) {
              console.warn('[minimal] stop before hiding failed', err)
              return
            }
            await hideMinimalToTray()
          })()
        }}
      />

      <div className="my-1 h-px bg-[var(--color-border-separator)]" />

      <ComputerMenuRow
        icon="power_settings_new"
        label={t('minimal.menu.quit')}
        danger
        onClick={() => {
          onClose()
          void forceQuit()
        }}
      />
      </div>
    </div>
  )
}

function ComputerMenuRow({
  icon,
  label,
  onClick,
  danger,
  disabled,
  trailing,
}: {
  icon: string
  label: ReactNode
  onClick: () => void
  danger?: boolean
  disabled?: boolean
  trailing?: ReactNode
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className={`sw-menu-item flex w-full items-center gap-2 px-3 py-2 text-left text-[13px] transition-colors hover:bg-[var(--color-surface-hover)] disabled:cursor-not-allowed disabled:opacity-50 ${
        danger ? 'text-[var(--color-error)]' : 'text-[var(--color-text-primary)]'
      }`}
    >
      <span className="material-symbols-outlined text-[16px]">{icon}</span>
      <span className="min-w-0 flex-1 break-words">{label}</span>
      {trailing}
    </button>
  )
}
