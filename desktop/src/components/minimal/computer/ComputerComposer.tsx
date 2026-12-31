// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useRef, useState } from 'react'
import { useTranslation } from '../../../i18n'
import { useComputerUseStore } from '../../../stores/computerUseStore'
import { useMinimalComputerStore, isComputerBusy } from '../../../stores/minimalComputerStore'
import { useMinimalRecorderStore } from '../../../stores/minimalRecorderStore'
import { useVoiceControlStore } from '../../../stores/voiceControlStore'
import { parseComputerTask, type ParsedTask } from '../../../api/computer'
import { parsedDetail, parsedKindKey } from '../../../lib/computerTask'
import { computerErrorText } from '../../../lib/computerMessages'
import {
  clipboardImageFiles,
  fileToAttachment,
  toComputerAttachments,
  type LocalAttachment,
} from '../../../lib/computerAttachments'
import {
  MINIMAL_EVENT_COMPUTER_REPLY,
  MINIMAL_EVENT_COMPUTER_START,
  MINIMAL_EVENT_COMPUTER_STEER,
  MINIMAL_EVENT_COMPUTER_STOP,
  MINIMAL_EVENT_VOICE_CONTROL,
  requestMainSettings,
  type MinimalVoiceControl,
} from '../../../lib/minimalMode'

type ComputerComposerProps = {
  onHeightChange: (height: number) => void
  onSubmitted: () => void
}

async function emitEvent(name: string, payload?: unknown): Promise<void> {
  try {
    const { emit } = await import('@tauri-apps/api/event')
    await emit(name, payload)
  } catch (err) {
    console.warn(`[minimal] emit ${name} failed`, err)
  }
}

export function ComputerComposer({ onHeightChange, onSubmitted }: ComputerComposerProps) {
  const t = useTranslation()
  const wrapRef = useRef<HTMLDivElement>(null)

  const decision = useComputerUseStore((s) => s.decision)
  const decisionLoading = useComputerUseStore((s) => s.decisionLoading)
  const loadDecision = useComputerUseStore((s) => s.loadDecision)
  const decisionReady = Boolean(decision?.available)

  const status = useMinimalComputerStore((s) => s.status)
  const statusMessage = useMinimalComputerStore((s) => s.statusMessage)
  const pendingSteer = useMinimalComputerStore((s) => s.pendingSteer)
  const recorderStatus = useMinimalRecorderStore((s) => s.status)
  const computerBusy = isComputerBusy(status)
  const recording = recorderStatus === 'recording'
  const replyMode = status === 'call_user'

  const voiceEnabled = useVoiceControlStore((s) => s.enabled)
  const voiceAvailable = useVoiceControlStore((s) => s.available)
  const voicePhase = useVoiceControlStore((s) => s.phase)
  const voicePartial = useVoiceControlStore((s) => s.partialText)
  const voicePending = useVoiceControlStore((s) => s.pendingText)
  const voiceRecognizing = useVoiceControlStore((s) => s.recognizing)
  const voiceCountdownMs = useVoiceControlStore((s) => s.countdownMs)
  const voiceError = useVoiceControlStore((s) => s.error)
  const voiceListening = voicePhase === 'listening' || voicePhase === 'connecting'
  const voiceFinalizing = voicePhase === 'finalizing'

  const [task, setTask] = useState('')
  const [attachments, setAttachments] = useState<LocalAttachment[]>([])
  const [preview, setPreview] = useState<ParsedTask | null>(null)
  const [previewBusy, setPreviewBusy] = useState(false)
  const [previewError, setPreviewError] = useState<string | null>(null)
  const previewSeqRef = useRef(0)

  useEffect(() => {
    previewSeqRef.current += 1
    setPreview(null)
    setPreviewError(null)
    setPreviewBusy(false)
  }, [task, attachments])

  const voiceControl = (action: MinimalVoiceControl['action']) => {
    const payload: MinimalVoiceControl = { action }
    void emitEvent(MINIMAL_EVENT_VOICE_CONTROL, payload)
  }

  const handleMicClick = () => {
    if (!voiceAvailable) {
      void requestMainSettings('voice')
      return
    }
    voiceControl('toggle')
  }

  useEffect(() => {
    void loadDecision()
  }, [loadDecision])

  useEffect(() => {
    const el = wrapRef.current
    if (!el) return
    const report = () => {
      const h = Math.round(el.getBoundingClientRect().height)
      if (h > 0) onHeightChange(h)
    }
    report()
    const ro = new ResizeObserver(report)
    ro.observe(el)
    return () => ro.disconnect()
  }, [onHeightChange])

  const hasContent = task.trim().length > 0 || attachments.length > 0
  const canSubmit = replyMode
    ? task.trim().length > 0
    : computerBusy
      ? hasContent && !recording
      : task.trim().length > 0 && decisionReady && !recording

  const addFiles = async (files: File[]) => {
    for (const file of files) {
      const attachment = await fileToAttachment(file)
      if (attachment) setAttachments((prev) => [...prev, attachment])
    }
  }

  const handlePaste = (event: React.ClipboardEvent) => {
    const files = clipboardImageFiles(event)
    if (files.length === 0) return
    event.preventDefault()
    void addFiles(files)
  }

  const submit = () => {
    const text = task.trim()
    if (replyMode) {
      if (!text) return
      void emitEvent(MINIMAL_EVENT_COMPUTER_REPLY, { text })
    } else if (computerBusy) {
      if (!hasContent || recording) return
      void emitEvent(MINIMAL_EVENT_COMPUTER_STEER, {
        text,
        ...(attachments.length > 0
          ? { attachments: toComputerAttachments(attachments) }
          : {}),
      })
    } else {
      if (!text || !decisionReady || recording) return
      void emitEvent(MINIMAL_EVENT_COMPUTER_START, {
        task: text,
        ...(attachments.length > 0
          ? { attachments: toComputerAttachments(attachments) }
          : {}),
      })
    }
    setTask('')
    setAttachments([])
    onSubmitted()
  }

  const quickReply = (text: string) => {
    void emitEvent(MINIMAL_EVENT_COMPUTER_REPLY, { text })
    setTask('')
    onSubmitted()
  }

  const togglePreview = async () => {
    if (preview) {
      setPreview(null)
      return
    }
    const text = task.trim()
    if (!text && attachments.length === 0) return
    const seq = ++previewSeqRef.current
    setPreviewBusy(true)
    setPreviewError(null)
    try {
      const result = await parseComputerTask(text, toComputerAttachments(attachments))
      if (seq === previewSeqRef.current) setPreview(result)
    } catch (err) {
      if (seq === previewSeqRef.current) {
        setPreviewError(computerErrorText(err, 'computerUse.msg.unknownError'))
      }
    } finally {
      if (seq === previewSeqRef.current) setPreviewBusy(false)
    }
  }

  const openDecisionSettings = () => {
    if (decisionLoading) return
    void loadDecision().then((next) => {
      if (!next?.available) void requestMainSettings('decision')
    })
  }

  const stop = () => {
    void emitEvent(MINIMAL_EVENT_COMPUTER_STOP)
  }

  const onKeyDown = (event: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing && event.keyCode !== 229 && !event.repeat) {
      event.preventDefault()
      submit()
    }
  }

  return (
    <div
      ref={wrapRef}
      className="flex flex-col gap-2 overflow-hidden rounded-2xl border border-white/50 bg-[var(--color-surface)]/95 p-2.5 shadow-[0_10px_40px_rgba(30,58,95,0.28)] backdrop-blur-md"
      data-minimal-computer-composer
    >
      {replyMode && (
        <div className="flex flex-col gap-1.5 rounded-lg border border-amber-500/40 bg-amber-500/10 px-2 py-1.5">
          <div className="flex items-start gap-1 text-[10.5px] leading-snug text-amber-800 dark:text-amber-300">
            <span className="material-symbols-outlined mt-px text-[13px]">support_agent</span>
            <span className="min-w-0 break-words">
              {statusMessage || t('computerUse.status.callUser')}
            </span>
          </div>
          <div className="flex gap-1">
            <button
              type="button"
              onClick={() => quickReply('retry')}
              className="inline-flex items-center gap-1 rounded-md border border-amber-500/50 bg-[var(--color-surface)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--color-text-primary)] transition-colors hover:border-[var(--color-brand)]/60 hover:text-[var(--color-brand)]"
            >
              <span className="material-symbols-outlined text-[12px]">refresh</span>
              {t('computerUse.reply.retry')}
            </button>
            <button
              type="button"
              onClick={() => quickReply('skip')}
              className="inline-flex items-center gap-1 rounded-md border border-amber-500/50 bg-[var(--color-surface)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--color-text-primary)] transition-colors hover:border-[var(--color-brand)]/60 hover:text-[var(--color-brand)]"
            >
              <span className="material-symbols-outlined text-[12px]">skip_next</span>
              {t('computerUse.reply.skip')}
            </button>
          </div>
        </div>
      )}
      {attachments.length > 0 && (
        <div className="flex flex-wrap gap-1">
          {attachments.map((a) => (
            <span
              key={a.id}
              className="inline-flex max-w-[140px] items-center gap-1 rounded-md border border-[var(--color-border)] bg-[var(--color-background)] px-1.5 py-0.5 text-[9.5px] text-[var(--color-text-secondary)]"
            >
              <span className="material-symbols-outlined text-[11px]">
                {a.dataBase64 ? 'image' : 'description'}
              </span>
              <span className="truncate">{a.name}</span>
              <button
                type="button"
                onClick={() => setAttachments((prev) => prev.filter((x) => x.id !== a.id))}
                className="inline-flex items-center justify-center text-[var(--color-text-tertiary)] hover:text-red-500"
                aria-label={t('common.delete')}
              >
                <span className="material-symbols-outlined text-[11px]">close</span>
              </button>
            </span>
          ))}
        </div>
      )}
      <textarea
        value={task}
        onChange={(e) => setTask(e.target.value)}
        onKeyDown={onKeyDown}
        onPaste={handlePaste}
        rows={2}
        disabled={recording}
        placeholder={
          replyMode
            ? t('minimal.computer.reply')
            : computerBusy
              ? t('minimal.computer.steerPlaceholder')
              : t('minimal.computer.taskPlaceholder')
        }
        className="max-h-[144px] min-h-[64px] w-full resize-none rounded-xl border border-[var(--color-border)] bg-[var(--color-background)] px-3 py-2 text-[12px] text-[var(--color-text-primary)] outline-none placeholder:text-[var(--color-text-tertiary)] disabled:opacity-60"
      />

      {pendingSteer && computerBusy && !replyMode && (
        <div className="flex items-center gap-1 text-[9.5px] text-amber-600 dark:text-amber-400">
          <span className="material-symbols-outlined text-[11px]">schedule_send</span>
          <span className="truncate">{t('minimal.computer.steerPending')}</span>
        </div>
      )}

      {voiceEnabled && (voiceListening || voiceFinalizing || voicePhase === 'pending') && (
        <div className="flex items-center gap-1.5 rounded-lg border border-sky-300/50 bg-sky-50/70 px-2 py-1 text-[10px] text-sky-900 dark:border-sky-500/30 dark:bg-sky-950/40 dark:text-sky-100">
          <span
            className={`material-symbols-outlined text-[12px] ${
              voiceListening ? 'animate-pulse' : ''
            }`}
          >
            {voicePhase === 'pending' ? 'schedule_send' : voiceFinalizing ? 'hourglass_top' : 'graphic_eq'}
          </span>
          <span className="min-w-0 flex-1 truncate">
            {voicePhase === 'pending' || (voicePending && !voicePartial)
              ? `${
                  voiceCountdownMs > 0
                    ? t('minimal.computer.voice.sendingIn', {
                        seconds: (voiceCountdownMs / 1000).toFixed(1),
                      })
                    : t('minimal.computer.voice.pendingConfirm')
                } · ${voicePending}`
              : voicePartial ||
                (voiceRecognizing
                  ? t('minimal.computer.voice.recognizing')
                  : voiceFinalizing
                    ? t('minimal.computer.voice.finalizing')
                    : voicePhase === 'connecting'
                      ? t('minimal.computer.voice.connecting')
                      : t('minimal.computer.voice.listening'))}
          </span>
          {voicePending && (
            <>
              <button
                type="button"
                onClick={() => voiceControl('send-pending')}
                className="inline-flex shrink-0 items-center rounded-md bg-[#22a06b] px-1.5 py-0.5 text-[9.5px] font-medium text-white"
              >
                {t('minimal.computer.voice.sendNow')}
              </button>
              <button
                type="button"
                onClick={() => voiceControl('cancel-pending')}
                className="inline-flex shrink-0 items-center rounded-md border border-[#e5484d]/50 px-1.5 py-0.5 text-[9.5px] font-medium text-[#e5484d]"
              >
                {t('minimal.computer.voice.cancel')}
              </button>
            </>
          )}
        </div>
      )}

      {voiceEnabled && voiceError && !voiceListening && !voiceFinalizing && voicePhase !== 'pending' && (
        <div className="flex items-center gap-1 text-[9.5px] text-[#e5484d]">
          <span className="material-symbols-outlined text-[11px]">mic_off</span>
          <span className="truncate">{voiceError}</span>
        </div>
      )}

      {preview && !replyMode && !computerBusy && (
        <div className="max-h-[120px] overflow-y-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-background)] px-2 py-1.5">
          {preview.steps.length === 0 ? (
            <p className="text-[10.5px] leading-snug text-[var(--color-text-tertiary)]">
              {t('computerUse.parse.empty')}
            </p>
          ) : (
            <ol className="flex flex-col gap-0.5">
              {preview.steps.map((item, i) => (
                <li key={`${i}-${item.raw}`} className="flex items-start gap-1 text-[10.5px]">
                  <span className="w-3 shrink-0 text-right tabular-nums text-[var(--color-text-tertiary)]">
                    {i + 1}
                  </span>
                  <span
                    className={`shrink-0 rounded px-1 py-px text-[9.5px] font-medium ${
                      item.action.kind === 'goal'
                        ? 'bg-amber-500/15 text-amber-700 dark:text-amber-400'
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
          {preview.steps.some((item) => item.action.kind === 'goal') && (
            <p className="mt-1 text-[9.5px] leading-snug text-[var(--color-text-tertiary)]">
              {t('computerUse.parse.goalHint')}
            </p>
          )}
        </div>
      )}

      {previewError && !replyMode && !computerBusy && (
        <div className="truncate text-[9.5px] text-[#e5484d]" title={previewError}>
          {previewError}
        </div>
      )}

      <div className="flex flex-wrap items-center gap-2">
        {!replyMode && !computerBusy && (
          <button
            type="button"
            onClick={openDecisionSettings}
            title={
              decisionReady
                ? `${decision?.settings.endpoint ?? ''}${decision?.settings.path ?? ''}`
                : t('computerUse.decision.requiredBanner')
            }
            className={`inline-flex min-w-0 flex-1 items-center gap-1 rounded-lg border px-2 py-1 text-[11px] ${
              decisionReady
                ? 'border-emerald-500/40 text-emerald-700 dark:text-emerald-400'
                : 'border-amber-500/50 text-amber-700 dark:text-amber-400'
            }`}
          >
            <span
              className={`material-symbols-outlined text-[13px] ${decisionLoading ? 'animate-spin' : ''}`}
            >
              {decisionLoading ? 'progress_activity' : decisionReady ? 'bolt' : 'power_off'}
            </span>
            <span className="truncate">
              {decisionReady
                ? decision?.health?.model || t('computerUse.decision.connected')
                : t('computerUse.decision.disconnected')}
            </span>
          </button>
        )}
        {!replyMode && !computerBusy && (
          <button
            type="button"
            onClick={() => void togglePreview()}
            disabled={previewBusy || recording || (!task.trim() && attachments.length === 0)}
            aria-pressed={Boolean(preview)}
            aria-label={t('computerUse.parse.button')}
            title={t('computerUse.parse.hint')}
            className={`inline-flex h-[30px] w-[30px] shrink-0 items-center justify-center rounded-lg border transition-colors disabled:opacity-50 ${
              preview
                ? 'border-[var(--color-brand)] bg-[var(--color-brand)]/10 text-[var(--color-brand)]'
                : 'border-[var(--color-border)] bg-[var(--color-background)] text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]'
            }`}
          >
            <span
              className={`material-symbols-outlined text-[16px] ${previewBusy ? 'animate-spin' : ''}`}
            >
              {previewBusy ? 'progress_activity' : 'format_list_numbered'}
            </span>
          </button>
        )}
        {(replyMode || computerBusy) && (
          <div className="flex min-w-0 flex-1 items-center">
            <button
              type="button"
              onClick={stop}
              className="inline-flex shrink-0 items-center gap-1 rounded-lg border border-[#e5484d]/40 px-3 py-1.5 text-[12px] font-medium text-[#e5484d] transition-colors hover:bg-[#e5484d]/10"
            >
              <span className="material-symbols-outlined text-[15px]">stop</span>
              {t('minimal.computer.stop')}
            </button>
          </div>
        )}

        {voiceEnabled && (
          <button
            type="button"
            onClick={handleMicClick}
            disabled={recording}
            aria-pressed={voiceListening}
            aria-label={
              !voiceAvailable
                ? t('minimal.computer.voice.setup')
                : voiceListening
                  ? t('minimal.computer.voice.stopListening')
                  : t('minimal.computer.voice.micHint')
            }
            title={
              !voiceAvailable
                ? t('minimal.computer.voice.setup')
                : voiceListening
                  ? t('minimal.computer.voice.stopListening')
                  : t('minimal.computer.voice.micHint')
            }
            className={`inline-flex h-[30px] w-[30px] shrink-0 items-center justify-center rounded-lg border transition-colors disabled:opacity-50 ${
              voiceListening
                ? 'border-sky-500 bg-sky-500 text-white shadow-[0_0_0_3px_rgba(14,165,233,0.25)]'
                : voiceFinalizing
                  ? 'border-violet-400/60 bg-violet-100 text-violet-700 dark:bg-violet-900/40 dark:text-violet-200'
                  : voiceAvailable
                    ? 'border-[var(--color-border)] bg-[var(--color-background)] text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]'
                    : 'border-dashed border-[var(--color-border)] bg-[var(--color-background)] text-[var(--color-text-tertiary)]'
            }`}
          >
            <span className="material-symbols-outlined text-[16px]">
              {voiceAvailable ? (voiceListening ? 'graphic_eq' : 'mic') : 'mic_off'}
            </span>
          </button>
        )}

        <button
          type="button"
          onClick={submit}
          disabled={!canSubmit}
          className="inline-flex shrink-0 items-center gap-1 rounded-lg bg-[var(--color-brand)] px-3 py-1.5 text-[12px] font-medium text-[var(--color-on-primary)] transition-opacity hover:opacity-90 disabled:opacity-50"
        >
          <span className="material-symbols-outlined text-[15px]">
            {replyMode || computerBusy ? 'send' : 'play_arrow'}
          </span>
          {replyMode || computerBusy
            ? t('minimal.computer.send')
            : t('minimal.computer.start')}
        </button>
      </div>
    </div>
  )
}
