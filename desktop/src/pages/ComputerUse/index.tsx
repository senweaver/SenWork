// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import './layout.css'
import { useSettingsStore } from '../../stores/settingsStore'
import { memo, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation, type TranslationKey } from '../../i18n'
import {
  useComputerUseStore,
  type ComputerStatus,
  type ComputerStep,
} from '../../stores/computerUseStore'
import { useComputerRecorderStore } from '../../stores/computerRecorderStore'
import { parseComputerTask, type ParsedTask } from '../../api/computer'
import { enterMinimalMode } from '../../lib/minimalMode'
import { computerErrorText } from '../../lib/computerMessages'
import {
  actionTypeKey,
  candidateSourceKey,
  decisionKindKey,
  parsedDetail,
  parsedKindKey,
  percentText,
} from '../../lib/computerTask'
import {
  clipboardImageFiles,
  fileToAttachment,
  toComputerAttachments,
  type LocalAttachment,
} from '../../lib/computerAttachments'
import { RecorderPanel } from './RecorderPanel'
import { SkillLibrary } from './SkillLibrary'
import { DecisionSettingsDialog } from './DecisionSettingsDialog'

function actionIcon(actionType: string): string {
  switch (actionType) {
    case 'click':
    case 'double_click':
    case 'right_click':
      return 'ads_click'
    case 'type':
      return 'keyboard'
    case 'key_press':
      return 'keyboard_command_key'
    case 'scroll':
      return 'swap_vert'
    case 'drag':
      return 'drag_pan'
    case 'move_mouse':
      return 'mouse'
    case 'switch_window':
      return 'tab'
    case 'wait':
      return 'hourglass_empty'
    default:
      return 'bolt'
  }
}

function statusKey(status: ComputerStatus): TranslationKey {
  switch (status) {
    case 'idle':
      return 'computerUse.status.idle'
    case 'connecting':
      return 'computerUse.connecting'
    case 'running':
      return 'computerUse.status.running'
    case 'thinking':
      return 'computerUse.status.thinking'
    case 'finished':
      return 'computerUse.status.finished'
    case 'call_user':
      return 'computerUse.status.callUser'
    case 'error':
      return 'computerUse.status.error'
    case 'stopped':
      return 'computerUse.status.stopped'
    default:
      return 'computerUse.status.idle'
  }
}

function statusColor(status: ComputerStatus): string {
  switch (status) {
    case 'running':
    case 'thinking':
    case 'connecting':
      return 'bg-[var(--color-brand)]/15 text-[var(--color-brand)]'
    case 'finished':
      return 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400'
    case 'call_user':
      return 'bg-amber-500/15 text-amber-600 dark:text-amber-400'
    case 'error':
      return 'bg-red-500/15 text-red-600 dark:text-red-400'
    default:
      return 'bg-[var(--color-text-secondary)]/12 text-[var(--color-text-secondary)]'
  }
}

const StepListItem = memo(function StepListItem({
  step,
  idx,
  active,
  onSelect,
}: {
  step: ComputerStep
  idx: number
  active: boolean
  onSelect: (index: number) => void
}) {
  const t = useTranslation()
  const effectThreshold = useComputerUseStore((s) => s.decision?.settings.effectThreshold ?? 0.5)
  if (step.kind === 'user_update') {
    return (
      <li>
        <div className="w-full rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2">
          <div className="mb-1 flex items-center gap-2">
            <span className="inline-flex items-center gap-1 rounded-md bg-amber-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-amber-600 dark:text-amber-400">
              <span className="material-symbols-outlined text-[13px]">
                record_voice_over
              </span>
              {t('computerUse.userUpdate')}
            </span>
          </div>
          <p className="text-[13px] leading-5 text-[var(--color-text-primary)]">
            {step.thought}
          </p>
        </div>
      </li>
    )
  }
  const decision = step.decision
  const effectLow =
    decision?.effectPrevious !== undefined && decision.effectPrevious < effectThreshold
  const actionKey = actionTypeKey(step.actionType)
  const confidenceText = percentText(decision?.confidence)
  return (
    <li>
      <button
        type="button"
        onClick={() => onSelect(idx)}
        className={`w-full rounded-lg border px-3 py-2 text-left transition-colors ${
          active
            ? 'border-[var(--color-brand)] bg-[var(--color-brand)]/8'
            : 'border-[var(--color-border)] bg-[var(--color-surface)] hover:border-[var(--color-brand)]/50'
        }`}
      >
        <div className="mb-1 flex items-center gap-2">
          <span className="inline-flex items-center gap-1 rounded-md bg-[var(--color-brand)]/12 px-1.5 py-0.5 text-[10px] font-semibold text-[var(--color-brand)]">
            <span className="material-symbols-outlined text-[13px]">
              {actionIcon(step.actionType)}
            </span>
            {actionKey ? t(actionKey) : step.actionType}
          </span>
          {step.elementDescription && (
            <span className="truncate text-[11px] text-[var(--color-text-secondary)]">
              {step.elementDescription}
            </span>
          )}
          {step.success === false && (
            <span className="material-symbols-outlined ml-auto text-[14px] text-red-500">
              error
            </span>
          )}
        </div>
        {step.thought && (
          <p className="text-[13px] leading-5 text-[var(--color-text-primary)]">
            {step.thought}
          </p>
        )}
        {step.value && (
          <p className="mt-1 truncate text-[11px] text-[var(--color-text-secondary)]">
            {step.value}
          </p>
        )}
        {decision && (
          <div className="mt-1.5 flex flex-wrap items-center gap-1.5 text-[10px]">
            <span className="rounded bg-[var(--color-text-secondary)]/12 px-1.5 py-0.5 text-[var(--color-text-secondary)]">
              {t(decisionKindKey(decision.kind))}
            </span>
            {confidenceText && (
              <span className="rounded bg-emerald-500/12 px-1.5 py-0.5 text-emerald-600 dark:text-emerald-400">
                {t('computerUse.decision.confidenceValue', { value: confidenceText })}
              </span>
            )}
            <span className="rounded bg-[var(--color-brand)]/10 px-1.5 py-0.5 tabular-nums text-[var(--color-brand)]">
              {t('computerUse.decision.latencyValue', { count: decision.latencyMs })}
            </span>
            {step.candidateSource && (
              <span className="rounded bg-[var(--color-text-secondary)]/10 px-1.5 py-0.5 text-[var(--color-text-tertiary)]">
                {t(candidateSourceKey(step.candidateSource))}
              </span>
            )}
            {effectLow && (
              <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-amber-600 dark:text-amber-400">
                {t('computerUse.decision.previousNoEffect')}
              </span>
            )}
          </div>
        )}
        {active && decision && decision.alternatives.length > 1 && (
          <ul className="mt-1.5 flex flex-col gap-0.5 border-t border-[var(--color-border)] pt-1.5 text-[10px] text-[var(--color-text-tertiary)]">
            {decision.alternatives.map((alt, i) => (
              <li key={`${alt.label}-${i}`} className="flex items-center gap-2">
                <span className="w-9 shrink-0 tabular-nums">{Math.round(alt.probability * 100)}%</span>
                <span className="truncate">{alt.label}</span>
              </li>
            ))}
          </ul>
        )}
      </button>
    </li>
  )
})

export function ComputerUsePage() {
  const t = useTranslation()

  const decision = useComputerUseStore((s) => s.decision)
  const decisionLoading = useComputerUseStore((s) => s.decisionLoading)
  const loadDecision = useComputerUseStore((s) => s.loadDecision)
  const maxSteps = useComputerUseStore((s) => s.maxSteps)
  const stepDelayMs = useComputerUseStore((s) => s.stepDelayMs)
  const task = useComputerUseStore((s) => s.task)
  const isChinese = useSettingsStore((s) => s.locale === 'zh')
  const decisionBanner = isChinese
    ? '操控需要已连接的决策模型，请先配置决策服务。'
    : t('computerUse.decision.requiredBanner')
  const status = useComputerUseStore((s) => s.status)
  const statusMessage = useComputerUseStore((s) => s.statusMessage)
  const error = useComputerUseStore((s) => s.error)
  const steps = useComputerUseStore((s) => s.steps)
  const selectedStepIndex = useComputerUseStore((s) => s.selectedStepIndex)
  const pendingSteer = useComputerUseStore((s) => s.pendingSteer)

  const setMaxSteps = useComputerUseStore((s) => s.setMaxSteps)
  const setStepDelayMs = useComputerUseStore((s) => s.setStepDelayMs)
  const setTask = useComputerUseStore((s) => s.setTask)
  const selectStep = useComputerUseStore((s) => s.selectStep)
  const send = useComputerUseStore((s) => s.send)
  const stop = useComputerUseStore((s) => s.stop)
  const sendReply = useComputerUseStore((s) => s.sendReply)
  const resetRun = useComputerUseStore((s) => s.reset)
  const showDecision = useComputerUseStore((s) => s.decisionSettingsOpen)
  const setShowDecision = useComputerUseStore((s) => s.setDecisionSettingsOpen)

  const [reply, setReply] = useState('')
  const [showRecorder, setShowRecorder] = useState(false)
  const [showSkills, setShowSkills] = useState(false)
  const [attachments, setAttachments] = useState<LocalAttachment[]>([])
  const [parseBusy, setParseBusy] = useState(false)
  const [parseError, setParseError] = useState<string | null>(null)
  const [parsed, setParsed] = useState<ParsedTask | null>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)
  const stepListRef = useRef<HTMLOListElement>(null)
  const prevSelectedRef = useRef<number | null>(null)

  useEffect(() => {
    void loadDecision()
  }, [loadDecision])

  useEffect(() => {
    setParsed(null)
  }, [task, attachments])

  useEffect(() => {
    const idx = selectedStepIndex ?? steps.length - 1
    if (idx < 0) return
    const selectionChanged = prevSelectedRef.current !== selectedStepIndex
    prevSelectedRef.current = selectedStepIndex
    const following =
      selectedStepIndex === null || selectedStepIndex >= steps.length - 1
    if (!selectionChanged && !following) return
    const el = stepListRef.current?.children[idx] as HTMLElement | undefined
    el?.scrollIntoView({ block: 'nearest' })
  }, [selectedStepIndex, steps.length])

  const recorderStatus = useComputerRecorderStore((s) => s.status)
  const recorderRecording = recorderStatus === 'recording'

  const busy = status === 'running' || status === 'thinking' || status === 'connecting'
  const finishedRun =
    steps.length > 0 &&
    (status === 'finished' || status === 'stopped' || status === 'error')
  const decisionReady = Boolean(decision?.available)

  const selectedStep: ComputerStep | null = useMemo(() => {
    if (selectedStepIndex === null) return steps.length > 0 ? steps[steps.length - 1] ?? null : null
    return steps[selectedStepIndex] ?? null
  }, [steps, selectedStepIndex])

  const addFiles = async (files: File[]) => {
    for (const file of files) {
      const attachment = await fileToAttachment(file)
      if (attachment) {
        setAttachments((prev) => [...prev, attachment])
      } else {
        setParseError(t('computerUse.attachmentRejected'))
      }
    }
  }

  const handlePaste = (event: React.ClipboardEvent) => {
    const files = clipboardImageFiles(event)
    if (files.length === 0) return
    event.preventDefault()
    void addFiles(files)
  }

  const removeAttachment = (id: string) => {
    setAttachments((prev) => prev.filter((a) => a.id !== id))
  }

  const handleSend = () => {
    if (recorderRecording) return
    setParseError(null)
    const text = task.trim()
    const hasAttachments = attachments.length > 0
    if (busy) {
      if (!text && !hasAttachments) return
      const ok = send(text, hasAttachments ? toComputerAttachments(attachments) : undefined)
      if (ok) {
        setTask('')
        setAttachments([])
      }
      return
    }
    if (!text || !decisionReady) return
    const ok = send(text, hasAttachments ? toComputerAttachments(attachments) : undefined)
    if (!ok) return
    setTask('')
    setAttachments([])
    void enterMinimalMode('computer')
  }

  const handleParse = async () => {
    if (parseBusy || busy || recorderRecording) return
    if (!task.trim() && attachments.length === 0) return
    setParseBusy(true)
    setParseError(null)
    try {
      const result = await parseComputerTask(task.trim(), toComputerAttachments(attachments))
      setParsed(result)
    } catch (err) {
      setParseError(computerErrorText(err, 'computerUse.msg.unknownError'))
    } finally {
      setParseBusy(false)
    }
  }

  const quickReply = (text: string) => {
    sendReply(text)
    setReply('')
  }

  return (
    <div className="sw-control relative flex min-h-0 flex-1 flex-col overflow-hidden bg-[var(--color-background)]">
      <div className="sw-control-toolbar flex shrink-0 flex-wrap items-center gap-3 border-b border-[var(--color-border)] bg-[var(--color-surface)] px-4 py-2.5">
        <div className="flex items-center gap-2">
          <span className="material-symbols-outlined text-[20px] text-[var(--color-brand)]">
            desktop_windows
          </span>
          <div className="leading-tight">
            <div className="text-[13px] font-semibold text-[var(--color-text-primary)]">
              {isChinese ? '操控' : t('computerUse.title')}
            </div>
            <div className="text-[11px] text-[var(--color-text-secondary)]">
              {t('computerUse.subtitle')}
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onClick={() => setShowRecorder(true)}
            disabled={busy || status === 'call_user'}
            className="inline-flex items-center gap-1.5 rounded-md border border-[var(--color-border)] px-2.5 py-1 text-[11px] font-medium text-[var(--color-text-primary)] transition-colors hover:border-red-500/50 hover:text-red-500 disabled:opacity-50"
          >
            <span className="material-symbols-outlined text-[15px]">fiber_manual_record</span>
            {t('computerUse.record.button')}
          </button>
          <button
            type="button"
            onClick={() => setShowSkills(true)}
            disabled={busy || status === 'call_user' || recorderRecording}
            className="inline-flex items-center gap-1.5 rounded-md border border-[var(--color-border)] px-2.5 py-1 text-[11px] font-medium text-[var(--color-text-primary)] transition-colors hover:border-[var(--color-brand)]/50 hover:text-[var(--color-brand)] disabled:opacity-50"
          >
            <span className="material-symbols-outlined text-[15px]">auto_awesome_motion</span>
            {t('computerUse.skills.button')}
          </button>
        </div>

        <button
          type="button"
          onClick={() => setShowDecision(true)}
          disabled={busy || status === 'call_user'}
          title={decision?.settings ? `${decision.settings.endpoint}${decision.settings.path}` : undefined}
          className={`inline-flex max-w-[320px] items-center gap-1.5 rounded-md border px-2.5 py-1 text-[11px] font-medium transition-colors disabled:opacity-60 ${
            decisionReady
              ? 'border-emerald-500/40 text-emerald-700 hover:bg-emerald-500/10 dark:text-emerald-400'
              : 'border-amber-500/50 text-amber-700 hover:bg-amber-500/10 dark:text-amber-400'
          }`}
        >
          <span
            className={`material-symbols-outlined text-[15px] ${decisionLoading ? 'animate-spin' : ''}`}
          >
            {decisionLoading ? 'progress_activity' : decisionReady ? 'bolt' : 'power_off'}
          </span>
          <span className="truncate">
            {decisionReady
              ? decision?.health?.model || t('computerUse.decision.connected')
              : t('computerUse.decision.disconnected')}
          </span>
          {decisionReady && decision?.health && (
            <span className="shrink-0 tabular-nums opacity-80">
              {t('computerUse.decision.latencyValue', { count: decision.health.latencyMs })}
            </span>
          )}
          <span className="material-symbols-outlined text-[14px] opacity-70">settings</span>
        </button>

        <label className="flex items-center gap-1.5 text-[11px] text-[var(--color-text-secondary)]">
          {t('computerUse.maxSteps')}
          <input
            type="number"
            min={1}
            max={200}
            value={maxSteps}
            disabled={busy}
            onChange={(e) => setMaxSteps(Number(e.target.value))}
            className="w-16 rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 py-1 text-[12px] text-[var(--color-text-primary)] outline-none disabled:opacity-60"
          />
        </label>

        <label className="flex items-center gap-1.5 text-[11px] text-[var(--color-text-secondary)]">
          {t('computerUse.stepDelay')}
          <input
            type="number"
            min={0}
            max={10000}
            step={100}
            value={stepDelayMs}
            disabled={busy}
            onChange={(e) => setStepDelayMs(Number(e.target.value))}
            className="w-20 rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-2 py-1 text-[12px] text-[var(--color-text-primary)] outline-none disabled:opacity-60"
          />
        </label>

        <div className="ml-auto flex flex-wrap items-center gap-2">
          <span
            className={`inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[11px] font-medium ${statusColor(
              status,
            )}`}
          >
            {busy && (
              <span className="material-symbols-outlined animate-spin text-[14px]">
                progress_activity
              </span>
            )}
            {t(statusKey(status))}
          </span>
          <button
            type="button"
            title={t('computerUse.minimize')}
            aria-label={t('computerUse.minimize')}
            onClick={() => void enterMinimalMode('computer')}
            className="inline-flex items-center justify-center rounded-md border border-[var(--color-border)] px-2 py-1 text-[var(--color-text-secondary)] transition-colors hover:bg-black/[0.06] dark:hover:bg-white/[0.08]"
          >
            <span className="material-symbols-outlined text-[16px]">picture_in_picture_alt</span>
          </button>
        </div>
      </div>

      {(busy || status === 'call_user') && (
        <div className="flex shrink-0 justify-end border-b border-[var(--color-border)] bg-[var(--color-surface)] px-3 py-1.5">
          <button
            type="button"
            onClick={stop}
            className="inline-flex min-h-8 items-center gap-1.5 rounded-lg bg-red-600 px-3 text-[13px] font-semibold text-white hover:bg-red-700"
          >
            <span className="material-symbols-outlined text-[16px]" aria-hidden="true">stop</span>
            {t('computerUse.stop')}
          </button>
        </div>
      )}

      <div className="sw-control-split min-h-0 flex-1 overflow-hidden">
        <div className="sw-control-scroll flex min-h-0 basis-2/5 flex-col border-r border-[var(--color-border)]">
          <div className="flex items-center gap-1.5 border-b border-[var(--color-border)] px-4 py-2 text-[12px] font-medium text-[var(--color-text-secondary)]">
            <span className="material-symbols-outlined text-[16px]">list_alt</span>
            {t('computerUse.steps')}
            {steps.length > 0 && (
              <span className="text-[var(--color-text-tertiary)]">({steps.length})</span>
            )}
          </div>

          <div className="min-h-0 flex-1 overflow-y-auto px-3 py-3">
            {steps.length === 0 ? (
              <div className="px-3 py-8 text-center text-[12px] leading-relaxed text-[var(--color-text-secondary)]">
                {t('computerUse.empty')}
              </div>
            ) : (
              <ol ref={stepListRef} className="flex flex-col gap-2">
                {steps.map((step, idx) => (
                  <StepListItem
                    key={step.uid}
                    step={step}
                    idx={idx}
                    active={(selectedStepIndex ?? steps.length - 1) === idx}
                    onSelect={selectStep}
                  />
                ))}
              </ol>
            )}
          </div>

          {!decisionReady && !decisionLoading && (
            <div className="mx-3 mb-2 flex flex-wrap items-center gap-2 rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2">
              <span className="material-symbols-outlined shrink-0 text-[15px] text-amber-600 dark:text-amber-400">
                warning
              </span>
              <span className="min-w-0 flex-1 text-[11px] leading-snug text-amber-700 dark:text-amber-400">
                {decision?.error?.message
                  ? `${decisionBanner} (${decision.error.message})`
                  : decisionBanner}
              </span>
              <button
                type="button"
                onClick={() => setShowDecision(true)}
                className="shrink-0 rounded-md border border-amber-500/50 px-2 py-1 text-[11px] font-medium text-amber-700 transition-colors hover:bg-amber-500/15 dark:text-amber-400"
              >
                {t('computerUse.decision.openSettings')}
              </button>
            </div>
          )}

          {error && (
            <div className="mx-3 mb-2 rounded-md border border-red-500/30 bg-red-500/10 px-3 py-2 text-[11px] text-red-600 dark:text-red-400">
              {error}
            </div>
          )}

          {statusMessage && status !== 'error' && status !== 'call_user' && (
            <div className="mx-3 mb-2 rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] px-3 py-2 text-[11px] text-[var(--color-text-secondary)]">
              {statusMessage}
            </div>
          )}

          <div className="shrink-0 border-t border-[var(--color-border)] p-3">
            {status === 'call_user' ? (
              <div className="flex flex-col gap-2">
                {statusMessage && (
                  <div className="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-[11px] leading-snug text-amber-700 dark:text-amber-400">
                    {statusMessage}
                  </div>
                )}
                <div className="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    onClick={() => quickReply('retry')}
                    className="inline-flex items-center gap-1 rounded-md border border-[var(--color-border)] px-2.5 py-1 text-[11px] font-medium text-[var(--color-text-primary)] transition-colors hover:border-[var(--color-brand)]/50 hover:text-[var(--color-brand)]"
                  >
                    <span className="material-symbols-outlined text-[14px]">refresh</span>
                    {t('computerUse.reply.retry')}
                  </button>
                  <button
                    type="button"
                    onClick={() => quickReply('skip')}
                    className="inline-flex items-center gap-1 rounded-md border border-[var(--color-border)] px-2.5 py-1 text-[11px] font-medium text-[var(--color-text-primary)] transition-colors hover:border-[var(--color-brand)]/50 hover:text-[var(--color-brand)]"
                  >
                    <span className="material-symbols-outlined text-[14px]">skip_next</span>
                    {t('computerUse.reply.skip')}
                  </button>
                </div>
                <textarea
                  value={reply}
                  onChange={(e) => setReply(e.target.value)}
                  placeholder={t('computerUse.replyPlaceholder')}
                  rows={2}
                  className="resize-none rounded-lg border border-[var(--color-border)] bg-[var(--color-background)] px-3 py-2 text-[12px] text-[var(--color-text-primary)] outline-none focus:border-[var(--color-brand)]"
                />
                <div className="flex flex-wrap gap-2">
                  <button
                    type="button"
                    onClick={() => quickReply(reply)}
                    disabled={!reply.trim()}
                    className="flex-1 rounded-lg bg-[var(--color-brand)] px-3 py-2 text-[12px] font-medium text-[var(--color-on-primary)] transition-opacity hover:opacity-90 disabled:opacity-50"
                  >
                    {t('computerUse.send')}
                  </button>
                  <button
                    type="button"
                    onClick={stop}
                    className="rounded-lg border border-red-500/40 px-3 py-2 text-[12px] font-medium text-red-600 transition-colors hover:bg-red-500/10 dark:text-red-400"
                  >
                    {t('computerUse.stop')}
                  </button>
                </div>
              </div>
            ) : (
              <div className="flex flex-col gap-2">
                {finishedRun && (
                  <button
                    type="button"
                    onClick={() => {
                      resetRun()
                      setTask('')
                    }}
                    className="flex items-center justify-center gap-1.5 rounded-lg border border-[var(--color-border)] px-3 py-2 text-[12px] font-medium text-[var(--color-text-primary)] transition-colors hover:border-[var(--color-brand)]/50 hover:text-[var(--color-brand)]"
                  >
                    <span className="material-symbols-outlined text-[16px]">restart_alt</span>
                    {t('computerUse.newTask')}
                  </button>
                )}
                {parsed && (
                  <div className="max-h-48 overflow-y-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] p-2">
                    <div className="mb-1 flex items-center gap-1.5 text-[11px] font-medium text-[var(--color-text-secondary)]">
                      <span className="material-symbols-outlined text-[14px]">checklist</span>
                      {t('computerUse.parse.title', { count: parsed.steps.length })}
                      <button
                        type="button"
                        onClick={() => setParsed(null)}
                        className="ml-auto inline-flex items-center text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
                        aria-label={t('computerUse.skills.close')}
                      >
                        <span className="material-symbols-outlined text-[14px]">close</span>
                      </button>
                    </div>
                    {parsed.steps.length === 0 ? (
                      <div className="text-[11px] text-[var(--color-text-tertiary)]">
                        {t('computerUse.parse.empty')}
                      </div>
                    ) : (
                      <ol className="flex flex-col gap-1">
                        {parsed.steps.map((item, i) => (
                          <li key={`${i}-${item.raw}`} className="flex items-start gap-1.5 text-[11px]">
                            <span className="w-4 shrink-0 text-right tabular-nums text-[var(--color-text-tertiary)]">
                              {i + 1}
                            </span>
                            <span
                              className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium ${
                                item.action.kind === 'goal'
                                  ? 'bg-amber-500/15 text-amber-600 dark:text-amber-400'
                                  : 'bg-[var(--color-brand)]/12 text-[var(--color-brand)]'
                              }`}
                            >
                              {t(parsedKindKey(item.action.kind))}
                            </span>
                            <span className="min-w-0 break-words text-[var(--color-text-primary)]">
                              {parsedDetail(item.action)}
                            </span>
                          </li>
                        ))}
                      </ol>
                    )}
                    {parsed.steps.some((item) => item.action.kind === 'goal') && (
                      <p className="mt-1 text-[10px] leading-snug text-[var(--color-text-tertiary)]">
                        {t('computerUse.parse.goalHint')}
                      </p>
                    )}
                  </div>
                )}
                {attachments.length > 0 && (
                  <div className="flex flex-wrap gap-1.5">
                    {attachments.map((a) => (
                      <span
                        key={a.id}
                        className="inline-flex max-w-[180px] items-center gap-1 rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-secondary)]"
                      >
                        <span className="material-symbols-outlined text-[12px]">
                          {a.dataBase64 ? 'image' : 'description'}
                        </span>
                        <span className="truncate">{a.name}</span>
                        <button
                          type="button"
                          onClick={() => removeAttachment(a.id)}
                          className="inline-flex items-center justify-center text-[var(--color-text-tertiary)] hover:text-red-500"
                          aria-label={t('common.delete')}
                        >
                          <span className="material-symbols-outlined text-[12px]">close</span>
                        </button>
                      </span>
                    ))}
                  </div>
                )}
                <textarea
                  value={task}
                  onChange={(e) => setTask(e.target.value)}
                  onPaste={handlePaste}
                  placeholder={
                    busy ? t('computerUse.steerPlaceholder') : t('computerUse.taskPlaceholder')
                  }
                  rows={3}
                  disabled={recorderRecording}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey) && !e.nativeEvent.isComposing && e.keyCode !== 229 && !e.repeat) {
                      e.preventDefault()
                      handleSend()
                    }
                  }}
                  className="resize-none rounded-lg border border-[var(--color-border)] bg-[var(--color-background)] px-3 py-2 text-[12px] text-[var(--color-text-primary)] outline-none focus:border-[var(--color-brand)] disabled:opacity-60"
                />
                <input
                  ref={fileInputRef}
                  type="file"
                  multiple
                  accept="image/png,image/jpeg,image/webp,image/gif,.txt,.md,.markdown,.json,.csv,.log,.yaml,.yml"
                  className="hidden"
                  onChange={(e) => {
                    const files = Array.from(e.target.files ?? [])
                    e.target.value = ''
                    void addFiles(files)
                  }}
                />
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    onClick={() => fileInputRef.current?.click()}
                    disabled={recorderRecording}
                    title={t('computerUse.attach')}
                    aria-label={t('computerUse.attach')}
                    className="inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--color-border)] text-[var(--color-text-secondary)] transition-colors hover:border-[var(--color-brand)]/50 hover:text-[var(--color-brand)] disabled:opacity-50"
                  >
                    <span className="material-symbols-outlined text-[16px]">attach_file</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleParse()}
                    disabled={
                      busy ||
                      parseBusy ||
                      recorderRecording ||
                      (!task.trim() && attachments.length === 0)
                    }
                    title={t('computerUse.parse.hint')}
                    className="inline-flex h-8 shrink-0 items-center gap-1 rounded-lg border border-[var(--color-border)] px-2.5 text-[11px] font-medium text-[var(--color-text-primary)] transition-colors hover:border-[var(--color-brand)]/50 hover:text-[var(--color-brand)] disabled:opacity-50"
                  >
                    {parseBusy ? (
                      <span className="material-symbols-outlined animate-spin text-[14px]">
                        progress_activity
                      </span>
                    ) : (
                      <span className="material-symbols-outlined text-[14px]">
                        format_list_numbered
                      </span>
                    )}
                    {t('computerUse.parse.button')}
                  </button>
                  {busy ? (
                    <>
                      <button
                        type="button"
                        onClick={handleSend}
                        disabled={!task.trim() && attachments.length === 0}
                        className="flex h-8 min-w-0 flex-1 items-center justify-center gap-1.5 rounded-lg bg-[var(--color-brand)] px-3 text-[12px] font-semibold text-[var(--color-on-primary)] transition-opacity hover:opacity-90 disabled:opacity-50"
                      >
                        <span className="material-symbols-outlined text-[16px]">send</span>
                        {t('computerUse.sendSteer')}
                      </button>
                      <button
                        type="button"
                        onClick={stop}
                        className="flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-lg bg-red-500 px-3 text-[12px] font-semibold text-white transition-opacity hover:opacity-90"
                      >
                        <span className="material-symbols-outlined text-[16px]">stop</span>
                        {t('computerUse.stop')}
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      onClick={handleSend}
                      disabled={!task.trim() || !decisionReady || recorderRecording}
                      title={decisionReady ? undefined : decisionBanner}
                      className="flex h-8 min-w-0 flex-1 items-center justify-center gap-1.5 rounded-lg bg-[var(--color-brand)] px-3 text-[12px] font-semibold text-[var(--color-on-primary)] transition-opacity hover:opacity-90 disabled:opacity-50"
                    >
                      <span className="material-symbols-outlined text-[16px]">play_arrow</span>
                      {t('computerUse.run')}
                    </button>
                  )}
                </div>
                {pendingSteer && busy && (
                  <p className="flex items-start gap-1 text-[10px] leading-snug text-amber-600 dark:text-amber-400">
                    <span className="material-symbols-outlined text-[13px]">schedule_send</span>
                    {t('computerUse.steerPending')}
                  </p>
                )}
                {parseError && (
                  <p className="text-[10px] leading-snug text-red-500">{parseError}</p>
                )}
                <p className="flex items-start gap-1 text-[10px] leading-snug text-[var(--color-text-tertiary)]">
                  <span className="material-symbols-outlined text-[13px] text-amber-500">
                    warning
                  </span>
                  {t('computerUse.warning')}
                </p>
              </div>
            )}
          </div>
        </div>

        <div className="flex min-h-0 basis-3/5 flex-col">
          <div className="flex items-center gap-1.5 border-b border-[var(--color-border)] px-4 py-2 text-[12px] font-medium text-[var(--color-text-secondary)]">
            <span className="material-symbols-outlined text-[16px]">screenshot_monitor</span>
            {t('computerUse.screenshot')}
          </div>

          <div className="flex min-h-0 flex-1 items-center justify-center overflow-auto bg-[var(--color-surface-container)] p-4">
            {selectedStep && selectedStep.screenshotBase64 ? (
              <div className="relative inline-block max-h-full max-w-full">
                <img
                  src={`data:${selectedStep.screenshotMime ?? 'image/png'};base64,${selectedStep.screenshotBase64}`}
                  alt={t('computerUse.screenshot')}
                  decoding="async"
                  className="max-h-full max-w-full rounded-lg border border-[var(--color-border)] object-contain shadow-sm"
                />
                {selectedStep.targetBox && (
                  <div
                    className="pointer-events-none absolute rounded-sm border-2 border-[var(--color-brand)] bg-[var(--color-brand)]/10"
                    style={{
                      left: `${selectedStep.targetBox[0] / 10}%`,
                      top: `${selectedStep.targetBox[1] / 10}%`,
                      width: `${Math.max(0.4, (selectedStep.targetBox[2] - selectedStep.targetBox[0]) / 10)}%`,
                      height: `${Math.max(0.4, (selectedStep.targetBox[3] - selectedStep.targetBox[1]) / 10)}%`,
                    }}
                  />
                )}
                {selectedStep.targetXNorm !== undefined &&
                  selectedStep.targetYNorm !== undefined &&
                  selectedStep.toXNorm !== undefined &&
                  selectedStep.toYNorm !== undefined && (
                    <svg
                      className="pointer-events-none absolute inset-0 h-full w-full"
                      aria-hidden="true"
                    >
                      <line
                        x1={`${(selectedStep.targetXNorm / 1000) * 100}%`}
                        y1={`${(selectedStep.targetYNorm / 1000) * 100}%`}
                        x2={`${(selectedStep.toXNorm / 1000) * 100}%`}
                        y2={`${(selectedStep.toYNorm / 1000) * 100}%`}
                        stroke="var(--color-brand)"
                        strokeWidth={2}
                        strokeDasharray="5 4"
                      />
                    </svg>
                  )}
                {selectedStep.targetXNorm !== undefined &&
                  selectedStep.targetYNorm !== undefined && (
                    <div
                      className="pointer-events-none absolute -translate-x-1/2 -translate-y-1/2"
                      style={{
                        left: `${(selectedStep.targetXNorm / 1000) * 100}%`,
                        top: `${(selectedStep.targetYNorm / 1000) * 100}%`,
                      }}
                    >
                      <span className="block h-6 w-6 animate-ping rounded-full bg-[var(--color-brand)]/40" />
                      <span className="absolute left-1/2 top-1/2 h-3 w-3 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white bg-[var(--color-brand)] shadow" />
                    </div>
                  )}
                {selectedStep.toXNorm !== undefined &&
                  selectedStep.toYNorm !== undefined && (
                    <div
                      className="pointer-events-none absolute -translate-x-1/2 -translate-y-1/2"
                      style={{
                        left: `${(selectedStep.toXNorm / 1000) * 100}%`,
                        top: `${(selectedStep.toYNorm / 1000) * 100}%`,
                      }}
                    >
                      <span className="block h-3.5 w-3.5 rounded-sm border-2 border-white bg-amber-500 shadow" />
                    </div>
                  )}
              </div>
            ) : (
              <div className="text-center text-[12px] text-[var(--color-text-secondary)]">
                {t('computerUse.empty')}
              </div>
            )}
          </div>

          {steps.length > 0 && (
            <div className="flex shrink-0 items-center gap-3 border-t border-[var(--color-border)] px-4 py-2.5">
              <button
                type="button"
                onClick={() => selectStep(Math.max(0, (selectedStepIndex ?? steps.length - 1) - 1))}
                className="inline-flex h-7 w-7 items-center justify-center rounded-md border border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-brand)]/10"
              >
                <span className="material-symbols-outlined text-[18px]">chevron_left</span>
              </button>
              <input
                type="range"
                min={0}
                max={steps.length - 1}
                value={selectedStepIndex ?? steps.length - 1}
                onChange={(e) => selectStep(Number(e.target.value))}
                className="flex-1 accent-[var(--color-brand)]"
              />
              <button
                type="button"
                onClick={() =>
                  selectStep(Math.min(steps.length - 1, (selectedStepIndex ?? steps.length - 1) + 1))
                }
                className="inline-flex h-7 w-7 items-center justify-center rounded-md border border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-brand)]/10"
              >
                <span className="material-symbols-outlined text-[18px]">chevron_right</span>
              </button>
              <span className="w-16 text-right text-[11px] tabular-nums text-[var(--color-text-secondary)]">
                {(selectedStepIndex ?? steps.length - 1) + 1} / {steps.length}
              </span>
            </div>
          )}
        </div>
      </div>

      {showRecorder && <RecorderPanel onClose={() => setShowRecorder(false)} />}
      {showSkills && (
        <SkillLibrary
          onClose={() => setShowSkills(false)}
          onOpenDecisionSettings={() => setShowDecision(true)}
        />
      )}
      {showDecision && <DecisionSettingsDialog onClose={() => setShowDecision(false)} />}
    </div>
  )
}

export default ComputerUsePage
