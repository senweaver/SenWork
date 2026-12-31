// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useTranslation } from '../../../i18n'
import { requestMainSettings } from '../../../lib/minimalMode'

export function DecisionOfflineHint() {
  const t = useTranslation()
  return (
    <div className="flex flex-wrap items-center gap-1.5 rounded-lg border border-amber-500/40 bg-amber-500/10 px-2.5 py-1.5 text-[11px] text-amber-700 dark:text-amber-400">
      <span className="material-symbols-outlined shrink-0 text-[14px]">power_off</span>
      <span className="min-w-0 flex-1 leading-snug">{t('computerUse.decision.requiredForReplay')}</span>
      <button
        type="button"
        onClick={() => void requestMainSettings('decision')}
        className="max-w-[45%] shrink-0 rounded-md border border-amber-500/50 px-2 py-1 text-[12px] font-medium transition-colors hover:bg-amber-500/15"
      >
        {t('computerUse.decision.openSettings')}
      </button>
    </div>
  )
}
