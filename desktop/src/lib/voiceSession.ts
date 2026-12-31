// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { getBaseUrl, withAuthToken } from '../api/client'
import { VOICE_SAMPLE_RATE } from './voiceCapture'

export type VoiceSessionEvent =
  | { type: 'ready' }
  | { type: 'partial'; text: string; beginMs?: number }
  | { type: 'final'; text: string; beginMs?: number; endMs?: number }
  | { type: 'segment'; durationMs: number }
  | { type: 'warning'; code: string; message: string }
  | { type: 'error'; code: string; message: string }
  | { type: 'closed' }

export type VoiceSessionOptions = {
  continuous: boolean
  onEvent: (event: VoiceSessionEvent) => void
}

const OPEN_TIMEOUT_MS = 12_000
const MAX_BUFFERED_FRAMES = 100

function genSessionId(): string {
  const random =
    typeof crypto !== 'undefined' && 'randomUUID' in crypto
      ? crypto.randomUUID()
      : `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`
  return `voice-${random}`
}

export class VoiceSession {
  private socket: WebSocket | null = null
  private ready = false
  private closed = false
  private finishRequested = false
  private buffered: ArrayBuffer[] = []
  private openTimer: number | null = null
  readonly id = genSessionId()

  constructor(private readonly options: VoiceSessionOptions) {}

  get isOpen(): boolean {
    return this.socket !== null && !this.closed
  }

  get isReady(): boolean {
    return this.ready && this.isOpen
  }

  open(): void {
    if (this.socket || this.closed) return
    const url = withAuthToken(
      `${getBaseUrl().replace(/^http/, 'ws')}/ws/computer-voice/${this.id}`,
    )
    let socket: WebSocket
    try {
      socket = new WebSocket(url)
    } catch (err) {
      this.emit({
        type: 'error',
        code: 'ConnectionFailed',
        message: err instanceof Error ? err.message : String(err),
      })
      this.finish()
      return
    }
    socket.binaryType = 'arraybuffer'
    this.socket = socket
    this.openTimer = window.setTimeout(() => {
      if (!this.ready && !this.closed) {
        this.emit({
          type: 'error',
          code: 'StartTimeout',
          message: 'voice session did not become ready in time',
        })
        this.cancel()
      }
    }, OPEN_TIMEOUT_MS)

    socket.onopen = () => {
      if (this.socket !== socket) return
      socket.send(
        JSON.stringify({
          type: 'start',
          sampleRate: VOICE_SAMPLE_RATE,
          continuous: this.options.continuous,
        }),
      )
      this.flushBuffered(socket)
      if (this.finishRequested) this.sendFinish(socket)
    }
    socket.onmessage = (event) => {
      if (this.socket !== socket) return
      if (typeof event.data !== 'string') return
      let payload: VoiceSessionEvent
      try {
        payload = JSON.parse(event.data) as VoiceSessionEvent
      } catch {
        return
      }
      if (payload.type === 'ready') {
        this.ready = true
        this.clearOpenTimer()
        this.flushBuffered(socket)
      }
      this.emit(payload)
      if (payload.type === 'closed' || payload.type === 'error') {
        this.teardown()
      }
    }
    socket.onerror = () => {
      if (this.socket !== socket) return
    }
    socket.onclose = () => {
      if (this.socket !== socket) return
      const wasClosed = this.closed
      this.teardown()
      if (!wasClosed) this.emit({ type: 'closed' })
    }
  }

  sendAudio(frame: ArrayBuffer): void {
    if (this.closed || this.finishRequested) return
    const socket = this.socket
    if (!socket) return
    if (socket.readyState !== WebSocket.OPEN) {
      if (this.buffered.length < MAX_BUFFERED_FRAMES) this.buffered.push(frame)
      return
    }
    try {
      socket.send(frame)
    } catch {

    }
  }

  finish(): void {
    const socket = this.socket
    if (!socket || this.closed || this.finishRequested) return
    this.finishRequested = true
    if (socket.readyState === WebSocket.OPEN) {
      this.flushBuffered(socket)
      this.sendFinish(socket)
      return
    }
    if (socket.readyState === WebSocket.CONNECTING && this.buffered.length > 0) {
      return
    }
    this.cancel()
  }

  private flushBuffered(socket: WebSocket): void {
    if (this.buffered.length === 0) return
    const frames = this.buffered
    this.buffered = []
    for (const frame of frames) {
      if (socket.readyState !== WebSocket.OPEN) break
      try {
        socket.send(frame)
      } catch {
        break
      }
    }
  }

  private sendFinish(socket: WebSocket): void {
    try {
      socket.send(JSON.stringify({ type: 'finish' }))
    } catch {

    }
  }

  cancel(): void {
    const socket = this.socket
    if (socket && socket.readyState === WebSocket.OPEN) {
      try {
        socket.send(JSON.stringify({ type: 'cancel' }))
      } catch {

      }
    }
    const wasClosed = this.closed
    this.teardown()
    if (!wasClosed) this.emit({ type: 'closed' })
  }

  private emit(event: VoiceSessionEvent): void {
    try {
      this.options.onEvent(event)
    } catch (err) {
      console.warn('[voice] session handler failed', err)
    }
  }

  private clearOpenTimer(): void {
    if (this.openTimer !== null) {
      window.clearTimeout(this.openTimer)
      this.openTimer = null
    }
  }

  private teardown(): void {
    this.closed = true
    this.ready = false
    this.buffered = []
    this.clearOpenTimer()
    const socket = this.socket
    this.socket = null
    if (socket) {
      socket.onopen = null
      socket.onmessage = null
      socket.onerror = null
      socket.onclose = null
      try {
        if (
          socket.readyState === WebSocket.OPEN ||
          socket.readyState === WebSocket.CONNECTING
        ) {
          socket.close()
        }
      } catch {

      }
    }
  }
}
