// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useState, useEffect } from 'react'
import { useAdapterStore } from '../stores/adapterStore'
import { useTranslation } from '../i18n'
import type { TranslationKey } from '../i18n/locales/en'
import { Button } from '../components/shared/Button'
import { DirectoryPicker } from '../components/shared/DirectoryPicker'
import { SESSION_BACKEND_CHOICES } from '../components/adapters/channelDefinitions'
import type { GlobalChannelConfig } from '../types/adapter'

type SaveStatus = 'idle' | 'saved' | 'error'

export function AdapterSettings() {
  const t = useTranslation()
  const config = useAdapterStore((s) => s.config)
  const isLoading = useAdapterStore((s) => s.isLoading)
  const fetchConfig = useAdapterStore((s) => s.fetchConfig)
  const updateConfig = useAdapterStore((s) => s.updateConfig)

  const [defaultProjectDir, setDefaultProjectDir] = useState('')
  const [globalState, setGlobalState] = useState<GlobalChannelConfig>({})

  const [saving, setSaving] = useState<string | null>(null)
  const [saveStatus, setSaveStatus] = useState<Record<string, SaveStatus>>({})
  const [saveError, setSaveError] = useState<Record<string, string>>({})

  useEffect(() => {
    void fetchConfig()
  }, [fetchConfig])

  useEffect(() => {
    setDefaultProjectDir(config.defaultProjectDir ?? '')
    setGlobalState(config.global ?? {})
  }, [config])

  async function saveTopSection() {
    setSaving('__top')
    setSaveStatus((s) => ({ ...s, __top: 'idle' }))
    try {
      const patch: Record<string, unknown> = {}
      if (defaultProjectDir.trim()) patch.defaultProjectDir = defaultProjectDir.trim()
      patch.global = stripUndefined(globalState)
      await updateConfig(patch)
      setSaveStatus((s) => ({ ...s, __top: 'saved' }))
      setTimeout(() => setSaveStatus((s) => ({ ...s, __top: 'idle' })), 2000)
    } catch (err) {
      setSaveStatus((s) => ({ ...s, __top: 'error' }))
      setSaveError((s) => ({ ...s, __top: err instanceof Error ? err.message : 'Save failed' }))
    } finally {
      setSaving(null)
    }
  }

  if (isLoading) {
    return (
      <div className="flex items-center justify-center py-12 text-xs text-[var(--color-text-tertiary)]">
        <span className="material-symbols-outlined animate-spin text-[18px] mr-2">
          progress_activity
        </span>
        {t('common.loading')}
      </div>
    )
  }

  return (
    <section className="rounded-xl border border-[var(--color-border)] overflow-hidden">
        <SectionHeader
          icon="tune"
          label={t('settings.adapters.generalSection')}
          desc={t('settings.adapters.generalSectionDesc')}
        />
        <div className="p-3 space-y-4">
          <div className="flex flex-col gap-1">
            <label className="text-xs font-medium text-[var(--color-text-primary)]">
              {t('settings.adapters.defaultProject')}
            </label>
            <DirectoryPicker value={defaultProjectDir} onChange={setDefaultProjectDir} />
            <p className="text-xs text-[var(--color-text-tertiary)]">
              {t('settings.adapters.defaultProjectHint')}
            </p>
          </div>

          <div className="grid grid-cols-2 gap-3">
            <NumberField
              label={t('settings.adapters.fields.messageTimeoutSecs')}
              hint={t('settings.adapters.hints.messageTimeoutSecs')}
              value={globalState.messageTimeoutSecs}
              onChange={(v) => setGlobalState((s) => ({ ...s, messageTimeoutSecs: v }))}
            />
            <NumberField
              label={t('settings.adapters.fields.debounceMs')}
              hint={t('settings.adapters.hints.debounceMs')}
              value={globalState.debounceMs}
              onChange={(v) => setGlobalState((s) => ({ ...s, debounceMs: v }))}
            />
            <SelectField
              label={t('settings.adapters.fields.sessionBackend')}
              value={globalState.sessionBackend ?? 'sqlite'}
              options={SESSION_BACKEND_CHOICES.map((o) => ({
                value: o.value,
                label: t(o.i18nLabel as TranslationKey),
              }))}
              onChange={(v) => setGlobalState((s) => ({ ...s, sessionBackend: v || undefined }))}
            />
            <NumberField
              label={t('settings.adapters.fields.sessionTtlHours')}
              hint={t('settings.adapters.hints.sessionTtlHours')}
              value={globalState.sessionTtlHours}
              onChange={(v) => setGlobalState((s) => ({ ...s, sessionTtlHours: v }))}
            />
          </div>

          <div className="grid grid-cols-2 gap-2">
            <CheckboxField
              label={t('settings.adapters.fields.cli')}
              hint={t('settings.adapters.hints.cli')}
              value={globalState.cli ?? true}
              onChange={(v) => setGlobalState((s) => ({ ...s, cli: v }))}
            />
            <CheckboxField
              label={t('settings.adapters.fields.ackReactions')}
              hint={t('settings.adapters.hints.ackReactions')}
              value={globalState.ackReactions ?? true}
              onChange={(v) => setGlobalState((s) => ({ ...s, ackReactions: v }))}
            />
            <CheckboxField
              label={t('settings.adapters.fields.showToolCalls')}
              hint={t('settings.adapters.hints.showToolCalls')}
              value={globalState.showToolCalls ?? false}
              onChange={(v) => setGlobalState((s) => ({ ...s, showToolCalls: v }))}
            />
            <CheckboxField
              label={t('settings.adapters.fields.sessionPersistence')}
              hint={t('settings.adapters.hints.sessionPersistence')}
              value={globalState.sessionPersistence ?? true}
              onChange={(v) => setGlobalState((s) => ({ ...s, sessionPersistence: v }))}
            />
          </div>

          <div className="flex items-center gap-3 pt-1">
            <Button size="sm" onClick={saveTopSection} loading={saving === '__top'}>
              {t('settings.adapters.save')}
            </Button>
            {saveStatus['__top'] === 'saved' && (
              <span className="text-xs text-[var(--color-success)]">
                <span className="material-symbols-outlined text-[14px] align-middle mr-1">
                  check_circle
                </span>
                {t('settings.adapters.saved')}
              </span>
            )}
            {saveStatus['__top'] === 'error' && (
              <span className="text-xs text-[var(--color-error)]">
                <span className="material-symbols-outlined text-[14px] align-middle mr-1">
                  error
                </span>
                {saveError['__top']}
              </span>
            )}
          </div>
        </div>
      </section>
  )
}

function SectionHeader({ icon, label, desc }: { icon: string; label: string; desc?: string }) {
  return (
    <div className="flex items-start gap-2 px-3 py-2 bg-[var(--color-surface-hover)] border-b border-[var(--color-border)]">
      <span className="material-symbols-outlined text-[16px] text-[var(--color-text-secondary)] mt-0.5">
        {icon}
      </span>
      <div className="flex-1 min-w-0">
        <div className="text-xs font-semibold text-[var(--color-text-primary)]">{label}</div>
        {desc && <p className="text-xs text-[var(--color-text-tertiary)]">{desc}</p>}
      </div>
    </div>
  )
}

function NumberField({
  label,
  hint,
  value,
  onChange,
}: {
  label: string
  hint?: string
  value: number | undefined
  onChange: (v: number | undefined) => void
}) {
  return (
    <div>
      <label className="block text-xs font-medium text-[var(--color-text-primary)] mb-1">
        {label}
      </label>
      <input
        type="number"
        value={typeof value === 'number' ? value : ''}
        onChange={(e) => {
          const raw = e.target.value
          if (raw === '') onChange(undefined)
          else {
            const n = Number(raw)
            onChange(Number.isFinite(n) ? n : undefined)
          }
        }}
        className="h-8 w-full px-2.5 rounded-[var(--radius-md)] border border-[var(--color-border)] bg-[var(--color-surface)] text-xs text-[var(--color-text-primary)] focus:border-[var(--color-border-focus)] focus:shadow-[var(--shadow-focus-ring)] outline-none"
      />
      {hint && <p className="mt-1 text-xs text-[var(--color-text-tertiary)]">{hint}</p>}
    </div>
  )
}

function SelectField({
  label,
  value,
  options,
  onChange,
}: {
  label: string
  value: string
  options: Array<{ value: string; label: string }>
  onChange: (v: string) => void
}) {
  return (
    <div>
      <label className="block text-xs font-medium text-[var(--color-text-primary)] mb-1">
        {label}
      </label>
      <select
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className="h-8 w-full px-2.5 rounded-[var(--radius-md)] border border-[var(--color-border)] bg-[var(--color-surface)] text-xs text-[var(--color-text-primary)] focus:border-[var(--color-border-focus)] focus:shadow-[var(--shadow-focus-ring)] outline-none cursor-pointer"
      >
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </div>
  )
}

function CheckboxField({
  label,
  hint,
  value,
  onChange,
}: {
  label: string
  hint?: string
  value: boolean
  onChange: (v: boolean) => void
}) {
  return (
    <label className="flex items-start gap-2 cursor-pointer py-1.5">
      <input
        type="checkbox"
        checked={value}
        onChange={(e) => onChange(e.target.checked)}
        className="mt-0.5 w-4 h-4 rounded border-[var(--color-border)] accent-[var(--color-brand)]"
      />
      <div className="flex-1 min-w-0">
        <span className="text-xs text-[var(--color-text-primary)]">{label}</span>
        {hint && <p className="mt-0.5 text-xs text-[var(--color-text-tertiary)]">{hint}</p>}
      </div>
    </label>
  )
}

function stripUndefined<T extends Record<string, unknown>>(obj: T): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(obj)) {
    if (v === undefined) continue
    out[k] = v
  }
  return out
}
