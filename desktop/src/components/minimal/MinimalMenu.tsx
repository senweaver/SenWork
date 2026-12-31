// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { navigateMinimalMenu, useMinimalMenu } from './menuInteraction'
import type { ReactNode } from 'react'
import { useTranslation } from '../../i18n'
import { useMinimalStore, MINIMAL_OPACITY_BOUNDS } from '../../stores/minimalStore'
import { forceQuit } from '../../lib/appClose'
import { exitMinimalMode, hideMinimalToTray, requestMainSettings } from '../../lib/minimalMode'

type MinimalMenuProps = {
  onClose: () => void
  onHeightChange: (height: number) => void
}

export function MinimalMenu({ onClose, onHeightChange }: MinimalMenuProps) {
  const t = useTranslation()
  const { panelRef, contentsRef } = useMinimalMenu(onClose, onHeightChange)
  const opacityPct = useMinimalStore((s) => s.opacityPct)
  const setOpacityPct = useMinimalStore((s) => s.setOpacityPct)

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
      <MinimalMenuRow
        icon="swap_horiz"
        label={t('minimal.menu.switch')}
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

      <MinimalMenuRow
        icon="settings"
        label={t('minimal.menu.settings')}
        onClick={() => {
          onClose()
          void requestMainSettings()
        }}
      />
      <MinimalMenuRow
        icon="dock_to_bottom"
        label={t('minimal.menu.tray')}
        onClick={() => {
          onClose()
          void hideMinimalToTray()
        }}
      />

      <div className="my-1 h-px bg-[var(--color-border-separator)]" />

      <MinimalMenuRow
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

function MinimalMenuRow({
  icon,
  label,
  onClick,
  danger,
}: {
  icon: string
  label: ReactNode
  onClick: () => void
  danger?: boolean
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`sw-menu-item flex w-full items-center gap-2 px-3 py-2 text-left text-[13px] transition-colors hover:bg-[var(--color-surface-hover)] ${
        danger ? 'text-[var(--color-error)]' : 'text-[var(--color-text-primary)]'
      }`}
    >
      <span className="material-symbols-outlined text-[16px]">{icon}</span>
      {label}
    </button>
  )
}
