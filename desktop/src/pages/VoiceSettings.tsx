// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation, type TranslationKey } from '../i18n'
import { Button } from '../components/shared/Button'
import { Input } from '../components/shared/Input'
import { SegmentedControl } from '../components/shared/SegmentedControl'
import {
  SettingsSection,
  SettingsSectionStatus,
  type SettingsSectionStatusValue,
} from '../components/settings/SettingsSection'
import {
  getVoiceSettings,
  testVoiceSettings,
  updateVoiceSettings,
  type VoiceInteractionMode,
  type VoiceSecretSummary,
  type VoiceSettings as VoiceSettingsPayload,
  type VoiceSettingsUpdate,
} from '../api/voiceSettings'
import { listAudioInputs } from '../lib/voiceCapture'
import { synthesizeSpeech } from '../lib/voiceSpeaker'
import { emitMinimalEvent, MINIMAL_EVENT_VOICE_SETTINGS_CHANGED } from '../lib/minimalMode'

type SecretDraft = { value: string; clear: boolean }

type SttDraft = {
  enabled: boolean
  provider: string
  language: string
  aliyun: {
    apiKey: SecretDraft
    apiUrl: string
    batchApiUrl: string
    workspaceId: string
    realtimeModel: string
    batchModel: string
    languageHints: string[]
    vocabularyId: string
    disfluencyRemoval: boolean
  }
  groq: { apiKey: SecretDraft; apiUrl: string; model: string }
  openai: {
    apiKey: SecretDraft
    model: string
    realtimeModel: string
    apiUrl: string
    realtimeUrl: string
  }
  deepgram: { apiKey: SecretDraft; model: string; language: string; apiUrl: string }
  assemblyai: { apiKey: SecretDraft }
  google: { apiKey: SecretDraft; languageCode: string }
  localWhisper: { url: string; bearerToken: SecretDraft; realtimeUrl: string; model: string }
}

type ControlDraft = {
  enabled: boolean
  interactionMode: VoiceInteractionMode
  autoSend: boolean
  confirmDelayMs: string
  idleTimeoutSecs: string
  sentenceSilenceMs: string
  soundCues: boolean
  announceCallUser: boolean
  announceFinished: boolean
  announceError: boolean
  inputDeviceId: string
}

type TtsDraft = {
  enabled: boolean
  provider: string
  apiKey: SecretDraft
  shareTranscriptionKey: boolean
  apiUrl: string
  workspaceId: string
  model: string
  voice: string
  format: string
  sampleRate: string
}

type AudioInput = { deviceId: string; label: string }

const ALIYUN_REALTIME_MODELS = [
  'paraformer-realtime-v2',
  'paraformer-realtime-8k-v2',
  'fun-asr-realtime',
]
const ALIYUN_BATCH_MODELS = ['qwen3-asr-flash']
const GROQ_MODELS = ['whisper-large-v3-turbo', 'whisper-large-v3']
const OPENAI_REALTIME_MODELS = ['gpt-4o-mini-transcribe', 'gpt-4o-transcribe', 'gpt-live-transcribe']
const OPENAI_BATCH_MODELS = ['gpt-4o-mini-transcribe', 'gpt-4o-transcribe', 'whisper-1']
const DEEPGRAM_MODELS = ['nova-3', 'nova-2', 'nova-3-medical']
const LOCAL_MODELS = ['whisper-1', 'large-v3', 'large-v3-turbo', 'medium', 'small', 'base']
const LANGUAGE_CODES = ['zh', 'en', 'ja', 'ko', 'de', 'fr', 'es', 'ru', 'pt', 'it']
const TTS_MODELS = ['cosyvoice-v2', 'cosyvoice-v1']
const TTS_FORMATS = ['mp3', 'wav', 'pcm']
const TTS_SAMPLE_RATES = ['8000', '16000', '22050', '24000', '44100', '48000']
const PREVIEW_TEXT = '你好，我是语音助手，随时听候你的指令。Hello, I am ready for your voice commands.'

const emptySecret = (): SecretDraft => ({ value: '', clear: false })

function sttDraftFrom(settings: VoiceSettingsPayload): SttDraft {
  const t = settings.transcription
  return {
    enabled: t.enabled,
    provider: t.provider,
    language: t.language ?? '',
    aliyun: {
      apiKey: emptySecret(),
      apiUrl: t.aliyun.apiUrl,
      batchApiUrl: t.aliyun.batchApiUrl,
      workspaceId: t.aliyun.workspaceId ?? '',
      realtimeModel: t.aliyun.realtimeModel,
      batchModel: t.aliyun.batchModel,
      languageHints: t.aliyun.languageHints,
      vocabularyId: t.aliyun.vocabularyId ?? '',
      disfluencyRemoval: t.aliyun.disfluencyRemoval,
    },
    groq: { apiKey: emptySecret(), apiUrl: t.groq.apiUrl, model: t.groq.model },
    openai: {
      apiKey: emptySecret(),
      model: t.openai.model,
      realtimeModel: t.openai.realtimeModel,
      apiUrl: t.openai.apiUrl,
      realtimeUrl: t.openai.realtimeUrl,
    },
    deepgram: {
      apiKey: emptySecret(),
      model: t.deepgram.model,
      language: t.deepgram.language ?? '',
      apiUrl: t.deepgram.apiUrl,
    },
    assemblyai: { apiKey: emptySecret() },
    google: { apiKey: emptySecret(), languageCode: t.google.languageCode },
    localWhisper: {
      url: t.localWhisper.url,
      bearerToken: emptySecret(),
      realtimeUrl: t.localWhisper.realtimeUrl ?? '',
      model: t.localWhisper.model ?? '',
    },
  }
}

function controlDraftFrom(settings: VoiceSettingsPayload): ControlDraft {
  const c = settings.control
  return {
    enabled: c.enabled,
    interactionMode: c.interactionMode === 'continuous' ? 'continuous' : 'push_to_talk',
    autoSend: c.autoSend,
    confirmDelayMs: String(c.confirmDelayMs),
    idleTimeoutSecs: String(c.idleTimeoutSecs),
    sentenceSilenceMs: String(c.sentenceSilenceMs),
    soundCues: c.soundCues,
    announceCallUser: c.announceCallUser,
    announceFinished: c.announceFinished,
    announceError: c.announceError,
    inputDeviceId: c.inputDeviceId ?? '',
  }
}

function ttsDraftFrom(settings: VoiceSettingsPayload): TtsDraft {
  const a = settings.tts.aliyun
  return {
    enabled: settings.tts.enabled,
    provider: settings.tts.provider,
    apiKey: emptySecret(),
    shareTranscriptionKey: false,
    apiUrl: a.apiUrl,
    workspaceId: a.workspaceId ?? '',
    model: a.model,
    voice: a.voice,
    format: a.format,
    sampleRate: String(a.sampleRate),
  }
}

function parseInt10(value: string, fallback: number): number {
  const parsed = Number.parseInt(value, 10)
  return Number.isFinite(parsed) ? parsed : fallback
}

function secretValue(draft: SecretDraft): string | null | undefined {
  if (draft.clear) return null
  const trimmed = draft.value.trim()
  return trimmed ? trimmed : undefined
}

function optional(value: string): string | null {
  const trimmed = value.trim()
  return trimmed ? trimmed : null
}

function sttUpdateFrom(draft: SttDraft): VoiceSettingsUpdate['transcription'] {
  const update: NonNullable<VoiceSettingsUpdate['transcription']> = {
    enabled: draft.enabled,
    provider: draft.provider,
    language: optional(draft.language),
  }
  switch (draft.provider) {
    case 'aliyun': {
      const a = draft.aliyun
      const key = secretValue(a.apiKey)
      update.aliyun = {
        apiUrl: a.apiUrl.trim(),
        batchApiUrl: a.batchApiUrl.trim(),
        workspaceId: optional(a.workspaceId),
        realtimeModel: a.realtimeModel.trim(),
        batchModel: a.batchModel.trim(),
        languageHints: a.languageHints,
        vocabularyId: optional(a.vocabularyId),
        disfluencyRemoval: a.disfluencyRemoval,
        ...(key !== undefined ? { apiKey: key } : {}),
      }
      break
    }
    case 'groq': {
      const key = secretValue(draft.groq.apiKey)
      update.groq = {
        apiUrl: optional(draft.groq.apiUrl),
        model: optional(draft.groq.model),
        ...(key !== undefined ? { apiKey: key } : {}),
      }
      break
    }
    case 'openai': {
      const key = secretValue(draft.openai.apiKey)
      update.openai = {
        model: optional(draft.openai.model),
        realtimeModel: optional(draft.openai.realtimeModel),
        apiUrl: optional(draft.openai.apiUrl),
        realtimeUrl: optional(draft.openai.realtimeUrl),
        ...(key !== undefined ? { apiKey: key } : {}),
      }
      break
    }
    case 'deepgram': {
      const key = secretValue(draft.deepgram.apiKey)
      update.deepgram = {
        model: optional(draft.deepgram.model),
        language: optional(draft.deepgram.language),
        apiUrl: optional(draft.deepgram.apiUrl),
        ...(key !== undefined ? { apiKey: key } : {}),
      }
      break
    }
    case 'assemblyai': {
      const key = secretValue(draft.assemblyai.apiKey)
      update.assemblyai = key !== undefined ? { apiKey: key } : {}
      break
    }
    case 'google': {
      const key = secretValue(draft.google.apiKey)
      update.google = {
        languageCode: optional(draft.google.languageCode),
        ...(key !== undefined ? { apiKey: key } : {}),
      }
      break
    }
    case 'local_whisper': {
      const token = secretValue(draft.localWhisper.bearerToken)
      update.localWhisper = {
        url: optional(draft.localWhisper.url),
        realtimeUrl: optional(draft.localWhisper.realtimeUrl),
        model: optional(draft.localWhisper.model),
        ...(token !== undefined ? { bearerToken: token } : {}),
      }
      break
    }
    default:
      break
  }
  return update
}

function controlUpdateFrom(draft: ControlDraft): VoiceSettingsUpdate['control'] {
  return {
    enabled: draft.enabled,
    interactionMode: draft.interactionMode,
    autoSend: draft.autoSend,
    confirmDelayMs: parseInt10(draft.confirmDelayMs, 1500),
    idleTimeoutSecs: parseInt10(draft.idleTimeoutSecs, 60),
    sentenceSilenceMs: parseInt10(draft.sentenceSilenceMs, 800),
    soundCues: draft.soundCues,
    announceCallUser: draft.announceCallUser,
    announceFinished: draft.announceFinished,
    announceError: draft.announceError,
    inputDeviceId: optional(draft.inputDeviceId),
  }
}

function ttsUpdateFrom(draft: TtsDraft): VoiceSettingsUpdate['tts'] {
  const key = secretValue(draft.apiKey)
  const aliyun: NonNullable<NonNullable<VoiceSettingsUpdate['tts']>['aliyun']> = {
    apiUrl: draft.apiUrl.trim(),
    workspaceId: optional(draft.workspaceId),
    model: draft.model.trim(),
    voice: draft.voice.trim(),
    format: draft.format.trim(),
    sampleRate: parseInt10(draft.sampleRate, 22050),
    ...(key !== undefined ? { apiKey: key } : {}),
  }
  if (draft.shareTranscriptionKey) aliyun.shareTranscriptionKey = true
  return {
    enabled: draft.enabled,
    provider: draft.provider,
    aliyun,
  }
}

function toErrorText(err: unknown, fallback: string) {
  return err instanceof Error && err.message ? err.message : fallback
}

const inputClass =
  'h-7 w-full rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 font-mono text-xs text-[var(--color-text-primary)] outline-none focus:border-[var(--color-border-focus)] disabled:opacity-50'

function ToggleRow({
  label,
  hint,
  checked,
  onChange,
  disabled,
}: {
  label: string
  hint?: string
  checked: boolean
  onChange: (next: boolean) => void
  disabled?: boolean
}) {
  return (
    <div className="flex items-center justify-between gap-3 rounded-lg border border-[var(--color-border)] px-3 py-2.5">
      <div className="min-w-0 flex-1">
        <div className="text-xs font-medium text-[var(--color-text-primary)]">{label}</div>
        {hint && <div className="mt-0.5 text-xs text-[var(--color-text-tertiary)]">{hint}</div>}
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        disabled={disabled}
        onClick={() => onChange(!checked)}
        className={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors disabled:opacity-50 ${
          checked ? 'bg-[var(--color-brand)]' : 'bg-[var(--color-surface-hover)]'
        }`}
      >
        <span
          className={`inline-block h-5 w-5 transform rounded-full bg-white shadow transition-transform ${
            checked ? 'translate-x-5' : 'translate-x-0.5'
          }`}
        />
      </button>
    </div>
  )
}

function FieldLabel({ text }: { text: string }) {
  return (
    <label className="mb-1 block text-xs font-medium text-[var(--color-text-secondary)]">
      {text}
    </label>
  )
}

function Hint({ text }: { text: string }) {
  return <p className="mt-1 text-[11px] text-[var(--color-text-tertiary)]">{text}</p>
}

function Select({
  value,
  onChange,
  children,
  disabled,
}: {
  value: string
  onChange: (value: string) => void
  children: React.ReactNode
  disabled?: boolean
}) {
  return (
    <select
      value={value}
      disabled={disabled}
      onChange={(e) => onChange(e.target.value)}
      className="h-7 w-full rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-2 text-xs text-[var(--color-text-primary)] outline-none focus:border-[var(--color-border-focus)] disabled:opacity-50"
    >
      {children}
    </select>
  )
}

function ModelInput({
  listId,
  value,
  options,
  onChange,
  placeholder,
}: {
  listId: string
  value: string
  options: string[]
  onChange: (value: string) => void
  placeholder?: string
}) {
  return (
    <>
      <input
        list={listId}
        value={value}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
        className={inputClass}
      />
      <datalist id={listId}>
        {options.map((m) => (
          <option key={m} value={m} />
        ))}
      </datalist>
    </>
  )
}

function KeyStatus({
  set,
  hint,
  fromEnv,
  t,
}: {
  set: boolean
  hint: string | null
  fromEnv: boolean
  t: ReturnType<typeof useTranslation>
}) {
  const text = set
    ? t('settings.voice.key.set', { hint: hint ?? '' })
    : fromEnv
      ? t('settings.voice.key.fromEnv')
      : t('settings.voice.key.missing')
  return (
    <span
      className={`text-[11px] ${
        set || fromEnv ? 'text-[var(--color-success)]' : 'text-[var(--color-warning)]'
      }`}
    >
      {text}
    </span>
  )
}

function SecretField({
  label,
  summary,
  draft,
  onChange,
  placeholder,
  hint,
  t,
  extra,
}: {
  label: string
  summary: VoiceSecretSummary
  draft: SecretDraft
  onChange: (next: SecretDraft) => void
  placeholder: string
  hint?: string
  t: ReturnType<typeof useTranslation>
  extra?: React.ReactNode
}) {
  return (
    <div>
      <div className="mb-1 flex items-center justify-between">
        <FieldLabel text={label} />
        <KeyStatus
          set={summary.apiKeySet}
          hint={summary.apiKeyHint}
          fromEnv={summary.apiKeyFromEnv}
          t={t}
        />
      </div>
      <div className="flex items-center gap-2">
        <Input
          size="sm"
          type="password"
          value={draft.value}
          disabled={draft.clear}
          onChange={(e) => onChange({ ...draft, value: e.target.value })}
          placeholder={summary.apiKeySet ? t('settings.voice.key.keepPlaceholder') : placeholder}
          className="flex-1"
        />
        {extra}
        {summary.apiKeySet && (
          <label className="flex shrink-0 items-center gap-1 text-xs text-[var(--color-text-secondary)]">
            <input
              type="checkbox"
              checked={draft.clear}
              onChange={(e) => onChange({ value: '', clear: e.target.checked })}
              className="h-3.5 w-3.5"
            />
            {t('settings.voice.key.clear')}
          </label>
        )}
      </div>
      {hint && <Hint text={hint} />}
    </div>
  )
}

function LanguageField({
  value,
  onChange,
  listId,
  label,
  hint,
}: {
  value: string
  onChange: (value: string) => void
  listId: string
  label: string
  hint: string
}) {
  return (
    <div>
      <FieldLabel text={label} />
      <ModelInput listId={listId} value={value} options={LANGUAGE_CODES} onChange={onChange} placeholder="auto" />
      <Hint text={hint} />
    </div>
  )
}

function ReadyBadge({ ready, label }: { ready: boolean; label: string }) {
  return (
    <span
      className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-medium ${
        ready
          ? 'border-[var(--color-success)]/30 bg-[var(--color-success)]/10 text-[var(--color-success)]'
          : 'border-[var(--color-border)] text-[var(--color-text-tertiary)]'
      }`}
    >
      <span className="material-symbols-outlined text-[12px]">
        {ready ? 'check_circle' : 'radio_button_unchecked'}
      </span>
      {label}
    </span>
  )
}

function EngineBadge({ streaming, t }: { streaming: boolean; t: ReturnType<typeof useTranslation> }) {
  return (
    <div
      className={`flex items-start gap-2 rounded-lg border px-3 py-2 text-[11px] ${
        streaming
          ? 'border-[var(--color-success)]/30 bg-[var(--color-success)]/5 text-[var(--color-text-secondary)]'
          : 'border-[var(--color-border)] bg-[var(--color-surface-container-low)] text-[var(--color-text-secondary)]'
      }`}
    >
      <span className="material-symbols-outlined mt-px text-[14px]">
        {streaming ? 'graphic_eq' : 'segment'}
      </span>
      <div className="min-w-0">
        <div className="font-medium text-[var(--color-text-primary)]">
          {streaming ? t('settings.voice.stt.engine.streaming') : t('settings.voice.stt.engine.chunked')}
        </div>
        <div className="mt-0.5">
          {streaming
            ? t('settings.voice.stt.engineHint.streaming')
            : t('settings.voice.stt.engineHint.chunked')}
        </div>
      </div>
    </div>
  )
}

export function VoiceSettings() {
  const t = useTranslation()
  const [settings, setSettings] = useState<VoiceSettingsPayload | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [stt, setStt] = useState<SttDraft | null>(null)
  const [control, setControl] = useState<ControlDraft | null>(null)
  const [tts, setTts] = useState<TtsDraft | null>(null)
  const [sttStatus, setSttStatus] = useState<SettingsSectionStatusValue>(null)
  const [controlStatus, setControlStatus] = useState<SettingsSectionStatusValue>(null)
  const [ttsStatus, setTtsStatus] = useState<SettingsSectionStatusValue>(null)
  const [savingStt, setSavingStt] = useState(false)
  const [savingControl, setSavingControl] = useState(false)
  const [savingTts, setSavingTts] = useState(false)
  const [testingStt, setTestingStt] = useState(false)
  const [testingTts, setTestingTts] = useState(false)
  const [previewing, setPreviewing] = useState(false)
  const [devices, setDevices] = useState<AudioInput[]>([])
  const [devicesLoading, setDevicesLoading] = useState(false)
  const previewAudioRef = useRef<HTMLAudioElement | null>(null)

  const applySettings = useCallback((next: VoiceSettingsPayload) => {
    setSettings(next)
    setStt(sttDraftFrom(next))
    setControl(controlDraftFrom(next))
    setTts(ttsDraftFrom(next))
  }, [])

  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const next = await getVoiceSettings()
        if (!cancelled) applySettings(next)
      } catch (err) {
        if (!cancelled) setLoadError(toErrorText(err, t('settings.voice.loadFailed')))
      }
    })()
    void listAudioInputs().then((list) => {
      if (!cancelled) setDevices(list)
    })
    return () => {
      cancelled = true
      const audio = previewAudioRef.current
      if (audio) {
        audio.pause()
        audio.src = ''
      }
    }
  }, [applySettings, t])

  const notifyChanged = () => {
    void emitMinimalEvent(MINIMAL_EVENT_VOICE_SETTINGS_CHANGED)
  }

  const refreshDevices = async () => {
    setDevicesLoading(true)
    try {
      if (navigator.mediaDevices?.getUserMedia) {
        const stream = await navigator.mediaDevices
          .getUserMedia({ audio: true })
          .catch(() => null)
        stream?.getTracks().forEach((track) => track.stop())
      }
      setDevices(await listAudioInputs())
    } finally {
      setDevicesLoading(false)
    }
  }

  const saveStt = async () => {
    if (!stt) return
    setSavingStt(true)
    setSttStatus(null)
    try {
      const next = await updateVoiceSettings({ transcription: sttUpdateFrom(stt) })
      applySettings(next)
      setSttStatus({ kind: 'ok', text: t('settings.voice.saved') })
      notifyChanged()
    } catch (err) {
      setSttStatus({ kind: 'error', text: toErrorText(err, t('settings.voice.saveFailed')) })
    } finally {
      setSavingStt(false)
    }
  }

  const testStt = async () => {
    if (!stt) return
    setTestingStt(true)
    setSttStatus(null)
    try {
      const result = await testVoiceSettings('asr', { transcription: sttUpdateFrom(stt) })
      if (result.ok) {
        setSttStatus({
          kind: 'ok',
          text: t('settings.voice.stt.testOk', { latency: String(result.latencyMs ?? 0) }),
        })
      } else {
        setSttStatus({
          kind: 'error',
          text: t('settings.voice.stt.testFailed', { error: result.error ?? '' }),
        })
      }
    } catch (err) {
      setSttStatus({
        kind: 'error',
        text: t('settings.voice.stt.testFailed', {
          error: toErrorText(err, t('settings.voice.requestFailed')),
        }),
      })
    } finally {
      setTestingStt(false)
    }
  }

  const saveControl = async () => {
    if (!control) return
    setSavingControl(true)
    setControlStatus(null)
    try {
      const next = await updateVoiceSettings({ control: controlUpdateFrom(control) })
      applySettings(next)
      setControlStatus({ kind: 'ok', text: t('settings.voice.saved') })
      notifyChanged()
    } catch (err) {
      setControlStatus({ kind: 'error', text: toErrorText(err, t('settings.voice.saveFailed')) })
    } finally {
      setSavingControl(false)
    }
  }

  const saveTts = async () => {
    if (!tts || !control) return
    setSavingTts(true)
    setTtsStatus(null)
    try {
      const next = await updateVoiceSettings({
        tts: ttsUpdateFrom(tts),
        control: {
          announceCallUser: control.announceCallUser,
          announceFinished: control.announceFinished,
          announceError: control.announceError,
        },
      })
      applySettings(next)
      setTtsStatus({ kind: 'ok', text: t('settings.voice.saved') })
      notifyChanged()
    } catch (err) {
      setTtsStatus({ kind: 'error', text: toErrorText(err, t('settings.voice.saveFailed')) })
    } finally {
      setSavingTts(false)
    }
  }

  const testTts = async () => {
    if (!tts || !stt) return
    setTestingTts(true)
    setTtsStatus(null)
    try {
      const result = await testVoiceSettings('tts', {
        tts: ttsUpdateFrom(tts),
        transcription: sttUpdateFrom(stt),
      })
      if (result.ok) {
        setTtsStatus({
          kind: 'ok',
          text: t('settings.voice.tts.testOk', {
            latency: String(result.latencyMs ?? 0),
            bytes: String(Math.round((result.bytes ?? 0) / 1024)),
          }),
        })
      } else {
        setTtsStatus({
          kind: 'error',
          text: t('settings.voice.tts.testFailed', { error: result.error ?? '' }),
        })
      }
    } catch (err) {
      setTtsStatus({
        kind: 'error',
        text: t('settings.voice.tts.testFailed', {
          error: toErrorText(err, t('settings.voice.requestFailed')),
        }),
      })
    } finally {
      setTestingTts(false)
    }
  }

  const previewTts = async () => {
    setPreviewing(true)
    setTtsStatus(null)
    try {
      const blob = await synthesizeSpeech(PREVIEW_TEXT)
      const url = URL.createObjectURL(blob)
      const previous = previewAudioRef.current
      if (previous) {
        previous.pause()
        previous.src = ''
      }
      const audio = new Audio(url)
      previewAudioRef.current = audio
      audio.onended = () => URL.revokeObjectURL(url)
      await audio.play()
    } catch (err) {
      setTtsStatus({
        kind: 'error',
        text: t('settings.voice.tts.previewFailed', {
          error: toErrorText(err, t('settings.voice.requestFailed')),
        }),
      })
    } finally {
      setPreviewing(false)
    }
  }

  const languageOptions = useMemo(
    () => settings?.capabilities.languageHints ?? [],
    [settings],
  )

  if (loadError) {
    return (
      <div className="rounded-xl border border-[color:rgba(239,68,68,0.25)] bg-[color:rgba(239,68,68,0.08)] px-3 py-2 text-xs text-[var(--color-error)]">
        {loadError}
      </div>
    )
  }

  if (!settings || !stt || !control || !tts) {
    return (
      <div className="flex h-40 items-center justify-center text-[var(--color-text-tertiary)]">
        <span className="material-symbols-outlined animate-spin text-[20px]">progress_activity</span>
      </div>
    )
  }

  const caps = settings.capabilities
  const saved = settings.transcription
  const ttsAliyun = tts.provider === 'aliyun'
  const draftStreaming =
    caps.streamingProviders.includes(stt.provider) ||
    (stt.provider === 'local_whisper' && stt.localWhisper.realtimeUrl.trim().length > 0)

  const MODES: Array<{ value: VoiceInteractionMode; label: string }> = [
    { value: 'push_to_talk', label: t('settings.voice.control.mode.pushToTalk') },
    { value: 'continuous', label: t('settings.voice.control.mode.continuous') },
  ]

  const patchStt = <K extends keyof SttDraft>(key: K, value: SttDraft[K]) =>
    setStt({ ...stt, [key]: value })

  const providerForm = (() => {
    switch (stt.provider) {
      case 'aliyun': {
        const a = stt.aliyun
        const set = (patch: Partial<SttDraft['aliyun']>) => patchStt('aliyun', { ...a, ...patch })
        return (
          <>
            <SecretField
              label={t('settings.voice.apiKey')}
              summary={saved.aliyun}
              draft={a.apiKey}
              onChange={(apiKey) => set({ apiKey })}
              placeholder="sk-..."
              hint={`${t('settings.voice.key.hintAliyun')} ${t('settings.voice.key.hint')}`}
              t={t}
            />
            <div className="grid grid-cols-2 gap-3">
              <div>
                <FieldLabel text={t('settings.voice.stt.realtimeModel')} />
                <ModelInput
                  listId="voice-aliyun-realtime-models"
                  value={a.realtimeModel}
                  options={ALIYUN_REALTIME_MODELS}
                  onChange={(realtimeModel) => set({ realtimeModel })}
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.stt.apiUrl')} />
                <Input
                  size="sm"
                  value={a.apiUrl}
                  onChange={(e) => set({ apiUrl: e.target.value })}
                  placeholder="wss://dashscope.aliyuncs.com/api-ws/v1/inference"
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.stt.batchModel')} />
                <ModelInput
                  listId="voice-aliyun-batch-models"
                  value={a.batchModel}
                  options={ALIYUN_BATCH_MODELS}
                  onChange={(batchModel) => set({ batchModel })}
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.stt.batchApiUrl')} />
                <Input
                  size="sm"
                  value={a.batchApiUrl}
                  onChange={(e) => set({ batchApiUrl: e.target.value })}
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.workspaceId')} />
                <Input
                  size="sm"
                  value={a.workspaceId}
                  onChange={(e) => set({ workspaceId: e.target.value })}
                  placeholder={t('settings.voice.optional')}
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.stt.vocabularyId')} />
                <Input
                  size="sm"
                  value={a.vocabularyId}
                  onChange={(e) => set({ vocabularyId: e.target.value })}
                  placeholder={t('settings.voice.optional')}
                />
              </div>
            </div>
            <div>
              <FieldLabel text={t('settings.voice.stt.languageHints')} />
              <div className="flex flex-wrap gap-1.5">
                {languageOptions.map((code) => {
                  const on = a.languageHints.includes(code)
                  return (
                    <button
                      key={code}
                      type="button"
                      onClick={() =>
                        set({
                          languageHints: on
                            ? a.languageHints.filter((c) => c !== code)
                            : [...a.languageHints, code],
                        })
                      }
                      className={`rounded-full border px-2.5 py-1 text-xs font-medium transition-all ${
                        on
                          ? 'border-[var(--color-brand)] bg-[var(--color-surface-container-high)] text-[var(--color-brand)]'
                          : 'border-[var(--color-border)] text-[var(--color-text-secondary)] hover:border-[var(--color-border-focus)]'
                      }`}
                    >
                      {t(`settings.voice.lang.${code}` as TranslationKey)}
                    </button>
                  )
                })}
              </div>
              <Hint text={t('settings.voice.stt.languageHintsHelp')} />
            </div>
            <ToggleRow
              label={t('settings.voice.stt.disfluency')}
              hint={t('settings.voice.stt.disfluencyHint')}
              checked={a.disfluencyRemoval}
              onChange={(disfluencyRemoval) => set({ disfluencyRemoval })}
            />
          </>
        )
      }
      case 'groq': {
        const g = stt.groq
        const set = (patch: Partial<SttDraft['groq']>) => patchStt('groq', { ...g, ...patch })
        return (
          <>
            <SecretField
              label={t('settings.voice.apiKey')}
              summary={saved.groq}
              draft={g.apiKey}
              onChange={(apiKey) => set({ apiKey })}
              placeholder="gsk_..."
              hint={`${t('settings.voice.key.hintGroq')} ${t('settings.voice.key.hint')}`}
              t={t}
            />
            <div className="grid grid-cols-2 gap-3">
              <div>
                <FieldLabel text={t('settings.voice.stt.model')} />
                <ModelInput
                  listId="voice-groq-models"
                  value={g.model}
                  options={GROQ_MODELS}
                  onChange={(model) => set({ model })}
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.stt.httpApiUrl')} />
                <Input size="sm" value={g.apiUrl} onChange={(e) => set({ apiUrl: e.target.value })} />
              </div>
            </div>
            <LanguageField
              listId="voice-language-codes"
              label={t('settings.voice.stt.language')}
              hint={t('settings.voice.stt.languageHint')}
              value={stt.language}
              onChange={(language) => patchStt('language', language)}
            />
          </>
        )
      }
      case 'openai': {
        const o = stt.openai
        const set = (patch: Partial<SttDraft['openai']>) => patchStt('openai', { ...o, ...patch })
        return (
          <>
            <SecretField
              label={t('settings.voice.apiKey')}
              summary={saved.openai}
              draft={o.apiKey}
              onChange={(apiKey) => set({ apiKey })}
              placeholder="sk-..."
              hint={t('settings.voice.key.hint')}
              t={t}
            />
            <div className="grid grid-cols-2 gap-3">
              <div>
                <FieldLabel text={t('settings.voice.stt.realtimeModel')} />
                <ModelInput
                  listId="voice-openai-realtime-models"
                  value={o.realtimeModel}
                  options={OPENAI_REALTIME_MODELS}
                  onChange={(realtimeModel) => set({ realtimeModel })}
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.stt.realtimeUrl')} />
                <Input
                  size="sm"
                  value={o.realtimeUrl}
                  onChange={(e) => set({ realtimeUrl: e.target.value })}
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.stt.batchModel')} />
                <ModelInput
                  listId="voice-openai-batch-models"
                  value={o.model}
                  options={OPENAI_BATCH_MODELS}
                  onChange={(model) => set({ model })}
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.stt.httpApiUrl')} />
                <Input size="sm" value={o.apiUrl} onChange={(e) => set({ apiUrl: e.target.value })} />
              </div>
            </div>
            <LanguageField
              listId="voice-language-codes"
              label={t('settings.voice.stt.language')}
              hint={t('settings.voice.stt.languageHint')}
              value={stt.language}
              onChange={(language) => patchStt('language', language)}
            />
          </>
        )
      }
      case 'deepgram': {
        const d = stt.deepgram
        const set = (patch: Partial<SttDraft['deepgram']>) => patchStt('deepgram', { ...d, ...patch })
        return (
          <>
            <SecretField
              label={t('settings.voice.apiKey')}
              summary={saved.deepgram}
              draft={d.apiKey}
              onChange={(apiKey) => set({ apiKey })}
              placeholder="dg_..."
              hint={t('settings.voice.key.hint')}
              t={t}
            />
            <div className="grid grid-cols-2 gap-3">
              <div>
                <FieldLabel text={t('settings.voice.stt.model')} />
                <ModelInput
                  listId="voice-deepgram-models"
                  value={d.model}
                  options={DEEPGRAM_MODELS}
                  onChange={(model) => set({ model })}
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.stt.httpApiUrl')} />
                <Input size="sm" value={d.apiUrl} onChange={(e) => set({ apiUrl: e.target.value })} />
              </div>
            </div>
            <LanguageField
              listId="voice-deepgram-language-codes"
              label={t('settings.voice.stt.language')}
              hint={t('settings.voice.stt.deepgramLanguageHint')}
              value={d.language}
              onChange={(language) => set({ language })}
            />
          </>
        )
      }
      case 'assemblyai': {
        const a = stt.assemblyai
        return (
          <>
            <SecretField
              label={t('settings.voice.apiKey')}
              summary={saved.assemblyai}
              draft={a.apiKey}
              onChange={(apiKey) => patchStt('assemblyai', { apiKey })}
              placeholder="..."
              hint={t('settings.voice.key.hint')}
              t={t}
            />
            <LanguageField
              listId="voice-language-codes"
              label={t('settings.voice.stt.language')}
              hint={t('settings.voice.stt.languageHint')}
              value={stt.language}
              onChange={(language) => patchStt('language', language)}
            />
          </>
        )
      }
      case 'google': {
        const g = stt.google
        const set = (patch: Partial<SttDraft['google']>) => patchStt('google', { ...g, ...patch })
        return (
          <>
            <SecretField
              label={t('settings.voice.apiKey')}
              summary={saved.google}
              draft={g.apiKey}
              onChange={(apiKey) => set({ apiKey })}
              placeholder="AIza..."
              hint={t('settings.voice.key.hint')}
              t={t}
            />
            <div>
              <FieldLabel text={t('settings.voice.stt.googleLanguage')} />
              <Input
                size="sm"
                value={g.languageCode}
                onChange={(e) => set({ languageCode: e.target.value })}
                placeholder="zh-CN"
              />
            </div>
          </>
        )
      }
      case 'local_whisper': {
        const l = stt.localWhisper
        const set = (patch: Partial<SttDraft['localWhisper']>) =>
          patchStt('localWhisper', { ...l, ...patch })
        const tokenSummary: VoiceSecretSummary = {
          apiKeySet: saved.localWhisper.bearerTokenSet,
          apiKeyHint: saved.localWhisper.bearerTokenHint,
          apiKeyFromEnv: false,
        }
        return (
          <>
            <div>
              <FieldLabel text={t('settings.voice.stt.localUrl')} />
              <Input
                size="sm"
                value={l.url}
                onChange={(e) => set({ url: e.target.value })}
                placeholder="http://127.0.0.1:8000/v1/audio/transcriptions"
              />
              <Hint text={t('settings.voice.stt.localUrlHint')} />
            </div>
            <div>
              <FieldLabel text={t('settings.voice.stt.realtimeUrl')} />
              <Input
                size="sm"
                value={l.realtimeUrl}
                onChange={(e) => set({ realtimeUrl: e.target.value })}
                placeholder="ws://127.0.0.1:8000/v1/realtime?intent=transcription"
              />
              <Hint text={t('settings.voice.stt.localRealtimeHint')} />
            </div>
            <div className="grid grid-cols-2 gap-3">
              <div>
                <FieldLabel text={t('settings.voice.stt.model')} />
                <ModelInput
                  listId="voice-local-models"
                  value={l.model}
                  options={LOCAL_MODELS}
                  onChange={(model) => set({ model })}
                  placeholder={t('settings.voice.optional')}
                />
              </div>
              <LanguageField
                listId="voice-language-codes"
                label={t('settings.voice.stt.language')}
                hint={t('settings.voice.stt.languageHint')}
                value={stt.language}
                onChange={(language) => patchStt('language', language)}
              />
            </div>
            <SecretField
              label={t('settings.voice.stt.bearerToken')}
              summary={tokenSummary}
              draft={l.bearerToken}
              onChange={(bearerToken) => set({ bearerToken })}
              placeholder={t('settings.voice.optional')}
              t={t}
            />
          </>
        )
      }
      default:
        return null
    }
  })()

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-2">
        <div className="mr-auto">
          <h2 className="text-base font-semibold text-[var(--color-text-primary)]">
            {t('settings.voice.title')}
          </h2>
          <p className="mt-0.5 text-xs text-[var(--color-text-tertiary)]">
            {t('settings.voice.description', { hotkey: caps.hotkey })}
          </p>
        </div>
        <ReadyBadge ready={caps.realtimeReady} label={t('settings.voice.ready.realtime')} />
        <ReadyBadge ready={caps.batchReady} label={t('settings.voice.ready.batch')} />
        <ReadyBadge ready={caps.ttsReady} label={t('settings.voice.ready.tts')} />
      </div>

      <SettingsSection
        title={t('settings.voice.stt.title')}
        description={t('settings.voice.stt.description')}
        footer={
          <>
            <SettingsSectionStatus status={sttStatus} />
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void testStt()}
              loading={testingStt}
              disabled={savingStt}
            >
              {t('settings.voice.testConnection')}
            </Button>
            <Button size="sm" onClick={() => void saveStt()} loading={savingStt} disabled={testingStt}>
              {t('common.save')}
            </Button>
          </>
        }
      >
        <div>
          <FieldLabel text={t('settings.voice.provider')} />
          <Select value={stt.provider} onChange={(provider) => patchStt('provider', provider)}>
            {saved.providers.map((p) => (
              <option key={p} value={p}>
                {t(`settings.voice.providerName.${p}` as TranslationKey)}
              </option>
            ))}
          </Select>
        </div>
        <EngineBadge streaming={draftStreaming} t={t} />
        {providerForm}
        <ToggleRow
          label={t('settings.voice.stt.enabled')}
          hint={t('settings.voice.stt.enabledHint')}
          checked={stt.enabled}
          onChange={(enabled) => patchStt('enabled', enabled)}
        />
      </SettingsSection>

      <SettingsSection
        title={t('settings.voice.control.title')}
        description={t('settings.voice.control.description')}
        footer={
          <>
            <SettingsSectionStatus status={controlStatus} />
            <Button size="sm" onClick={() => void saveControl()} loading={savingControl}>
              {t('common.save')}
            </Button>
          </>
        }
      >
        <ToggleRow
          label={t('settings.voice.control.enabled')}
          hint={t('settings.voice.control.enabledHint')}
          checked={control.enabled}
          onChange={(next) => setControl({ ...control, enabled: next })}
        />
        <div>
          <FieldLabel text={t('settings.voice.control.modeLabel')} />
          <SegmentedControl
            ariaLabel={t('settings.voice.control.modeLabel')}
            value={control.interactionMode}
            options={MODES}
            onChange={(value) => setControl({ ...control, interactionMode: value })}
          />
          <Hint
            text={
              control.interactionMode === 'continuous'
                ? t('settings.voice.control.mode.continuousHint', { hotkey: caps.hotkey })
                : t('settings.voice.control.mode.pushToTalkHint', { hotkey: caps.hotkey })
            }
          />
        </div>
        <div className="rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2 text-[11px] text-[var(--color-text-secondary)]">
          {t('settings.voice.control.commandsHint')}
        </div>
        <ToggleRow
          label={t('settings.voice.control.autoSend')}
          hint={t('settings.voice.control.autoSendHint')}
          checked={control.autoSend}
          onChange={(next) => setControl({ ...control, autoSend: next })}
        />
        <div className="grid grid-cols-2 gap-3">
          <div>
            <FieldLabel text={t('settings.voice.control.confirmDelay')} />
            <Input
              size="sm"
              type="number"
              min={0}
              max={10000}
              step={100}
              value={control.confirmDelayMs}
              disabled={!control.autoSend}
              onChange={(e) => setControl({ ...control, confirmDelayMs: e.target.value })}
            />
            <Hint text={t('settings.voice.control.confirmDelayHint')} />
          </div>
          <div>
            <FieldLabel text={t('settings.voice.control.idleTimeout')} />
            <Input
              size="sm"
              type="number"
              min={0}
              max={600}
              step={5}
              value={control.idleTimeoutSecs}
              onChange={(e) => setControl({ ...control, idleTimeoutSecs: e.target.value })}
            />
            <Hint text={t('settings.voice.control.idleTimeoutHint')} />
          </div>
          <div>
            <FieldLabel text={t('settings.voice.control.sentenceSilence')} />
            <Input
              size="sm"
              type="number"
              min={200}
              max={6000}
              step={100}
              value={control.sentenceSilenceMs}
              onChange={(e) => setControl({ ...control, sentenceSilenceMs: e.target.value })}
            />
            <Hint text={t('settings.voice.control.sentenceSilenceHint')} />
          </div>
          <div>
            <div className="mb-1 flex items-center justify-between">
              <FieldLabel text={t('settings.voice.control.inputDevice')} />
              <button
                type="button"
                onClick={() => void refreshDevices()}
                disabled={devicesLoading}
                className="inline-flex items-center gap-1 text-[11px] text-[var(--color-brand)] hover:underline disabled:opacity-50"
              >
                <span className={`material-symbols-outlined text-[13px] ${devicesLoading ? 'animate-spin' : ''}`}>
                  refresh
                </span>
                {t('settings.voice.control.refreshDevices')}
              </button>
            </div>
            <Select
              value={control.inputDeviceId}
              onChange={(v) => setControl({ ...control, inputDeviceId: v })}
            >
              <option value="">{t('settings.voice.control.defaultDevice')}</option>
              {devices.map((d) => (
                <option key={d.deviceId} value={d.deviceId}>
                  {d.label}
                </option>
              ))}
              {control.inputDeviceId &&
                !devices.some((d) => d.deviceId === control.inputDeviceId) && (
                  <option value={control.inputDeviceId}>
                    {t('settings.voice.control.unknownDevice')}
                  </option>
                )}
            </Select>
          </div>
        </div>
        <ToggleRow
          label={t('settings.voice.control.soundCues')}
          hint={t('settings.voice.control.soundCuesHint')}
          checked={control.soundCues}
          onChange={(next) => setControl({ ...control, soundCues: next })}
        />
      </SettingsSection>

      <SettingsSection
        title={t('settings.voice.tts.title')}
        description={t('settings.voice.tts.description')}
        footer={
          <>
            <SettingsSectionStatus status={ttsStatus} />
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void previewTts()}
              loading={previewing}
              disabled={!caps.ttsReady || savingTts}
              title={t('settings.voice.tts.previewHint')}
            >
              <span className="material-symbols-outlined text-[14px]">volume_up</span>
              {t('settings.voice.tts.preview')}
            </Button>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void testTts()}
              loading={testingTts}
              disabled={savingTts}
            >
              {t('settings.voice.testConnection')}
            </Button>
            <Button size="sm" onClick={() => void saveTts()} loading={savingTts} disabled={testingTts}>
              {t('common.save')}
            </Button>
          </>
        }
      >
        <ToggleRow
          label={t('settings.voice.tts.enabled')}
          hint={t('settings.voice.tts.enabledHint')}
          checked={tts.enabled}
          onChange={(next) => setTts({ ...tts, enabled: next })}
        />
        <div className="grid grid-cols-2 gap-3">
          <div>
            <FieldLabel text={t('settings.voice.provider')} />
            <Select value={tts.provider} onChange={(v) => setTts({ ...tts, provider: v })}>
              {settings.tts.providers.map((p) => (
                <option key={p} value={p}>
                  {t(`settings.voice.providerName.${p}` as TranslationKey)}
                </option>
              ))}
            </Select>
          </div>
          <div>
            <FieldLabel text={t('settings.voice.tts.model')} />
            <input
              list="voice-tts-models"
              value={tts.model}
              disabled={!ttsAliyun}
              onChange={(e) => setTts({ ...tts, model: e.target.value })}
              className={inputClass}
            />
            <datalist id="voice-tts-models">
              {TTS_MODELS.map((m) => (
                <option key={m} value={m} />
              ))}
            </datalist>
          </div>
        </div>
        {!ttsAliyun && (
          <div className="rounded-lg border border-dashed border-[var(--color-border)] px-3 py-2 text-xs text-[var(--color-text-tertiary)]">
            {t('settings.voice.tts.otherProviderHint')}
          </div>
        )}
        {ttsAliyun && (
          <>
            <SecretField
              label={t('settings.voice.apiKey')}
              summary={settings.tts.aliyun}
              draft={tts.apiKey}
              onChange={(apiKey) => setTts({ ...tts, apiKey, shareTranscriptionKey: false })}
              placeholder="sk-..."
              hint={t('settings.voice.key.hintAliyun')}
              t={t}
              extra={
                <label className="flex shrink-0 items-center gap-1 text-xs text-[var(--color-text-secondary)]">
                  <input
                    type="checkbox"
                    checked={tts.shareTranscriptionKey}
                    disabled={!settings.transcription.aliyun.apiKeySet}
                    onChange={(e) =>
                      setTts({
                        ...tts,
                        shareTranscriptionKey: e.target.checked,
                        apiKey: emptySecret(),
                      })
                    }
                    className="h-3.5 w-3.5"
                  />
                  {t('settings.voice.tts.shareKey')}
                </label>
              }
            />
            <div className="grid grid-cols-2 gap-3">
              <div>
                <FieldLabel text={t('settings.voice.tts.voice')} />
                <input
                  list="voice-tts-voices"
                  value={tts.voice}
                  onChange={(e) => setTts({ ...tts, voice: e.target.value })}
                  className={inputClass}
                />
                <datalist id="voice-tts-voices">
                  {settings.tts.aliyun.voices.map((v) => (
                    <option key={v} value={v} />
                  ))}
                </datalist>
              </div>
              <div>
                <FieldLabel text={t('settings.voice.tts.apiUrl')} />
                <Input
                  size="sm"
                  value={tts.apiUrl}
                  onChange={(e) => setTts({ ...tts, apiUrl: e.target.value })}
                />
              </div>
              <div>
                <FieldLabel text={t('settings.voice.tts.format')} />
                <Select value={tts.format} onChange={(v) => setTts({ ...tts, format: v })}>
                  {TTS_FORMATS.map((f) => (
                    <option key={f} value={f}>
                      {f}
                    </option>
                  ))}
                </Select>
              </div>
              <div>
                <FieldLabel text={t('settings.voice.tts.sampleRate')} />
                <Select value={tts.sampleRate} onChange={(v) => setTts({ ...tts, sampleRate: v })}>
                  {TTS_SAMPLE_RATES.map((r) => (
                    <option key={r} value={r}>
                      {r} Hz
                    </option>
                  ))}
                </Select>
              </div>
              <div>
                <FieldLabel text={t('settings.voice.workspaceId')} />
                <Input
                  size="sm"
                  value={tts.workspaceId}
                  onChange={(e) => setTts({ ...tts, workspaceId: e.target.value })}
                  placeholder={t('settings.voice.optional')}
                />
              </div>
            </div>
          </>
        )}
        <div className="space-y-2">
          <div className="text-xs font-medium text-[var(--color-text-primary)]">
            {t('settings.voice.tts.announceTitle')}
          </div>
          <ToggleRow
            label={t('settings.voice.tts.announceCallUser')}
            hint={t('settings.voice.tts.announceCallUserHint')}
            checked={control.announceCallUser}
            onChange={(next) => setControl({ ...control, announceCallUser: next })}
          />
          <ToggleRow
            label={t('settings.voice.tts.announceFinished')}
            checked={control.announceFinished}
            onChange={(next) => setControl({ ...control, announceFinished: next })}
          />
          <ToggleRow
            label={t('settings.voice.tts.announceError')}
            checked={control.announceError}
            onChange={(next) => setControl({ ...control, announceError: next })}
          />
        </div>
      </SettingsSection>
    </div>
  )
}
