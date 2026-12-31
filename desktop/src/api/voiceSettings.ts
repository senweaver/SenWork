// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api } from './client'

export type VoiceInteractionMode = 'push_to_talk' | 'continuous'

export type VoiceEngine = 'streaming' | 'chunked'

export type VoiceSecretSummary = {
  apiKeySet: boolean
  apiKeyHint: string | null
  apiKeyFromEnv: boolean
}

export type VoiceAliyunSttSettings = VoiceSecretSummary & {
  apiUrl: string
  batchApiUrl: string
  workspaceId: string | null
  realtimeModel: string
  batchModel: string
  languageHints: string[]
  vocabularyId: string | null
  disfluencyRemoval: boolean
}

export type VoiceGroqSttSettings = VoiceSecretSummary & {
  apiUrl: string
  model: string
}

export type VoiceOpenAiSttSettings = VoiceSecretSummary & {
  model: string
  realtimeModel: string
  apiUrl: string
  realtimeUrl: string
}

export type VoiceDeepgramSttSettings = VoiceSecretSummary & {
  model: string
  language: string | null
  apiUrl: string
}

export type VoiceGoogleSttSettings = VoiceSecretSummary & {
  languageCode: string
}

export type VoiceLocalWhisperSettings = {
  url: string
  bearerTokenSet: boolean
  bearerTokenHint: string | null
  realtimeUrl: string | null
  model: string | null
}

export type VoiceAliyunTtsSettings = VoiceSecretSummary & {
  apiUrl: string
  workspaceId: string | null
  model: string
  voice: string
  format: string
  sampleRate: number
  voices: string[]
}

export type VoiceControlSettings = {
  enabled: boolean
  interactionMode: VoiceInteractionMode
  autoSend: boolean
  confirmDelayMs: number
  idleTimeoutSecs: number
  sentenceSilenceMs: number
  soundCues: boolean
  announceCallUser: boolean
  announceFinished: boolean
  announceError: boolean
  inputDeviceId: string | null
}

export type VoiceCapabilities = {
  realtimeReady: boolean
  streaming: boolean
  engine: VoiceEngine
  batchReady: boolean
  ttsReady: boolean
  streamingProviders: string[]
  languageHints: string[]
  hotkey: string
}

export type VoiceSettings = {
  transcription: {
    enabled: boolean
    provider: string
    providers: string[]
    language: string | null
    aliyun: VoiceAliyunSttSettings
    groq: VoiceGroqSttSettings
    openai: VoiceOpenAiSttSettings
    deepgram: VoiceDeepgramSttSettings
    assemblyai: VoiceSecretSummary
    google: VoiceGoogleSttSettings
    localWhisper: VoiceLocalWhisperSettings
  }
  tts: {
    enabled: boolean
    provider: string
    providers: string[]
    aliyun: VoiceAliyunTtsSettings
  }
  control: VoiceControlSettings
  capabilities: VoiceCapabilities
}

export type VoiceSettingsUpdate = {
  transcription?: {
    enabled?: boolean
    provider?: string
    language?: string | null
    aliyun?: {
      apiKey?: string | null
      apiUrl?: string
      batchApiUrl?: string
      workspaceId?: string | null
      realtimeModel?: string
      batchModel?: string
      languageHints?: string[]
      vocabularyId?: string | null
      disfluencyRemoval?: boolean
    }
    groq?: {
      apiKey?: string | null
      apiUrl?: string | null
      model?: string | null
    }
    openai?: {
      apiKey?: string | null
      model?: string | null
      realtimeModel?: string | null
      apiUrl?: string | null
      realtimeUrl?: string | null
    }
    deepgram?: {
      apiKey?: string | null
      model?: string | null
      language?: string | null
      apiUrl?: string | null
    }
    assemblyai?: {
      apiKey?: string | null
    }
    google?: {
      apiKey?: string | null
      languageCode?: string | null
    }
    localWhisper?: {
      url?: string | null
      bearerToken?: string | null
      realtimeUrl?: string | null
      model?: string | null
    }
  }
  tts?: {
    enabled?: boolean
    provider?: string
    aliyun?: {
      apiKey?: string | null
      shareTranscriptionKey?: boolean
      apiUrl?: string
      workspaceId?: string | null
      model?: string
      voice?: string
      format?: string
      sampleRate?: number
    }
  }
  control?: Partial<VoiceControlSettings>
}

export type VoiceTestTarget = 'asr' | 'tts'

export type VoiceTestResult = {
  ok: boolean
  target?: VoiceTestTarget
  provider?: string
  engine?: VoiceEngine
  latencyMs?: number
  bytes?: number
  error?: string
}

export function getVoiceSettings() {
  return api.get<VoiceSettings>('/api/voice-settings')
}

export function updateVoiceSettings(update: VoiceSettingsUpdate) {
  return api.put<VoiceSettings>('/api/voice-settings', update)
}

export function testVoiceSettings(
  target: VoiceTestTarget,
  draft: VoiceSettingsUpdate = {},
) {
  return api.post<VoiceTestResult>(
    '/api/voice-settings/test',
    { ...draft, target },
    { timeout: 45_000 },
  )
}
