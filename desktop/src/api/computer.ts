// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api, getAuthToken, getBaseUrl } from './client'
import type { CronTask } from '../types/task'

export type DecisionScreenshotMode = 'off' | 'auto' | 'always'

export type DecisionSettings = {
  endpoint: string
  path: string
  hasApiKey: boolean
  timeoutMs: number
  screenshot: DecisionScreenshotMode
  maxCandidates: number
  maxQuestionsPerRequest: number
  minConfidence: number
  noneThreshold: number
  effectThreshold: number
  thinkMode: 'never' | 'auto' | 'always' | null
  gate: number | null
  thinkBudget: number | null
}

export type DecisionHealth = {
  reachable: boolean
  model: string | null
  kind: string | null
  images: boolean | null
  engine: string | null
  latencyMs: number
}

export type DecisionServiceError = {
  code: string
  message: string
}

export type DecisionStatus = {
  settings: DecisionSettings
  available: boolean
  health: DecisionHealth | null
  error: DecisionServiceError | null
  usesImages: boolean
}

export type DecisionSettingsPatch = {
  endpoint?: string
  path?: string
  apiKey?: string
  clearApiKey?: boolean
  timeoutMs?: number
  screenshot?: DecisionScreenshotMode
  maxCandidates?: number
  maxQuestionsPerRequest?: number
  minConfidence?: number
  noneThreshold?: number
  effectThreshold?: number
  thinkMode?: 'never' | 'auto' | 'always' | null
  gate?: number | null
  thinkBudget?: number | null
}

export type DecisionTestRun = {
  latencyMs: number
  choice: string | null
  choiceLabel: string | null
  confidence: number | null
  noneProbability: number | null
  correct: boolean
  present: number | null
}

export type DecisionTestResult = {
  ok: boolean
  health?: DecisionHealth
  model?: string | null
  runs?: DecisionTestRun[]
  medianLatencyMs?: number
  correct?: number
  total?: number
  error?: DecisionServiceError
}

export async function getDecisionStatus(): Promise<DecisionStatus> {
  return api.get<DecisionStatus>('/api/computer/decision')
}

export async function saveDecisionSettings(patch: DecisionSettingsPatch): Promise<DecisionStatus> {
  return api.put<DecisionStatus>('/api/computer/decision', patch)
}

export async function testDecisionService(): Promise<DecisionTestResult> {
  return api.post<DecisionTestResult>('/api/computer/decision/test', undefined, {
    timeout: 400_000,
  })
}

export type TaskTargetSpec = {
  text: string
  role?: string
}

export type ParsedTaskAction =
  | { kind: 'launch'; app: string }
  | { kind: 'open_url'; url: string }
  | { kind: 'switch_window'; target: string }
  | { kind: 'click'; target: TaskTargetSpec }
  | { kind: 'double_click'; target: TaskTargetSpec }
  | { kind: 'right_click'; target: TaskTargetSpec }
  | { kind: 'type'; text: string; target?: TaskTargetSpec }
  | { kind: 'key'; combo: string }
  | { kind: 'scroll'; direction: 'up' | 'down' | 'left' | 'right'; amount: number; target?: TaskTargetSpec }
  | { kind: 'drag'; from: TaskTargetSpec; to: TaskTargetSpec }
  | { kind: 'wait'; ms: number }
  | { kind: 'wait_for'; target: TaskTargetSpec; timeout_ms: number }
  | { kind: 'goal'; text: string; values: string[] }

export type ParsedTaskStep = {
  raw: string
  action: ParsedTaskAction
}

export type ParsedTask = {
  goal: string
  steps: ParsedTaskStep[]
  referenceImages: number
}

export type ComputerTaskAttachment = {
  name: string
  mime: string
  dataBase64?: string
  text?: string
}

export async function parseComputerTask(
  task: string,
  attachments: ComputerTaskAttachment[],
  values?: Record<string, string>,
): Promise<ParsedTask> {
  return api.post<ParsedTask>('/api/computer/task/parse', {
    task,
    attachments: attachments.map((a) => ({
      name: a.name,
      mime: a.mime,
      ...(a.dataBase64 ? { data_base64: a.dataBase64 } : {}),
      ...(a.text ? { text: a.text } : {}),
    })),
    ...(values && Object.keys(values).length > 0 ? { values } : {}),
  })
}

export async function stopComputerRun(runId: string): Promise<void> {
  await api.post('/api/computer/stop', { runId })
}

export type RecordingAnalysisSummary = {
  revision: number
  createdAt: number | null
  title: string
  intent: string
  intentConfidence: string
  stepCount: number
  approved: boolean
  narrationSourceUpdatedAt: number | null
}

export type RecordingSummary = {
  name: string
  task: string
  created_at: string
  step_count: number
  has_skill: boolean
  has_trace: boolean
  processed?: boolean
  has_narration?: boolean
  has_audio?: boolean
  has_analysis?: boolean
  has_automation?: boolean
  duration_ms?: number
  event_count?: number
  size_bytes?: number
  analysis?: RecordingAnalysisSummary | null
}

export async function listRecordings(): Promise<RecordingSummary[]> {
  const res = await api.get<{ recordings: RecordingSummary[] }>('/api/computer/recordings')
  return res.recordings ?? []
}

export type AnalysisStep = {
  id: string
  title: string
  detail: string
  startMs?: number
  endMs?: number
  apps: string[]
  evidence: string[]
  confidence: string
}

export type Analysis = {
  version: number
  sessionId: string
  revision: number
  createdAt: number
  narrationSourceUpdatedAt: number | null
  title: string
  intent: string
  intentConfidence: string
  intentRationale: string
  steps: AnalysisStep[]
  approved: boolean
}

export type SensitiveFinding = {
  category: string
  label: string
  severity: string
  source: string
  redactedValue: string
  snippet: string
  atMs: number | null
  occurrences: number
}

export type SensitiveReport = {
  sessionId: string
  scannedAt: number
  totalFindings: number
  highSeverityCount: number
  counts: Record<string, number>
  findings: SensitiveFinding[]
  images?: { framesBlurred: number; regionsBlurred: number }
}

export async function getAnalysis(
  name: string,
): Promise<{ analysis: Analysis | null; sensitiveReport: SensitiveReport | null }> {
  return api.get(`/api/computer/recordings/${encodeURIComponent(name)}/analysis`)
}

export async function saveAnalysis(
  name: string,
  patch: {
    title?: string
    intent?: string
    steps?: AnalysisStep[]
    approved?: boolean
  },
): Promise<Analysis> {
  const res = await api.put<{ ok: boolean; analysis: Analysis }>(
    `/api/computer/recordings/${encodeURIComponent(name)}/analysis`,
    patch,
  )
  return res.analysis
}

export async function getSensitiveReport(name: string): Promise<SensitiveReport | null> {
  const res = await api.get<{ report: SensitiveReport | null }>(
    `/api/computer/recordings/${encodeURIComponent(name)}/sensitive-report`,
  )
  return res.report ?? null
}

export async function transcribeRecording(name: string): Promise<number> {
  const res = await api.post<{ ok: boolean; segmentCount: number }>(
    `/api/computer/recordings/${encodeURIComponent(name)}/transcribe`,
  )
  return res.segmentCount ?? 0
}

export async function uploadAudioSegment(
  name: string,
  blob: Blob,
  params: { language: string; startEpoch: number; stopEpoch: number },
): Promise<void> {
  const query = new URLSearchParams({
    language: params.language,
    startEpoch: String(params.startEpoch),
    stopEpoch: String(params.stopEpoch),
  })
  const url = `${getBaseUrl()}/api/computer/recordings/${encodeURIComponent(name)}/audio?${query.toString()}`
  const headers: Record<string, string> = { 'Content-Type': 'application/octet-stream' }
  const token = getAuthToken()
  if (token) headers['X-Sen-Gateway-Token'] = token
  const res = await fetch(url, { method: 'POST', headers, body: blob })
  if (!res.ok) {
    throw new Error(`audio upload failed (${res.status})`)
  }
}

export type PrivacySettings = { advancedProtection: boolean }

export async function getPrivacySettings(): Promise<PrivacySettings> {
  return api.get('/api/computer/privacy')
}

export async function setPrivacySettings(advancedProtection: boolean): Promise<void> {
  await api.put('/api/computer/privacy', { advancedProtection })
}

export type BuildTarget = {
  architecture: string
  label: string
  kind: string
  placements: string[]
}

export async function listBuildTargets(): Promise<BuildTarget[]> {
  const res = await api.get<{ targets: BuildTarget[] }>('/api/computer/build-targets')
  return res.targets ?? []
}

export type DoctorReport = {
  platform: string
  recordingSupported: boolean
  decisionEndpoint: string
  decisionAvailable: boolean
  decisionModel: string | null
  decisionKind: string | null
  decisionImages: boolean | null
  decisionLatencyMs: number | null
  decisionError: DecisionServiceError | null
  accessibilityAvailable: boolean
  transcriptionConfigured: boolean
  realtimeVoiceConfigured?: boolean
  ttsConfigured?: boolean
  voiceControlEnabled?: boolean
  ocrAvailable: boolean
}

export async function getDoctor(): Promise<DoctorReport> {
  return api.get('/api/computer/doctor')
}

export async function exportDebugBundle(name: string, destDir: string): Promise<string> {
  const res = await api.post<{ ok: boolean; path: string }>(
    `/api/computer/recordings/${encodeURIComponent(name)}/export-debug`,
    { destDir },
  )
  return res.path
}

export async function deleteRecording(name: string): Promise<void> {
  await api.delete(`/api/computer/recordings/${encodeURIComponent(name)}`)
}

export async function renameRecording(name: string, newName: string): Promise<string> {
  const res = await api.post<{ ok: boolean; name: string }>(
    `/api/computer/recordings/${encodeURIComponent(name)}/rename`,
    { newName },
  )
  return res.name
}

export async function generateRecordingSkill(name: string): Promise<void> {
  await api.post(`/api/computer/recordings/${encodeURIComponent(name)}/generate`)
}

export type ElementDescriptorWire = {
  role: string
  name: string
  automationId?: string
  className?: string
  rect: { left: number; top: number; right: number; bottom: number }
  editable: boolean
  windowTitle?: string
  process?: string
}

export type RecordedStepWire = {
  index: number
  action_type: string
  x_norm?: number
  y_norm?: number
  to_x_norm?: number
  to_y_norm?: number
  x_abs?: number
  y_abs?: number
  to_x_abs?: number
  to_y_abs?: number
  value?: string
  amount?: number
  delay_ms: number
  screenshot_file?: string
  element_description?: string
  monitor?: unknown
  target?: ElementDescriptorWire
  parameter?: string
}

export type RecordingRunConfig = {
  loop_count: number
  interval_ms: number
}

export type SkillParameterWire = {
  id: string
  label: string
  defaultValue: string
  probability?: number
}

export type RecordingStepsResponse = {
  name: string
  task: string
  display_w: number
  display_h: number
  run_config: RecordingRunConfig | null
  steps: RecordedStepWire[]
  parameters?: SkillParameterWire[]
}

export async function getRecordingSteps(name: string): Promise<RecordingStepsResponse> {
  return api.get<RecordingStepsResponse>(
    `/api/computer/recordings/${encodeURIComponent(name)}/steps`,
  )
}

export async function saveRecordingSteps(
  name: string,
  steps: RecordedStepWire[],
  runConfig: { loopCount: number; intervalMs: number } | null,
): Promise<void> {
  await api.put(`/api/computer/recordings/${encodeURIComponent(name)}/steps`, {
    steps,
    runConfig,
  })
}

export type ComputerScheduleSpec = {
  mode: 'replay' | 'agent'
  recording?: string
  task?: string
  smart?: boolean
  values?: Record<string, string>
  loop_count?: number
  interval_ms?: number
  max_steps?: number
  step_delay_ms?: number
}

export type ComputerScheduleTrigger =
  | { triggerType: 'cron'; cron: string }
  | { triggerType: 'interval'; everyMs: number }
  | { triggerType: 'once'; runAt: string }
  | { triggerType: 'idle'; afterIdleMs: number }
  | { triggerType: 'session_end' }

export async function createComputerScheduledTask(
  name: string,
  trigger: ComputerScheduleTrigger,
  spec: ComputerScheduleSpec,
): Promise<CronTask> {
  const res = await api.post<{ task: CronTask }>('/api/scheduled-tasks', {
    name,
    type: 'computer',
    computer: spec,
    ...trigger,
  })
  return res.task
}
