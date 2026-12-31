// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { getAuthToken, getBaseUrl } from '../api/client'

const MAX_SPEECH_CHARS = 600
const MAX_QUEUE = 4

export type VoiceSpeakerHandlers = {
  onSpeakingChange?: (speaking: boolean) => void
  onError?: (message: string) => void
}

export async function synthesizeSpeech(text: string, voice?: string | null): Promise<Blob> {
  const headers: Record<string, string> = { 'Content-Type': 'application/json' }
  const token = getAuthToken()
  if (token) headers['X-Sen-Gateway-Token'] = token
  const controller = new AbortController()
  const timeout = window.setTimeout(() => controller.abort(), 45_000)
  try {
    const res = await fetch(`${getBaseUrl()}/api/computer/voice/tts`, {
      method: 'POST',
      headers,
      body: JSON.stringify({
        text: text.slice(0, MAX_SPEECH_CHARS),
        ...(voice ? { voice } : {}),
      }),
      signal: controller.signal,
    })
    if (!res.ok) {
      const body = (await res.json().catch(() => ({}))) as { error?: string }
      throw new Error(body.error || `speech synthesis failed (${res.status})`)
    }
    return await res.blob()
  } finally {
    window.clearTimeout(timeout)
  }
}

export class VoiceSpeaker {
  private queue: string[] = []
  private current: HTMLAudioElement | null = null
  private currentUrl: string | null = null
  private working = false
  private generation = 0

  constructor(private readonly handlers: VoiceSpeakerHandlers = {}) {}

  get speaking(): boolean {
    return this.current !== null || this.working
  }

  get playing(): boolean {
    return this.current !== null
  }

  speak(text: string): void {
    const trimmed = text.trim()
    if (!trimmed) return
    if (this.queue.length >= MAX_QUEUE) this.queue.shift()
    this.queue.push(trimmed)
    void this.pump()
  }

  interrupt(): void {
    this.generation += 1
    this.queue = []
    this.stopCurrent()
    this.working = false
    this.handlers.onSpeakingChange?.(false)
  }

  private stopCurrent(): void {
    const audio = this.current
    this.current = null
    if (audio) {
      try {
        audio.onended = null
        audio.onerror = null
        audio.pause()
        audio.src = ''
      } catch {

      }
    }
    if (this.currentUrl) {
      URL.revokeObjectURL(this.currentUrl)
      this.currentUrl = null
    }
  }

  private async pump(): Promise<void> {
    if (this.working) return
    this.working = true
    const generation = this.generation
    this.handlers.onSpeakingChange?.(true)
    try {
      while (this.queue.length > 0 && generation === this.generation) {
        const text = this.queue.shift()
        if (!text) continue
        let blob: Blob
        try {
          blob = await synthesizeSpeech(text)
        } catch (err) {
          this.handlers.onError?.(err instanceof Error ? err.message : String(err))
          continue
        }
        if (generation !== this.generation) return
        await this.play(blob, generation)
      }
    } finally {
      if (generation === this.generation) {
        this.working = false
        this.handlers.onSpeakingChange?.(false)
      }
    }
  }

  private play(blob: Blob, generation: number): Promise<void> {
    return new Promise((resolve) => {
      if (generation !== this.generation) {
        resolve()
        return
      }
      const url = URL.createObjectURL(blob)
      const audio = new Audio(url)
      this.current = audio
      this.currentUrl = url
      const done = () => {
        if (this.current === audio) this.stopCurrent()
        resolve()
      }
      audio.onended = done
      audio.onerror = () => {
        this.handlers.onError?.('audio playback failed')
        done()
      }
      audio.play().catch((err: unknown) => {
        this.handlers.onError?.(err instanceof Error ? err.message : String(err))
        done()
      })
    })
  }
}
