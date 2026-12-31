// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import {
  getVoiceSettings,
  updateVoiceSettings,
  type VoiceEngine,
  type VoiceInteractionMode,
  type VoiceSettings,
} from '../api/voiceSettings'
import { computerText } from '../lib/computerMessages'
import {
  emitMinimalEvent,
  MINIMAL_EVENT_COMPUTER_REPLY,
  MINIMAL_EVENT_COMPUTER_START,
  MINIMAL_EVENT_COMPUTER_STEER,
  MINIMAL_EVENT_COMPUTER_STOP,
  MINIMAL_EVENT_VOICE_SETTINGS_CHANGED,
  MINIMAL_EVENT_VOICE_STATE,
  type MinimalComputerReply,
  type MinimalComputerStart,
  type MinimalComputerSteer,
  type MinimalVoiceControl,
  type MinimalVoicePhase,
  type MinimalVoiceState,
} from '../lib/minimalMode'
import { VoiceCapture, VoiceCaptureError } from '../lib/voiceCapture'
import { playVoiceCue, type VoiceCue } from '../lib/voiceCues'
import {
  classifyVoiceIntent,
  mergeSpokenSentences,
  normalizeSpokenText,
} from '../lib/voiceIntents'
import { VoiceSession, type VoiceSessionEvent } from '../lib/voiceSession'
import { VoiceSpeaker } from '../lib/voiceSpeaker'
import { isComputerBusy, useMinimalComputerStore } from './minimalComputerStore'

const COUNTDOWN_TICK_MS = 100
const FINALIZE_GUARD_MS = 12_000
const MAX_CONTINUOUS_RESTARTS = 3
const LEVEL_PUBLISH_MS = 60
const ECHO_GUARD_MS = 1500
const ECHO_SIMILARITY = 0.6
const ECHO_MIN_COVERAGE = 0.5
const MIN_COMMAND_CHARS = 2
const SESSION_ROTATE_MS = 13 * 60_000
const SESSION_ROTATE_FORCE_MS = 14 * 60_000
const ROTATE_RETRY_MS = 2000

type ListenKind = 'ptt' | 'toggle'

type VoiceControlState = {
  settings: VoiceSettings | null
  settingsLoaded: boolean
  enabled: boolean
  available: boolean
  engine: VoiceEngine
  ttsReady: boolean
  mode: VoiceInteractionMode
  phase: MinimalVoicePhase
  partialText: string
  pendingText: string
  recognizing: boolean
  countdownMs: number
  level: number
  speaking: boolean
  error: string | null
  becomeHost: () => void
  mirrorState: (state: MinimalVoiceState) => void
  applySettings: (settings: VoiceSettings) => void
  refreshSettings: () => Promise<void>
  setEnabled: (enabled: boolean) => Promise<void>
  pressStart: () => void
  pressEnd: () => void
  holdAsToggle: () => void
  toggleListening: () => void
  stopListening: () => void
  cancelPending: () => void
  sendPendingNow: () => void
  handleControl: (control: MinimalVoiceControl) => void
  clearError: () => void
  dispose: () => void
}

type Engine = {
  host: boolean
  capture: VoiceCapture | null
  session: VoiceSession | null
  retiring: VoiceSession | null
  sessionStartedAt: number
  listenKind: ListenKind | null
  continuousActive: boolean
  continuousRestarts: number
  countdownTimer: number | null
  countdownDeadline: number
  idleTimer: number | null
  finalizeTimer: number | null
  rotateTimer: number | null
  lastLevelPublish: number
  publishTimer: number | null
  unsubscribeProgress: (() => void) | null
  lastProgressStatus: string | null
  lastSpokenText: string
  lastSpokenEndedAt: number
}

const engine: Engine = {
  host: false,
  capture: null,
  session: null,
  retiring: null,
  sessionStartedAt: 0,
  listenKind: null,
  continuousActive: false,
  continuousRestarts: 0,
  countdownTimer: null,
  countdownDeadline: 0,
  idleTimer: null,
  finalizeTimer: null,
  rotateTimer: null,
  lastLevelPublish: 0,
  publishTimer: null,
  unsubscribeProgress: null,
  lastProgressStatus: null,
  lastSpokenText: '',
  lastSpokenEndedAt: 0,
}

const speaker = new VoiceSpeaker({
  onSpeakingChange: (speaking) => {
    if (!speaking) engine.lastSpokenEndedAt = Date.now()
    useVoiceControlStore.setState({ speaking })
  },
  onError: (message) => {
    console.warn('[voice] speaker error', message)
  },
})

function announce(text: string) {
  const trimmed = text.trim()
  if (!trimmed) return
  engine.lastSpokenText = trimmed
  speaker.speak(trimmed)
}

function cue(kind: VoiceCue) {
  const settings = useVoiceControlStore.getState().settings
  if (settings && !settings.control.soundCues) return
  playVoiceCue(kind)
}

function clearTimer(
  key: 'countdownTimer' | 'idleTimer' | 'finalizeTimer' | 'publishTimer' | 'rotateTimer',
) {
  const handle = engine[key]
  if (handle !== null) {
    if (key === 'countdownTimer') window.clearInterval(handle)
    else window.clearTimeout(handle)
    engine[key] = null
  }
}

function captureErrorMessage(err: unknown): string {
  if (err instanceof VoiceCaptureError) {
    switch (err.code) {
      case 'permission-denied':
        return computerText('computerUse.msg.voiceMicPermission')
      case 'not-found':
        return computerText('computerUse.msg.voiceMicNotFound')
      case 'busy':
        return computerText('computerUse.msg.voiceMicBusy')
      case 'unsupported':
        return computerText('computerUse.msg.voiceMicUnsupported')
      default:
        return `${computerText('computerUse.msg.microphoneUnavailable')} (${err.message})`
    }
  }
  return `${computerText('computerUse.msg.microphoneUnavailable')} (${
    err instanceof Error ? err.message : String(err)
  })`
}

function sessionErrorMessage(code: string, message: string): string {
  switch (code) {
    case 'NotConfigured':
      return computerText('computerUse.msg.voiceNotConfigured')
    case 'InvalidApiKey':
      return computerText('computerUse.msg.voiceInvalidKey')
    case 'Throttling':
      return computerText('computerUse.msg.voiceThrottled')
    case 'StartTimeout':
    case 'ConnectionFailed':
      return `${computerText('computerUse.msg.voiceConnectFailed')}${message ? ` (${message})` : ''}`
    case 'TranscribeFailed':
      return `${computerText('computerUse.msg.voiceTranscribeFailed')}${message ? ` (${message})` : ''}`
    default:
      return `${computerText('computerUse.msg.voiceSessionFailed')}${message ? ` (${message})` : ''}`
  }
}

function compactForCompare(text: string): string {
  return text
    .toLowerCase()
    .replace(/[\s\p{P}\p{S}]+/gu, '')
}

function bigrams(text: string): Set<string> {
  const grams = new Set<string>()
  const chars = Array.from(text)
  if (chars.length === 1) grams.add(text)
  chars.forEach((current, index) => {
    const next = chars[index + 1]
    if (next !== undefined) grams.add(current + next)
  })
  return grams
}

function similarity(a: string, b: string): number {
  if (!a || !b) return 0
  if (a === b) return 1
  const left = bigrams(a)
  const right = bigrams(b)
  if (left.size === 0 || right.size === 0) return 0
  let shared = 0
  for (const gram of left) if (right.has(gram)) shared += 1
  return (2 * shared) / (left.size + right.size)
}

function looksLikeEcho(text: string): boolean {
  const spoken = compactForCompare(engine.lastSpokenText)
  if (!spoken) return false
  const recentlySpoke = speaker.speaking || Date.now() - engine.lastSpokenEndedAt < ECHO_GUARD_MS
  if (!recentlySpoke) return false
  const heard = compactForCompare(text)
  if (!heard) return false
  if (heard === spoken) return true
  const heardLength = Array.from(heard).length
  const spokenLength = Array.from(spoken).length
  if (spoken.includes(heard) && heardLength >= spokenLength * ECHO_MIN_COVERAGE) return true
  return similarity(heard, spoken) >= ECHO_SIMILARITY
}

function snapshot(state: VoiceControlState): MinimalVoiceState {
  return {
    enabled: state.enabled,
    available: state.available,
    phase: state.phase,
    mode: state.mode,
    partialText: state.partialText,
    pendingText: state.pendingText,
    recognizing: state.recognizing,
    countdownMs: state.countdownMs,
    level: state.level,
    error: state.error,
  }
}

function schedulePublish() {
  if (!engine.host || engine.publishTimer !== null) return
  engine.publishTimer = window.setTimeout(() => {
    engine.publishTimer = null
    void emitMinimalEvent(MINIMAL_EVENT_VOICE_STATE, snapshot(useVoiceControlStore.getState()))
  }, 16)
}

function stopCapture() {
  if (engine.capture) {
    engine.capture.stop()
    engine.capture = null
  }
  useVoiceControlStore.setState({ level: 0 })
}

function armIdleTimer() {
  clearTimer('idleTimer')
  const state = useVoiceControlStore.getState()
  const secs = state.settings?.control.idleTimeoutSecs ?? 60
  if (!engine.continuousActive || secs <= 0) return
  engine.idleTimer = window.setTimeout(() => {
    engine.idleTimer = null
    if (engine.continuousActive) {
      finishListening('idle')
    }
  }, secs * 1000)
}

function settleAfterSession() {
  clearTimer('finalizeTimer')
  const state = useVoiceControlStore.getState()
  if (
    engine.capture === null &&
    state.phase !== 'off' &&
    state.phase !== 'unavailable' &&
    state.phase !== 'pending'
  ) {
    useVoiceControlStore.setState({ phase: 'off', partialText: '', recognizing: false })
  }
  if (useVoiceControlStore.getState().pendingText) {
    scheduleDispatch()
  }
}

function canRestartContinuous(): boolean {
  return (
    engine.continuousActive &&
    engine.capture !== null &&
    engine.continuousRestarts < MAX_CONTINUOUS_RESTARTS
  )
}

function handleRetiringEvent(session: VoiceSession, event: VoiceSessionEvent) {
  switch (event.type) {
    case 'final':
      if (!looksLikeEcho(event.text)) acceptUtterance(event.text)
      break
    case 'closed':
    case 'error':
      if (engine.retiring === session) engine.retiring = null
      break
    default:
      break
  }
}

function handleSessionEvent(session: VoiceSession, event: VoiceSessionEvent) {
  if (engine.retiring === session) {
    handleRetiringEvent(session, event)
    return
  }
  if (engine.session !== session) return
  const set = useVoiceControlStore.setState
  switch (event.type) {
    case 'ready': {
      engine.continuousRestarts = 0
      const phase = useVoiceControlStore.getState().phase
      if (phase === 'connecting') {
        set({ phase: 'listening', error: null })
        cue('start')
      } else if (phase === 'listening') {
        set({ error: null })
      }
      armIdleTimer()
      if (engine.continuousActive) armRotateTimer()
      break
    }
    case 'partial': {
      if (speaker.speaking && looksLikeEcho(event.text)) break
      set({ partialText: event.text, recognizing: false })
      armIdleTimer()
      break
    }
    case 'segment': {
      set({ partialText: '', recognizing: true })
      armIdleTimer()
      break
    }
    case 'final': {
      set({ partialText: '', recognizing: false })
      armIdleTimer()
      if (looksLikeEcho(event.text)) break
      acceptUtterance(event.text)
      break
    }
    case 'warning': {
      set({ error: sessionErrorMessage(event.code, event.message), recognizing: false })
      break
    }
    case 'error': {
      const message = sessionErrorMessage(event.code, event.message)
      engine.session = null
      if (event.code === 'ConnectionLost' && canRestartContinuous()) {
        engine.continuousRestarts += 1
        set({ error: message, partialText: '', recognizing: false })
        openSession(true)
        return
      }
      engine.continuousActive = false
      clearTimer('rotateTimer')
      stopCapture()
      set({ error: message, partialText: '', recognizing: false })
      cue('error')
      settleAfterSession()
      break
    }
    case 'closed': {
      engine.session = null
      if (engine.continuousActive && engine.capture) {
        if (canRestartContinuous()) {
          engine.continuousRestarts += 1
          openSession(true)
          return
        }
        engine.continuousActive = false
        clearTimer('rotateTimer')
        stopCapture()
      }
      set({ partialText: '', recognizing: false })
      settleAfterSession()
      break
    }
    default:
      break
  }
}

function openSession(continuous: boolean) {
  const session = new VoiceSession({
    continuous,
    onEvent: (event) => handleSessionEvent(session, event),
  })
  engine.session = session
  engine.sessionStartedAt = Date.now()
  session.open()
}

function retireSession(session: VoiceSession) {
  const previous = engine.retiring
  if (previous && previous !== session) previous.cancel()
  engine.retiring = session
  session.finish()
  window.setTimeout(() => {
    if (engine.retiring === session) {
      engine.retiring = null
      session.cancel()
    }
  }, FINALIZE_GUARD_MS)
}

function rotateSession() {
  engine.rotateTimer = null
  const current = engine.session
  if (!engine.continuousActive || !engine.capture || !current) return
  const state = useVoiceControlStore.getState()
  const quiet = !state.partialText && !state.recognizing
  const age = Date.now() - engine.sessionStartedAt
  if (!quiet && age < SESSION_ROTATE_FORCE_MS) {
    engine.rotateTimer = window.setTimeout(rotateSession, ROTATE_RETRY_MS)
    return
  }
  openSession(true)
  retireSession(current)
}

function armRotateTimer() {
  clearTimer('rotateTimer')
  const remaining = Math.max(0, engine.sessionStartedAt + SESSION_ROTATE_MS - Date.now())
  engine.rotateTimer = window.setTimeout(rotateSession, remaining)
}

function dropRetiring() {
  const retiring = engine.retiring
  engine.retiring = null
  retiring?.cancel()
}

function publishLevel(rms: number) {
  const now = performance.now()
  if (now - engine.lastLevelPublish < LEVEL_PUBLISH_MS) return
  engine.lastLevelPublish = now
  const level = Math.min(1, rms * 4)
  useVoiceControlStore.setState({ level })
}

function forwardFrame(pcm: ArrayBuffer) {
  const session = engine.session
  if (!session) return
  if (speaker.playing) {
    session.sendAudio(new ArrayBuffer(pcm.byteLength))
    return
  }
  session.sendAudio(pcm)
}

async function startListening(kind: ListenKind) {
  const state = useVoiceControlStore.getState()
  const continuous = kind === 'toggle' && state.mode === 'continuous'
  engine.continuousActive = continuous
  engine.continuousRestarts = 0
  openSession(continuous)
  const capture = new VoiceCapture({
    onFrame: forwardFrame,
    onLevel: publishLevel,
    onEnded: () => {
      if (engine.capture !== capture) return
      useVoiceControlStore.setState({
        error: computerText('computerUse.msg.microphoneStopped'),
      })
      finishListening('device')
    },
  })
  engine.capture = capture
  try {
    await capture.start({ deviceId: state.settings?.control.inputDeviceId ?? null })
  } catch (err) {
    if (engine.capture === capture) engine.capture = null
    engine.continuousActive = false
    engine.listenKind = null
    clearTimer('rotateTimer')
    engine.session?.cancel()
    engine.session = null
    useVoiceControlStore.setState({
      phase: 'off',
      partialText: '',
      recognizing: false,
      error: captureErrorMessage(err),
    })
    cue('error')
    settleAfterSession()
    return
  }
  if (engine.capture !== capture) {
    capture.stop()
    return
  }
  if (engine.listenKind === null) {
    capture.stop()
    engine.capture = null
    engine.session?.finish()
  }
}

function beginListening(kind: ListenKind) {
  const state = useVoiceControlStore.getState()
  if (!state.enabled || !state.available) {
    useVoiceControlStore.setState({
      error: computerText('computerUse.msg.voiceNotConfigured'),
    })
    return
  }
  if (state.phase === 'connecting' || state.phase === 'listening' || state.phase === 'finalizing') {
    return
  }
  if (speaker.speaking) speaker.interrupt()
  clearTimer('countdownTimer')
  engine.listenKind = kind
  useVoiceControlStore.setState({
    phase: 'connecting',
    partialText: '',
    recognizing: false,
    countdownMs: 0,
    error: null,
  })
  void startListening(kind)
}

function finishListening(reason: 'user' | 'idle' | 'device' | 'settings') {
  engine.listenKind = null
  engine.continuousActive = false
  clearTimer('idleTimer')
  clearTimer('rotateTimer')
  if (reason === 'settings') dropRetiring()
  const state = useVoiceControlStore.getState()
  if (reason === 'idle') {
    useVoiceControlStore.setState({
      error: computerText('computerUse.msg.voiceIdleStopped'),
    })
  }
  const hadCapture = engine.capture !== null
  stopCapture()
  const session = engine.session
  if (session && session.isOpen) {
    if (reason === 'settings') {
      session.cancel()
      return
    }
    if (reason === 'user' && hadCapture) cue('stop')
    useVoiceControlStore.setState({ phase: 'finalizing' })
    session.finish()
    clearTimer('finalizeTimer')
    engine.finalizeTimer = window.setTimeout(() => {
      engine.finalizeTimer = null
      if (engine.session === session) {
        session.cancel()
      }
    }, FINALIZE_GUARD_MS)
    return
  }
  engine.session = null
  if (state.phase === 'connecting' || state.phase === 'listening') {
    useVoiceControlStore.setState({ phase: 'off', partialText: '', recognizing: false })
    settleAfterSession()
  }
}

function acceptUtterance(rawText: string) {
  const text = normalizeSpokenText(rawText)
  if (!text) return
  const intent = classifyVoiceIntent(text)
  const set = useVoiceControlStore.setState
  const state = useVoiceControlStore.getState()
  switch (intent) {
    case 'stop': {
      clearTimer('countdownTimer')
      set({ pendingText: '', countdownMs: 0 })
      const status = useMinimalComputerStore.getState().status
      if (isComputerBusy(status) || status === 'call_user') {
        void emitMinimalEvent(MINIMAL_EVENT_COMPUTER_STOP)
      }
      speaker.interrupt()
      if (!engine.continuousActive) {
        if (state.phase === 'pending') set({ phase: 'off' })
      }
      return
    }
    case 'cancel': {
      clearTimer('countdownTimer')
      set({ pendingText: '', countdownMs: 0 })
      if (!engine.continuousActive && state.phase === 'pending') set({ phase: 'off' })
      return
    }
    case 'confirm': {
      if (state.pendingText) dispatchPending()
      return
    }
    default: {
      if (Array.from(text).length < MIN_COMMAND_CHARS) return
      const merged = mergeSpokenSentences(state.pendingText, text)
      set({ pendingText: merged })
      if (engine.listenKind === 'toggle' && !engine.continuousActive && engine.session) {
        finishListening('user')
        return
      }
      scheduleDispatch()
    }
  }
}

function scheduleDispatch() {
  const state = useVoiceControlStore.getState()
  if (!state.pendingText) return
  const micActive = engine.capture !== null
  if (!engine.continuousActive && (micActive || state.phase === 'finalizing')) return
  const autoSend = state.settings?.control.autoSend ?? true
  const delay = Math.max(0, state.settings?.control.confirmDelayMs ?? 1500)
  clearTimer('countdownTimer')
  if (!autoSend) {
    useVoiceControlStore.setState({
      phase: engine.continuousActive ? 'listening' : 'pending',
      countdownMs: 0,
    })
    return
  }
  if (delay === 0) {
    dispatchPending()
    return
  }
  engine.countdownDeadline = Date.now() + delay
  useVoiceControlStore.setState({
    phase: engine.continuousActive ? 'listening' : 'pending',
    countdownMs: delay,
  })
  engine.countdownTimer = window.setInterval(() => {
    const remaining = engine.countdownDeadline - Date.now()
    if (remaining <= 0) {
      clearTimer('countdownTimer')
      dispatchPending()
      return
    }
    useVoiceControlStore.setState({ countdownMs: remaining })
  }, COUNTDOWN_TICK_MS)
}

function dispatchPending() {
  clearTimer('countdownTimer')
  const state = useVoiceControlStore.getState()
  const text = state.pendingText.trim()
  const restPhase: MinimalVoicePhase = engine.continuousActive ? 'listening' : 'off'
  if (!text) {
    useVoiceControlStore.setState({ pendingText: '', countdownMs: 0, phase: restPhase })
    return
  }
  const computer = useMinimalComputerStore.getState()
  if (computer.status === 'call_user') {
    const payload: MinimalComputerReply = { text, source: 'voice' }
    void emitMinimalEvent(MINIMAL_EVENT_COMPUTER_REPLY, payload)
  } else if (isComputerBusy(computer.status)) {
    const payload: MinimalComputerSteer = { text, source: 'voice' }
    void emitMinimalEvent(MINIMAL_EVENT_COMPUTER_STEER, payload)
  } else {
    const payload: MinimalComputerStart = { task: text, source: 'voice' }
    void emitMinimalEvent(MINIMAL_EVENT_COMPUTER_START, payload)
  }
  cue('sent')
  useVoiceControlStore.setState({ pendingText: '', countdownMs: 0, phase: restPhase, error: null })
}

function announceProgress() {
  const state = useVoiceControlStore.getState()
  const progress = useMinimalComputerStore.getState()
  const previous = engine.lastProgressStatus
  engine.lastProgressStatus = progress.status
  if (previous === progress.status) return
  if (!state.enabled || !state.ttsReady || !state.settings) return
  const control = state.settings.control
  switch (progress.status) {
    case 'call_user': {
      if (control.announceCallUser) {
        const question = progress.statusMessage || progress.lastThought
        if (question) announce(question)
      }
      break
    }
    case 'finished': {
      if (control.announceFinished) {
        announce(progress.statusMessage || computerText('computerUse.msg.voiceAnnounceFinished'))
      }
      break
    }
    case 'error': {
      if (control.announceError) {
        const detail = progress.error || progress.statusMessage
        announce(
          detail
            ? `${computerText('computerUse.msg.voiceAnnounceError')} ${detail}`
            : computerText('computerUse.msg.voiceAnnounceError'),
        )
      }
      break
    }
    default:
      break
  }
}

function ensureProgressSubscription() {
  if (engine.unsubscribeProgress) return
  engine.lastProgressStatus = useMinimalComputerStore.getState().status
  engine.unsubscribeProgress = useMinimalComputerStore.subscribe(() => announceProgress())
}

export const useVoiceControlStore = create<VoiceControlState>((set, get) => ({
  settings: null,
  settingsLoaded: false,
  enabled: false,
  available: false,
  engine: 'streaming',
  ttsReady: false,
  mode: 'push_to_talk',
  phase: 'off',
  partialText: '',
  pendingText: '',
  recognizing: false,
  countdownMs: 0,
  level: 0,
  speaking: false,
  error: null,

  becomeHost: () => {
    engine.host = true
    schedulePublish()
  },

  mirrorState: (state) => {
    if (engine.host) return
    set({
      settingsLoaded: true,
      enabled: state.enabled,
      available: state.available,
      phase: state.phase,
      mode: state.mode,
      partialText: state.partialText,
      pendingText: state.pendingText,
      recognizing: state.recognizing,
      countdownMs: state.countdownMs,
      level: state.level,
      error: state.error,
    })
  },

  applySettings: (settings) => {
    const available = settings.capabilities.realtimeReady
    const mode: VoiceInteractionMode =
      settings.control.interactionMode === 'continuous' ? 'continuous' : 'push_to_talk'
    const wasListening = get().phase === 'listening' || get().phase === 'connecting'
    if (wasListening && (!settings.control.enabled || !available)) {
      finishListening('settings')
    }
    set({
      settings,
      settingsLoaded: true,
      enabled: settings.control.enabled,
      available,
      engine: settings.capabilities.engine,
      ttsReady: settings.tts.enabled && settings.capabilities.ttsReady,
      mode,
      phase:
        settings.control.enabled && !available
          ? 'unavailable'
          : get().phase === 'unavailable'
            ? 'off'
            : get().phase,
    })
    ensureProgressSubscription()
  },

  refreshSettings: async () => {
    try {
      const settings = await getVoiceSettings()
      get().applySettings(settings)
    } catch (err) {
      console.warn('[voice] failed to load voice settings', err)
      set({ settingsLoaded: true })
    }
  },

  setEnabled: async (enabled) => {
    try {
      const settings = await updateVoiceSettings({ control: { enabled } })
      get().applySettings(settings)
      void emitMinimalEvent(MINIMAL_EVENT_VOICE_SETTINGS_CHANGED)
    } catch (err) {
      set({ error: err instanceof Error ? err.message : String(err) })
    }
  },

  pressStart: () => beginListening('ptt'),

  pressEnd: () => {
    if (engine.listenKind !== 'ptt') return
    finishListening('user')
  },

  holdAsToggle: () => {
    if (engine.listenKind !== 'ptt') return
    engine.listenKind = 'toggle'
    engine.continuousActive = get().mode === 'continuous'
    engine.continuousRestarts = 0
    armIdleTimer()
    if (engine.continuousActive) armRotateTimer()
  },

  toggleListening: () => {
    const phase = get().phase
    if (phase === 'listening' || phase === 'connecting') {
      finishListening('user')
      return
    }
    beginListening('toggle')
  },

  stopListening: () => finishListening('user'),

  cancelPending: () => {
    clearTimer('countdownTimer')
    set({
      pendingText: '',
      countdownMs: 0,
      phase: engine.continuousActive ? 'listening' : get().phase === 'pending' ? 'off' : get().phase,
    })
  },

  sendPendingNow: () => {
    if (!get().pendingText) return
    dispatchPending()
  },

  handleControl: (control) => {
    switch (control.action) {
      case 'toggle':
        get().toggleListening()
        break
      case 'start':
        beginListening('toggle')
        break
      case 'stop':
        finishListening('user')
        break
      case 'cancel-pending':
        get().cancelPending()
        break
      case 'send-pending':
        get().sendPendingNow()
        break
      case 'sync':
        schedulePublish()
        break
      default:
        break
    }
  },

  clearError: () => set({ error: null }),

  dispose: () => {
    finishListening('settings')
    speaker.interrupt()
    clearTimer('countdownTimer')
    clearTimer('finalizeTimer')
    clearTimer('rotateTimer')
    clearTimer('publishTimer')
    if (engine.unsubscribeProgress) {
      engine.unsubscribeProgress()
      engine.unsubscribeProgress = null
    }
    set({
      phase: 'off',
      partialText: '',
      pendingText: '',
      recognizing: false,
      countdownMs: 0,
      level: 0,
    })
  },
}))

useVoiceControlStore.subscribe(() => schedulePublish())

export function voiceStateSnapshot(): MinimalVoiceState {
  return snapshot(useVoiceControlStore.getState())
}
