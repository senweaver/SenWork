// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useState } from 'react'
import { useTranslation } from '../../i18n'
import {
  testDecisionService,
  type DecisionScreenshotMode,
  type DecisionSettings,
  type DecisionSettingsPatch,
  type DecisionTestResult,
} from '../../api/computer'
import { useComputerUseStore } from '../../stores/computerUseStore'
import { computerErrorText, localizeComputerMessage } from '../../lib/computerMessages'

const PATH_PRESETS = ['/v1/decisions', '/v1/systemone']

type ThinkModeChoice = 'default' | 'never' | 'auto' | 'always'

type FormState = {
  endpoint: string
  path: string
  apiKey: string
  clearApiKey: boolean
  timeoutMs: number
  screenshot: DecisionScreenshotMode
  maxCandidates: number
  minConfidence: number
  noneThreshold: number
  effectThreshold: number
  thinkMode: ThinkModeChoice
  gate: string
  thinkBudget: string
}

function toForm(settings: DecisionSettings): FormState {
  return {
    endpoint: settings.endpoint,
    path: settings.path,
    apiKey: '',
    clearApiKey: false,
    timeoutMs: settings.timeoutMs,
    screenshot: settings.screenshot,
    maxCandidates: settings.maxCandidates,
    minConfidence: settings.minConfidence,
    noneThreshold: settings.noneThreshold,
    effectThreshold: settings.effectThreshold,
    thinkMode: settings.thinkMode ?? 'default',
    gate: settings.gate === null ? '' : String(settings.gate),
    thinkBudget: settings.thinkBudget === null ? '' : String(settings.thinkBudget),
  }
}

function toPatch(form: FormState): DecisionSettingsPatch {
  const gate = form.gate.trim() === '' ? null : Number(form.gate)
  const budget = form.thinkBudget.trim() === '' ? null : Number.parseInt(form.thinkBudget, 10)
  return {
    endpoint: form.endpoint.trim(),
    path: form.path.trim(),
    ...(form.apiKey.trim() ? { apiKey: form.apiKey.trim() } : {}),
    ...(form.clearApiKey ? { clearApiKey: true } : {}),
    timeoutMs: form.timeoutMs,
    screenshot: form.screenshot,
    maxCandidates: form.maxCandidates,
    minConfidence: form.minConfidence,
    noneThreshold: form.noneThreshold,
    effectThreshold: form.effectThreshold,
    thinkMode: form.thinkMode === 'default' ? null : form.thinkMode,
    gate: gate !== null && Number.isFinite(gate) ? gate : null,
    thinkBudget: budget !== null && Number.isFinite(budget) ? budget : null,
  }
}

function sameForm(a: FormState, b: FormState): boolean {
  return JSON.stringify(a) === JSON.stringify(b)
}

const inputClass =
  'w-full rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 py-1.5 text-[12px] text-[var(--color-text-primary)] outline-none focus:border-[var(--color-brand)] disabled:opacity-60'

export function DecisionSettingsDialog({ onClose }: { onClose: () => void }) {
  const t = useTranslation()
  const decision = useComputerUseStore((s) => s.decision)
  const decisionLoading = useComputerUseStore((s) => s.decisionLoading)
  const decisionError = useComputerUseStore((s) => s.decisionError)
  const loadDecision = useComputerUseStore((s) => s.loadDecision)
  const saveDecision = useComputerUseStore((s) => s.saveDecision)

  const [form, setForm] = useState<FormState | null>(decision ? toForm(decision.settings) : null)
  const [baseline, setBaseline] = useState<FormState | null>(form)
  const [showAdvanced, setShowAdvanced] = useState(false)
  const [testing, setTesting] = useState(false)
  const [testResult, setTestResult] = useState<DecisionTestResult | null>(null)

  useEffect(() => {
    void loadDecision().then((status) => {
      if (!status) return
      const next = toForm(status.settings)
      setForm((current) => current ?? next)
      setBaseline((current) => current ?? next)
    })
  }, [loadDecision])

  const dirty = useMemo(
    () => (form && baseline ? !sameForm(form, baseline) : false),
    [form, baseline],
  )

  const update = <K extends keyof FormState>(key: K, value: FormState[K]) => {
    setForm((current) => (current ? { ...current, [key]: value } : current))
  }

  const persist = async (): Promise<boolean> => {
    if (!form) return false
    const status = await saveDecision(toPatch(form))
    if (!status) return false
    const next = toForm(status.settings)
    setForm(next)
    setBaseline(next)
    return true
  }

  const handleTest = async () => {
    if (!form || testing) return
    if (dirty) {
      const ok = await persist()
      if (!ok) return
    }
    setTesting(true)
    setTestResult(null)
    try {
      const result = await testDecisionService()
      setTestResult(result)
      void loadDecision()
    } catch (err) {
      setTestResult({
        ok: false,
        error: {
          code: 'decision_unavailable',
          message: computerErrorText(err, 'computerUse.msg.unknownError'),
        },
      })
    } finally {
      setTesting(false)
    }
  }

  const health = decision?.health ?? null

  return (
    <div className="absolute inset-0 z-50 flex items-center justify-center bg-black/40 p-6" onClick={onClose}>
      <div
        className="sw-control-dialog flex max-h-full w-[min(620px,96vw)] flex-col overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex shrink-0 items-center gap-2 border-b border-[var(--color-border)] px-4 py-3">
          <span className="material-symbols-outlined text-[20px] text-[var(--color-brand)]">bolt</span>
          <div className="min-w-0">
            <div className="text-[13px] font-semibold text-[var(--color-text-primary)]">
              {t('computerUse.decision.title')}
            </div>
            <div className="text-[11px] text-[var(--color-text-secondary)]">
              {t('computerUse.decision.subtitle')}
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="ml-auto inline-flex items-center justify-center rounded-md border border-[var(--color-border)] px-2 py-1 text-[var(--color-text-secondary)] transition-colors hover:bg-black/[0.06] dark:hover:bg-white/[0.08]"
            aria-label={t('computerUse.skills.close')}
          >
            <span className="material-symbols-outlined text-[16px]">close</span>
          </button>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto p-4">
          <div
            className={`mb-3 flex items-start gap-2 rounded-lg border px-3 py-2 text-[11px] ${
              decision?.available
                ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400'
                : 'border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-400'
            }`}
          >
            <span className="material-symbols-outlined text-[15px]">
              {decision?.available ? 'check_circle' : 'error'}
            </span>
            <div className="min-w-0 flex-1 leading-snug">
              <div className="font-medium">
                {decision?.available
                  ? t('computerUse.decision.connected')
                  : t('computerUse.decision.disconnected')}
              </div>
              {health && (
                <div className="mt-0.5 break-all opacity-90">
                  {[
                    health.model,
                    health.kind,
                    health.engine,
                    health.images === true ? t('computerUse.decision.imagesSupported') : null,
                    t('computerUse.decision.latencyValue', { count: health.latencyMs }),
                  ]
                    .filter(Boolean)
                    .join(' · ')}
                </div>
              )}
              {!decision?.available && decision?.error && (
                <div className="mt-0.5 break-all opacity-90">
                  {localizeComputerMessage(decision.error.code, decision.error.message) ??
                    decision.error.message}
                </div>
              )}
              {decisionError && <div className="mt-0.5 break-all opacity-90">{decisionError}</div>}
            </div>
            <button
              type="button"
              onClick={() => void loadDecision()}
              disabled={decisionLoading}
              className="shrink-0 rounded-md border border-current/40 px-2 py-0.5 text-[10px] font-medium disabled:opacity-50"
            >
              {t('computerUse.decision.refresh')}
            </button>
          </div>

          {form ? (
            <div className="flex flex-col gap-3">
              <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                {t('computerUse.decision.endpoint')}
                <input
                  type="text"
                  value={form.endpoint}
                  onChange={(e) => update('endpoint', e.target.value)}
                  placeholder="http://127.0.0.1:8090"
                  className={`${inputClass} font-mono`}
                />
              </label>

              <div className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                {t('computerUse.decision.path')}
                <div className="flex items-center gap-2">
                  <input
                    type="text"
                    value={form.path}
                    onChange={(e) => update('path', e.target.value)}
                    className={`${inputClass} font-mono`}
                  />
                  {PATH_PRESETS.map((preset) => (
                    <button
                      key={preset}
                      type="button"
                      onClick={() => update('path', preset)}
                      className={`shrink-0 rounded-md border px-2 py-1 font-mono text-[10px] transition-colors ${
                        form.path === preset
                          ? 'border-[var(--color-brand)] bg-[var(--color-brand)]/10 text-[var(--color-brand)]'
                          : 'border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-black/[0.05] dark:hover:bg-white/[0.08]'
                      }`}
                    >
                      {preset}
                    </button>
                  ))}
                </div>
                <span className="text-[10px] text-[var(--color-text-tertiary)]">
                  {t('computerUse.decision.pathHint')}
                </span>
              </div>

              <div className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                {t('computerUse.decision.apiKey')}
                <div className="flex items-center gap-2">
                  <input
                    type="password"
                    value={form.apiKey}
                    onChange={(e) => {
                      update('apiKey', e.target.value)
                      if (e.target.value) update('clearApiKey', false)
                    }}
                    placeholder={
                      decision?.settings.hasApiKey && !form.clearApiKey
                        ? t('computerUse.decision.apiKeySet')
                        : t('computerUse.decision.apiKeyOptional')
                    }
                    className={inputClass}
                    autoComplete="off"
                  />
                  {decision?.settings.hasApiKey && (
                    <button
                      type="button"
                      onClick={() => {
                        update('clearApiKey', true)
                        update('apiKey', '')
                      }}
                      disabled={form.clearApiKey}
                      className="shrink-0 rounded-md border border-[var(--color-border)] px-2 py-1 text-[10px] text-[var(--color-text-secondary)] transition-colors hover:border-red-500/50 hover:text-red-500 disabled:opacity-50"
                    >
                      {t('computerUse.decision.clearApiKey')}
                    </button>
                  )}
                </div>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                  {t('computerUse.decision.timeout')}
                  <input
                    type="number"
                    min={1000}
                    max={120000}
                    step={500}
                    value={form.timeoutMs}
                    onChange={(e) => update('timeoutMs', Number(e.target.value) || 1000)}
                    className={inputClass}
                  />
                </label>
                <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                  {t('computerUse.decision.screenshot')}
                  <select
                    value={form.screenshot}
                    onChange={(e) => update('screenshot', e.target.value as DecisionScreenshotMode)}
                    className={inputClass}
                  >
                    <option value="off">{t('computerUse.decision.screenshotOff')}</option>
                    <option value="auto">{t('computerUse.decision.screenshotAuto')}</option>
                    <option value="always">{t('computerUse.decision.screenshotAlways')}</option>
                  </select>
                </label>
                <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                  {t('computerUse.decision.maxCandidates')}
                  <input
                    type="number"
                    min={2}
                    max={25}
                    value={form.maxCandidates}
                    onChange={(e) =>
                      update('maxCandidates', Math.min(25, Math.max(2, Number(e.target.value) || 2)))
                    }
                    className={inputClass}
                  />
                </label>
                <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                  {t('computerUse.decision.minConfidence')}
                  <input
                    type="number"
                    min={0}
                    max={1}
                    step={0.05}
                    value={form.minConfidence}
                    onChange={(e) =>
                      update('minConfidence', Math.min(1, Math.max(0, Number(e.target.value) || 0)))
                    }
                    className={inputClass}
                  />
                </label>
                <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                  {t('computerUse.decision.noneThreshold')}
                  <input
                    type="number"
                    min={0}
                    max={1}
                    step={0.05}
                    value={form.noneThreshold}
                    onChange={(e) =>
                      update('noneThreshold', Math.min(1, Math.max(0, Number(e.target.value) || 0)))
                    }
                    className={inputClass}
                  />
                </label>
                <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                  {t('computerUse.decision.effectThreshold')}
                  <input
                    type="number"
                    min={0}
                    max={1}
                    step={0.05}
                    value={form.effectThreshold}
                    onChange={(e) =>
                      update('effectThreshold', Math.min(1, Math.max(0, Number(e.target.value) || 0)))
                    }
                    className={inputClass}
                  />
                </label>
              </div>

              <button
                type="button"
                onClick={() => setShowAdvanced((v) => !v)}
                className="inline-flex items-center gap-1 self-start text-[11px] font-medium text-[var(--color-brand)] hover:opacity-80"
              >
                <span className="material-symbols-outlined text-[14px]">
                  {showAdvanced ? 'expand_less' : 'expand_more'}
                </span>
                {t('computerUse.decision.advanced')}
              </button>

              {showAdvanced && (
                <div className="flex flex-col gap-2 rounded-lg border border-[var(--color-border)] p-3">
                  <p className="text-[10px] leading-snug text-[var(--color-text-tertiary)]">
                    {t('computerUse.decision.thinkHint')}
                  </p>
                  <div className="grid grid-cols-3 gap-3">
                    <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                      {t('computerUse.decision.thinkMode')}
                      <select
                        value={form.thinkMode}
                        onChange={(e) => update('thinkMode', e.target.value as ThinkModeChoice)}
                        className={inputClass}
                      >
                        <option value="default">{t('computerUse.decision.thinkDefault')}</option>
                        <option value="never">never</option>
                        <option value="auto">auto</option>
                        <option value="always">always</option>
                      </select>
                    </label>
                    <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                      {t('computerUse.decision.gate')}
                      <input
                        type="number"
                        min={0}
                        max={1}
                        step={0.05}
                        value={form.gate}
                        onChange={(e) => update('gate', e.target.value)}
                        placeholder="0.6"
                        className={inputClass}
                      />
                    </label>
                    <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-secondary)]">
                      {t('computerUse.decision.thinkBudget')}
                      <input
                        type="number"
                        min={1}
                        max={16384}
                        value={form.thinkBudget}
                        onChange={(e) => update('thinkBudget', e.target.value)}
                        placeholder="512"
                        className={inputClass}
                      />
                    </label>
                  </div>
                </div>
              )}

              {testResult && (
                <div
                  className={`rounded-lg border px-3 py-2 text-[11px] ${
                    testResult.ok
                      ? 'border-[var(--color-border)] bg-[var(--color-background)] text-[var(--color-text-primary)]'
                      : 'border-red-500/30 bg-red-500/10 text-red-600 dark:text-red-400'
                  }`}
                >
                  {testResult.ok ? (
                    <div className="flex flex-col gap-1">
                      <div className="font-medium">
                        {t('computerUse.decision.testSummary', {
                          latency: testResult.medianLatencyMs ?? 0,
                          correct: testResult.correct ?? 0,
                          total: testResult.total ?? 0,
                        })}
                      </div>
                      {testResult.model && (
                        <div className="text-[var(--color-text-secondary)]">{testResult.model}</div>
                      )}
                      <ul className="flex flex-col gap-0.5 text-[10px] text-[var(--color-text-secondary)]">
                        {(testResult.runs ?? []).map((run, idx) => (
                          <li key={idx} className="flex items-center gap-2">
                            <span
                              className={`material-symbols-outlined text-[12px] ${
                                run.correct ? 'text-[var(--color-success)]' : 'text-[var(--color-warning)]'
                              }`}
                            >
                              {run.correct ? 'check' : 'priority_high'}
                            </span>
                            <span className="tabular-nums">{run.latencyMs}ms</span>
                            <span className="truncate">{run.choiceLabel ?? run.choice ?? '-'}</span>
                            {typeof run.confidence === 'number' && (
                              <span className="tabular-nums">{Math.round(run.confidence * 100)}%</span>
                            )}
                          </li>
                        ))}
                      </ul>
                    </div>
                  ) : (
                    <div className="break-all">
                      {testResult.error
                        ? (localizeComputerMessage(testResult.error.code, testResult.error.message) ??
                          testResult.error.message)
                        : t('computerUse.msg.unknownError')}
                    </div>
                  )}
                </div>
              )}

              <p className="text-[10px] leading-snug text-[var(--color-text-tertiary)]">
                {t('computerUse.decision.deployHint')}
              </p>
            </div>
          ) : (
            <div className="py-8 text-center text-[12px] text-[var(--color-text-secondary)]">
              {decisionLoading ? t('common.loading') : decisionError ?? t('common.loading')}
            </div>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-2 border-t border-[var(--color-border)] p-3">
          <button
            type="button"
            onClick={() => void handleTest()}
            disabled={!form || testing || decisionLoading}
            className="inline-flex items-center gap-1.5 rounded-lg border border-[var(--color-border)] px-3 py-1.5 text-[12px] font-medium text-[var(--color-text-primary)] transition-colors hover:border-[var(--color-brand)]/50 hover:text-[var(--color-brand)] disabled:opacity-50"
          >
            <span
              className={`material-symbols-outlined text-[15px] ${testing ? 'animate-spin' : ''}`}
            >
              {testing ? 'progress_activity' : 'network_check'}
            </span>
            {testing ? t('computerUse.decision.testing') : t('computerUse.decision.test')}
          </button>
          <div className="ml-auto flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-[var(--color-border)] px-3 py-1.5 text-[12px] font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-black/[0.06] dark:hover:bg-white/[0.08]"
            >
              {t('common.cancel')}
            </button>
            <button
              type="button"
              onClick={() => void persist()}
              disabled={!form || !dirty || decisionLoading}
              className="inline-flex items-center gap-1.5 rounded-lg bg-[var(--color-brand)] px-3 py-1.5 text-[12px] font-semibold text-[var(--color-on-primary)] transition-opacity hover:opacity-90 disabled:opacity-50"
            >
              {t('common.save')}
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}

export default DecisionSettingsDialog
