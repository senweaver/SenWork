// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useState } from 'react'
import { useTranslation } from '../i18n'
import type { CustomSettingsSubTab } from '../stores/uiStore'
import { WebResearchSettings } from './WebResearchSettings'
import { CustomToolList } from '../components/tools/CustomToolList'
import { RuleList } from '../components/rules/RuleList'
import { UserRulesList } from '../components/rules/UserRulesList'

export function CustomSettings() {
  const t = useTranslation()
  const [tab, setTab] = useState<CustomSettingsSubTab>('tools')

  return (
    <div className="space-y-4">
      <div>
        <h2 className="text-base font-semibold text-[var(--color-text-primary)]">
          {t('settings.custom.title')}
        </h2>
        <p className="text-xs text-[var(--color-text-secondary)] mt-1">
          {t('settings.custom.description')}
        </p>
      </div>

      <div className="flex items-center gap-1 border-b border-[var(--color-border)] flex-wrap">
        <SubTabButton
          active={tab === 'tools'}
          onClick={() => setTab('tools')}
          icon="extension"
          label={t('settings.toolsAndMcps.subtabTools')}
        />
        <SubTabButton
          active={tab === 'guardrails'}
          onClick={() => setTab('guardrails')}
          icon="shield"
          label={t('settings.toolsAndMcps.subtabGuardrails')}
        />
        <SubTabButton
          active={tab === 'web'}
          onClick={() => setTab('web')}
          icon="public"
          label={t('settings.toolsAndMcps.subtabWeb')}
        />
        <SubTabButton
          active={tab === 'rules'}
          onClick={() => setTab('rules')}
          icon="rule"
          label={t('settings.rsk.subtabRules')}
        />
      </div>

      {tab === 'tools' && <CustomToolList />}
      {tab === 'guardrails' && <RuleList />}
      {tab === 'web' && <WebResearchSettings />}
      {tab === 'rules' && <UserRulesList />}
    </div>
  )
}

function SubTabButton({
  active,
  onClick,
  icon,
  label,
}: {
  active: boolean
  onClick: () => void
  icon: string
  label: string
}) {
  return (
    <button
      onClick={onClick}
      className={`flex items-center gap-1.5 px-2.5 py-1.5 text-xs transition-colors border-b-2 -mb-[1px] ${
        active
          ? 'border-[var(--color-brand)] text-[var(--color-text-primary)] font-medium'
          : 'border-transparent text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]'
      }`}
    >
      <span className="material-symbols-outlined text-[14px]">{icon}</span>
      {label}
    </button>
  )
}
