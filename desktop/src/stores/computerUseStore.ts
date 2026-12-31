// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import { getBaseUrl, withAuthToken } from '../api/client'
import {
  getDecisionStatus,
  saveDecisionSettings,
  stopComputerRun,
  type DecisionSettingsPatch,
  type DecisionStatus,
} from '../api/computer'
import { computerText, localizeComputerMessage } from '../lib/computerMessages'

const LEGACY_SELECTION_KEY = 'sen-computer-selection'
const PARAMS_KEY = 'sen-computer-params'

export type ComputerStatus =
  | 'idle'
  | 'connecting'
  | 'running'
  | 'thinking'
  | 'finished'
  | 'call_user'
  | 'error'
  | 'stopped'

export type StepDecisionAlternative = {
  label: string
  probability: number
}

export type StepDecision = {
  kind: string
  choice: string
  label: string
  confidence?: number
  noneProbability?: number
  latencyMs: number
  model?: string
  alternatives: StepDecisionAlternative[]
  effectPrevious?: number
}

export type ComputerStep = {
  uid: number
  kind: 'action' | 'user_update'
  index: number
  thought: string
  actionType: string
  elementDescription?: string
  value?: string
  screenshotBase64: string
  screenshotMime?: string
  targetXNorm?: number
  targetYNorm?: number
  toXNorm?: number
  toYNorm?: number
  confidence?: number
  decision?: StepDecision
  targetBox?: [number, number, number, number]
  candidateSource?: string
  success?: boolean
  resultMessage?: string
}

export type ComputerAttachment = {
  name: string
  mime: string
  dataBase64?: string
  text?: string
}

type StoredParams = { maxSteps: number; stepDelayMs: number }

export type StartOptions = {
  replayRecording?: string
  smart?: boolean
  values?: Record<string, string>
  attachments?: ComputerAttachment[]
  repeat?: { count: number; intervalMs: number }
}

function loadParams(): StoredParams {
  try {
    localStorage.removeItem(LEGACY_SELECTION_KEY)
  } catch {  }
  try {
    const raw = localStorage.getItem(PARAMS_KEY)
    if (raw) {
      const parsed = JSON.parse(raw) as StoredParams
      if (parsed && Number.isFinite(parsed.maxSteps) && Number.isFinite(parsed.stepDelayMs)) {
        return {
          maxSteps: Math.min(200, Math.max(1, Math.round(parsed.maxSteps))),
          stepDelayMs: Math.min(10_000, Math.max(0, Math.round(parsed.stepDelayMs))),
        }
      }
    }
  } catch {  }
  return { maxSteps: 40, stepDelayMs: 600 }
}

type ComputerUseStore = {
  decision: DecisionStatus | null
  decisionLoading: boolean
  decisionError: string | null
  decisionSettingsOpen: boolean
  maxSteps: number
  stepDelayMs: number
  task: string
  status: ComputerStatus
  statusCode: string | null
  statusMessage: string | null
  error: string | null
  steps: ComputerStep[]
  selectedStepIndex: number | null
  pendingSteer: string | null

  loadDecision: () => Promise<DecisionStatus | null>
  saveDecision: (patch: DecisionSettingsPatch) => Promise<DecisionStatus | null>
  setDecisionSettingsOpen: (open: boolean) => void
  setMaxSteps: (value: number) => void
  setStepDelayMs: (value: number) => void
  setTask: (task: string) => void
  selectStep: (index: number | null) => void
  start: (options?: StartOptions) => boolean
  send: (text: string, attachments?: ComputerAttachment[], source?: ComputerInputSource) => boolean
  steer: (text: string, attachments?: ComputerAttachment[], source?: ComputerInputSource) => boolean
  stop: () => void
  sendReply: (text: string, source?: ComputerInputSource) => void
  reset: () => void
}

export type ComputerInputSource = 'voice'

let socket: WebSocket | null = null
let activeRunId: string | null = null
let nextStepUid = 1
let decisionRequest: Promise<DecisionStatus | null> | null = null
let queuedSteer: {
  text: string
  attachments?: ComputerAttachment[]
  source?: ComputerInputSource
} | null = null

function closeSocket() {
  if (socket) {
    try {
      socket.onclose = null
      socket.onmessage = null
      socket.onerror = null
      socket.onopen = null
      socket.close()
    } catch {  }
    socket = null
  }
  queuedSteer = null
}

function genRunId(): string {
  try {
    if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
      return crypto.randomUUID()
    }
  } catch {  }
  return `run-${Date.now()}-${Math.random().toString(36).slice(2)}`
}

const isTerminal = (status: ComputerStatus) =>
  status === 'finished' || status === 'error' || status === 'stopped'

const isBusy = (status: ComputerStatus) =>
  status === 'running' || status === 'thinking' || status === 'connecting'

const DECISION_STATUS_CODES = new Set([
  'decision_unavailable',
  'decision_unauthorized',
  'decision_rejected',
  'decision_malformed',
])

export function isDecisionStatusCode(code: string | null | undefined): boolean {
  return Boolean(code && DECISION_STATUS_CODES.has(code))
}

const DEFAULT_EFFECT_THRESHOLD = 0.5

function wireAttachments(attachments?: ComputerAttachment[]) {
  if (!attachments || attachments.length === 0) return undefined
  return attachments.map((a) => ({
    name: a.name,
    mime: a.mime,
    ...(a.dataBase64 ? { data_base64: a.dataBase64 } : {}),
    ...(a.text ? { text: a.text } : {}),
  }))
}

function wireValues(values?: Record<string, string>) {
  if (!values) return undefined
  const entries = Object.entries(values).filter(([key]) => key.trim().length > 0)
  return entries.length > 0 ? Object.fromEntries(entries) : undefined
}

function numberOrUndefined(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined
}

function parseDecision(raw: unknown): StepDecision | undefined {
  if (!raw || typeof raw !== 'object') return undefined
  const d = raw as Record<string, unknown>
  const alternatives = Array.isArray(d.alternatives)
    ? d.alternatives
        .map((item) => {
          if (!item || typeof item !== 'object') return null
          const alt = item as Record<string, unknown>
          const probability = numberOrUndefined(alt.probability)
          if (typeof alt.label !== 'string' || probability === undefined) return null
          return { label: alt.label, probability }
        })
        .filter((item): item is StepDecisionAlternative => item !== null)
    : []
  return {
    kind: typeof d.kind === 'string' ? d.kind : '',
    choice: typeof d.choice === 'string' ? d.choice : '',
    label: typeof d.label === 'string' ? d.label : '',
    confidence: numberOrUndefined(d.confidence),
    noneProbability: numberOrUndefined(d.none_probability),
    latencyMs: numberOrUndefined(d.latency_ms) ?? 0,
    model: typeof d.model === 'string' ? d.model : undefined,
    alternatives,
    effectPrevious: numberOrUndefined(d.effect_previous),
  }
}

function parseTargetBox(raw: unknown): [number, number, number, number] | undefined {
  if (!Array.isArray(raw) || raw.length !== 4) return undefined
  const values = raw.map((v) => (typeof v === 'number' && Number.isFinite(v) ? v : NaN))
  if (values.some((v) => Number.isNaN(v))) return undefined
  return [values[0]!, values[1]!, values[2]!, values[3]!]
}

export const useComputerUseStore = create<ComputerUseStore>((set, get) => {
  const initialParams = loadParams()
  return {
    decision: null,
    decisionLoading: false,
    decisionError: null,
    decisionSettingsOpen: false,
    maxSteps: initialParams.maxSteps,
    stepDelayMs: initialParams.stepDelayMs,
    task: '',
    status: 'idle',
    statusCode: null,
    statusMessage: null,
    error: null,
    steps: [],
    selectedStepIndex: null,
    pendingSteer: null,

    loadDecision: async () => {
      if (decisionRequest) return decisionRequest
      set({ decisionLoading: true })
      decisionRequest = (async () => {
        try {
          const decision = await getDecisionStatus()
          set({ decision, decisionError: null })
          return decision
        } catch (err) {
          set({
            decisionError:
              err instanceof Error ? err.message : computerText('computerUse.msg.unknownError'),
          })
          return null
        } finally {
          set({ decisionLoading: false })
          decisionRequest = null
        }
      })()
      return decisionRequest
    },

    saveDecision: async (patch) => {
      set({ decisionLoading: true })
      try {
        const decision = await saveDecisionSettings(patch)
        set({ decision, decisionError: null })
        return decision
      } catch (err) {
        set({
          decisionError:
            err instanceof Error ? err.message : computerText('computerUse.msg.unknownError'),
        })
        return null
      } finally {
        set({ decisionLoading: false })
      }
    },

    setDecisionSettingsOpen: (open) => set({ decisionSettingsOpen: open }),

    setMaxSteps: (value) => {
      const clamped = Math.min(200, Math.max(1, Math.round(value || 0)))
      set({ maxSteps: clamped })
      try {
        localStorage.setItem(
          PARAMS_KEY,
          JSON.stringify({ maxSteps: clamped, stepDelayMs: get().stepDelayMs }),
        )
      } catch {  }
    },

    setStepDelayMs: (value) => {
      const clamped = Math.min(10_000, Math.max(0, Math.round(value || 0)))
      set({ stepDelayMs: clamped })
      try {
        localStorage.setItem(
          PARAMS_KEY,
          JSON.stringify({ maxSteps: get().maxSteps, stepDelayMs: clamped }),
        )
      } catch {  }
    },

    setTask: (task) => set({ task }),

    selectStep: (index) => set({ selectedStepIndex: index }),

    start: (options) => {
      const { task, maxSteps, stepDelayMs, status } = get()
      const isReplay = Boolean(options?.replayRecording)
      if (!isReplay && !task.trim()) return false
      if (isBusy(status) || status === 'call_user') return false

      closeSocket()
      const runId = genRunId()
      activeRunId = runId
      set({
        status: 'connecting',
        statusCode: null,
        statusMessage: null,
        error: null,
        steps: [],
        selectedStepIndex: null,
        pendingSteer: null,
      })

      const wsUrl = withAuthToken(`${getBaseUrl().replace(/^http/, 'ws')}/ws/computer/${runId}`)
      let ws: WebSocket
      try {
        ws = new WebSocket(wsUrl)
      } catch (err) {
        set({
          status: 'error',
          error:
            err instanceof Error
              ? err.message
              : computerText('computerUse.msg.connectionOpenFailed'),
        })
        return true
      }
      socket = ws

      ws.onopen = () => {
        if (socket !== ws) return
        set({ status: 'running' })
        const flushSteer = () => {
          if (!queuedSteer) return
          const pending = queuedSteer
          queuedSteer = null
          get().steer(pending.text, pending.attachments, pending.source)
        }
        const values = wireValues(options?.values)
        if (isReplay) {
          ws.send(
            JSON.stringify({
              type: 'start',
              mode: 'replay',
              recording: options?.replayRecording,
              ...(options?.repeat ? { repeat: options.repeat } : {}),
              ...(options?.smart ? { smart: true } : {}),
              ...(values ? { values } : {}),
            }),
          )
          flushSteer()
          return
        }
        ws.send(
          JSON.stringify({
            type: 'start',
            task: task.trim(),
            maxSteps,
            stepDelayMs,
            ...(values ? { values } : {}),
            ...(options?.attachments
              ? { attachments: wireAttachments(options.attachments) }
              : {}),
          }),
        )
        flushSteer()
      }

      ws.onmessage = (event) => {
        if (socket !== ws) return
        let payload: Record<string, unknown>
        try {
          payload = JSON.parse(event.data as string)
        } catch {
          return
        }
        handleEvent(payload, set, get)
      }

      ws.onerror = () => {
        if (socket !== ws) return
      }

      ws.onclose = () => {
        if (socket !== ws) return
        socket = null
        const current = get().status
        if (!isTerminal(current)) {
          set({ status: 'stopped', pendingSteer: null })
        }
      }
      return true
    },

    steer: (text, attachments, source) => {
      const trimmed = text.trim()
      if (!trimmed && (!attachments || attachments.length === 0)) return false
      if (socket && socket.readyState === WebSocket.CONNECTING) {
        queuedSteer = { text: trimmed, attachments, source }
        set({ pendingSteer: trimmed || null })
        return true
      }
      if (!socket || socket.readyState !== WebSocket.OPEN) return false
      try {
        socket.send(
          JSON.stringify({
            type: 'steer',
            text: trimmed,
            ...(source ? { source } : {}),
            ...(attachments ? { attachments: wireAttachments(attachments) } : {}),
          }),
        )
        set({ pendingSteer: trimmed || null })
        return true
      } catch {
        return false
      }
    },

    send: (text, attachments, source) => {
      const state = get()
      const trimmed = text.trim()
      if (!trimmed && (!attachments || attachments.length === 0)) return false
      if (state.status === 'call_user') {
        if (!socket || socket.readyState !== WebSocket.OPEN) {
          set({ status: 'stopped', error: computerText('computerUse.msg.connectionLostRun') })
          closeSocket()
          return false
        }
        try {
          socket.send(
            JSON.stringify({
              type: 'user_reply',
              text: trimmed,
              ...(source ? { source } : {}),
              ...(attachments ? { attachments: wireAttachments(attachments) } : {}),
            }),
          )
          set({ status: 'running', pendingSteer: trimmed || null })
          return true
        } catch {
          return false
        }
      }
      if (isBusy(state.status)) {
        return get().steer(trimmed, attachments, source)
      }
      if (!trimmed) return false
      set({ task: trimmed })
      return get().start({ attachments })
    },

    stop: () => {
      const runId = activeRunId
      try {
        socket?.send(JSON.stringify({ type: 'stop' }))
      } catch {  }
      if (runId) {
        void stopComputerRun(runId).catch(() => {})
      }
      set({ status: 'stopped', pendingSteer: null })
      closeSocket()
    },

    sendReply: (text, source) => {
      const trimmed = text.trim()
      if (!trimmed) return
      if (!socket || socket.readyState !== WebSocket.OPEN) {
        set({ status: 'stopped', error: computerText('computerUse.msg.connectionLostRun') })
        closeSocket()
        return
      }
      try {
        socket.send(
          JSON.stringify({
            type: 'user_reply',
            text: trimmed,
            ...(source ? { source } : {}),
          }),
        )
        set({ status: 'running' })
      } catch {  }
    },

    reset: () => {
      closeSocket()
      activeRunId = null
      set({
        status: 'idle',
        statusCode: null,
        statusMessage: null,
        error: null,
        steps: [],
        selectedStepIndex: null,
        pendingSteer: null,
      })
    },
  }
})

function handleEvent(
  payload: Record<string, unknown>,
  set: (partial: Partial<ComputerUseStore>) => void,
  get: () => ComputerUseStore,
) {
  const type = typeof payload.type === 'string' ? payload.type : ''
  switch (type) {
    case 'status': {
      const status = (payload.status as ComputerStatus) ?? 'running'
      const rawMessage = typeof payload.message === 'string' ? payload.message : null
      const code = typeof payload.code === 'string' ? payload.code : null
      const detail = typeof payload.detail === 'string' ? payload.detail : null
      const message = localizeComputerMessage(code, rawMessage, detail)
      if (status === 'thinking' || (status === 'running' && !code)) {
        set({ status })
      } else {
        set({ status, statusCode: code, statusMessage: message })
      }
      if (isDecisionStatusCode(code)) {
        void get().loadDecision()
      }
      if (isTerminal(status)) {
        set({ pendingSteer: null })
        closeSocket()
      }
      break
    }
    case 'step': {
      const MAX_FULL_SCREENSHOTS = 10
      const step: ComputerStep = {
        uid: nextStepUid++,
        kind: 'action',
        index: Number(payload.index ?? 0),
        thought: String(payload.thought ?? ''),
        actionType: String(payload.action_type ?? ''),
        elementDescription:
          typeof payload.element_description === 'string'
            ? payload.element_description
            : undefined,
        value: typeof payload.value === 'string' ? payload.value : undefined,
        screenshotBase64: String(payload.screenshot_base64 ?? ''),
        screenshotMime:
          typeof payload.screenshot_mime === 'string' ? payload.screenshot_mime : undefined,
        targetXNorm: numberOrUndefined(payload.target_x_norm),
        targetYNorm: numberOrUndefined(payload.target_y_norm),
        toXNorm: numberOrUndefined(payload.to_x_norm),
        toYNorm: numberOrUndefined(payload.to_y_norm),
        confidence: numberOrUndefined(payload.confidence),
        decision: parseDecision(payload.decision),
        targetBox: parseTargetBox(payload.target_box),
        candidateSource:
          typeof payload.candidate_source === 'string' ? payload.candidate_source : undefined,
      }
      const state = get()
      let lastActionIndex = -1
      for (let i = state.steps.length - 1; i >= 0; i--) {
        const existing = state.steps[i]
        if (existing && existing.kind === 'action') {
          lastActionIndex = i
          break
        }
      }
      const following =
        state.selectedStepIndex === null || state.selectedStepIndex >= lastActionIndex
      const steps = [...state.steps, step]
      let withShots = 0
      for (let i = steps.length - 1; i >= 0; i--) {
        const existing = steps[i]
        if (!existing || !existing.screenshotBase64) continue
        withShots += 1
        if (withShots > MAX_FULL_SCREENSHOTS) {
          steps[i] = { ...existing, screenshotBase64: '' }
        }
      }
      const effectThreshold =
        state.decision?.settings.effectThreshold ?? DEFAULT_EFFECT_THRESHOLD
      const effectRecovered =
        step.decision?.effectPrevious !== undefined &&
        step.decision.effectPrevious >= effectThreshold
      set({
        steps,
        selectedStepIndex: following ? steps.length - 1 : state.selectedStepIndex,
        ...(state.error ? { error: null } : {}),
        ...(state.statusCode === 'decision_effect_low' && effectRecovered
          ? { statusCode: null, statusMessage: null }
          : {}),
      })
      break
    }
    case 'user_update': {
      const text = typeof payload.text === 'string' ? payload.text : ''
      if (!text) {
        set({ pendingSteer: null })
        break
      }
      const step: ComputerStep = {
        uid: nextStepUid++,
        kind: 'user_update',
        index: Number(payload.index ?? 0),
        thought: text,
        actionType: 'user_update',
        screenshotBase64: '',
      }
      const steps = [...get().steps, step]
      set({ steps, pendingSteer: null })
      break
    }
    case 'action_result': {
      const index = Number(payload.index ?? -1)
      const success = Boolean(payload.success)
      const message = typeof payload.message === 'string' ? payload.message : undefined
      const steps = [...get().steps]
      for (let i = steps.length - 1; i >= 0; i--) {
        const s = steps[i]
        if (s && s.kind === 'action' && s.index === index && s.success === undefined) {
          steps[i] = { ...s, success, resultMessage: message }
          break
        }
      }
      set({ steps })
      break
    }
    case 'error': {
      const rawMessage = typeof payload.message === 'string' ? payload.message : null
      const code = typeof payload.code === 'string' ? payload.code : null
      const detail = typeof payload.detail === 'string' ? payload.detail : null
      set({
        error:
          localizeComputerMessage(code, rawMessage, detail) ??
          computerText('computerUse.msg.unknownError'),
      })
      if (isDecisionStatusCode(code)) {
        void get().loadDecision()
      }
      break
    }
    default:
      break
  }
}
