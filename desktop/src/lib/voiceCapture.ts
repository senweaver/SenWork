// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

export const VOICE_SAMPLE_RATE = 16_000
const FRAME_SAMPLES = 1600
const WORKLET_URL = '/voice-capture-worklet.js'
const WORKLET_NAME = 'voice-capture-processor'

export type VoiceCaptureHandlers = {
  onFrame: (pcm: ArrayBuffer) => void
  onLevel?: (rms: number) => void
  onEnded?: (reason: 'device-lost' | 'error') => void
}

export type VoiceCaptureOptions = {
  deviceId?: string | null
}

export class VoiceCaptureError extends Error {
  constructor(
    public code: 'unsupported' | 'permission-denied' | 'not-found' | 'busy' | 'failed',
    message: string,
  ) {
    super(message)
    this.name = 'VoiceCaptureError'
  }
}

export function classifyMediaError(err: unknown): VoiceCaptureError {
  const name = err instanceof Error ? err.name : ''
  const message = err instanceof Error ? err.message : String(err)
  switch (name) {
    case 'NotAllowedError':
    case 'SecurityError':
      return new VoiceCaptureError('permission-denied', message)
    case 'NotFoundError':
    case 'OverconstrainedError':
      return new VoiceCaptureError('not-found', message)
    case 'NotReadableError':
    case 'AbortError':
      return new VoiceCaptureError('busy', message)
    default:
      return new VoiceCaptureError('failed', message)
  }
}

function createCaptureGraph(stream: MediaStream): {
  context: AudioContext
  source: MediaStreamAudioSourceNode
} {
  try {
    const context = new AudioContext({ sampleRate: VOICE_SAMPLE_RATE })
    try {
      return { context, source: context.createMediaStreamSource(stream) }
    } catch (err) {
      void context.close().catch(() => {})
      throw err
    }
  } catch {
    const context = new AudioContext()
    return { context, source: context.createMediaStreamSource(stream) }
  }
}

function downsampleFloat(input: Float32Array, ratio: number, state: { position: number }) {
  const out: number[] = []
  let index = state.position
  const last = input.length - 1
  while (index < last) {
    const base = Math.floor(index)
    const frac = index - base
    const a = input[base] ?? 0
    const b = input[base + 1] ?? a
    out.push(a + (b - a) * frac)
    index += ratio
  }
  state.position = index - input.length
  if (state.position < 0) state.position = 0
  return out
}

export class VoiceCapture {
  private context: AudioContext | null = null
  private stream: MediaStream | null = null
  private source: MediaStreamAudioSourceNode | null = null
  private worklet: AudioWorkletNode | null = null
  private processor: ScriptProcessorNode | null = null
  private sink: GainNode | null = null
  private stopped = false

  constructor(private readonly handlers: VoiceCaptureHandlers) {}

  get active(): boolean {
    return this.stream !== null && !this.stopped
  }

  async start(options: VoiceCaptureOptions = {}): Promise<void> {
    if (typeof navigator === 'undefined' || !navigator.mediaDevices?.getUserMedia) {
      throw new VoiceCaptureError('unsupported', 'getUserMedia is not available')
    }
    this.stopped = false
    const constraints: MediaTrackConstraints = {
      channelCount: 1,
      echoCancellation: true,
      noiseSuppression: true,
      autoGainControl: true,
    }
    if (options.deviceId) constraints.deviceId = { exact: options.deviceId }
    let stream: MediaStream
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: constraints })
    } catch (err) {
      if (options.deviceId) {
        try {
          stream = await navigator.mediaDevices.getUserMedia({
            audio: { ...constraints, deviceId: undefined },
          })
        } catch (fallbackErr) {
          throw classifyMediaError(fallbackErr)
        }
      } else {
        throw classifyMediaError(err)
      }
    }
    if (this.stopped) {
      stream.getTracks().forEach((track) => track.stop())
      return
    }
    this.stream = stream
    for (const track of stream.getAudioTracks()) {
      track.addEventListener('ended', () => {
        if (!this.stopped) {
          this.stop()
          this.handlers.onEnded?.('device-lost')
        }
      })
    }

    const { context, source } = createCaptureGraph(stream)
    this.context = context
    if (context.state === 'suspended') {
      await context.resume().catch(() => {})
    }
    this.source = source
    const sink = context.createGain()
    sink.gain.value = 0
    this.sink = sink
    sink.connect(context.destination)

    const workletReady = await this.tryWorklet(context)
    if (workletReady) {
      source.connect(workletReady)
      workletReady.connect(sink)
      return
    }
    this.startScriptProcessor(context, source, sink)
  }

  private async tryWorklet(context: AudioContext): Promise<AudioWorkletNode | null> {
    if (!context.audioWorklet) return null
    try {
      await context.audioWorklet.addModule(WORKLET_URL)
      const node = new AudioWorkletNode(context, WORKLET_NAME, {
        numberOfInputs: 1,
        numberOfOutputs: 1,
        channelCount: 1,
        channelCountMode: 'explicit',
      })
      node.port.onmessage = (event: MessageEvent) => {
        if (this.stopped) return
        const data = event.data as { type?: string; buffer?: ArrayBuffer; rms?: number }
        if (data?.type === 'frame' && data.buffer) {
          this.handlers.onFrame(data.buffer)
          if (typeof data.rms === 'number') this.handlers.onLevel?.(data.rms)
        }
      }
      this.worklet = node
      return node
    } catch (err) {
      console.warn('[voice] AudioWorklet unavailable, falling back to ScriptProcessor', err)
      return null
    }
  }

  private startScriptProcessor(
    context: AudioContext,
    source: MediaStreamAudioSourceNode,
    sink: GainNode,
  ) {
    const processor = context.createScriptProcessor(4096, 1, 1)
    const ratio = context.sampleRate / VOICE_SAMPLE_RATE
    const resampleState = { position: 0 }
    let frame = new Int16Array(FRAME_SAMPLES)
    let fill = 0
    let sumSquares = 0
    let count = 0
    processor.onaudioprocess = (event) => {
      if (this.stopped) return
      const input = event.inputBuffer.getChannelData(0)
      const samples = downsampleFloat(input, ratio, resampleState)
      for (const value of samples) {
        const clamped = Math.max(-1, Math.min(1, value))
        frame[fill++] = clamped < 0 ? clamped * 0x8000 : clamped * 0x7fff
        sumSquares += clamped * clamped
        count += 1
        if (fill >= FRAME_SAMPLES) {
          this.handlers.onFrame(frame.buffer)
          this.handlers.onLevel?.(count > 0 ? Math.sqrt(sumSquares / count) : 0)
          frame = new Int16Array(FRAME_SAMPLES)
          fill = 0
          sumSquares = 0
          count = 0
        }
      }
    }
    source.connect(processor)
    processor.connect(sink)
    this.processor = processor
  }

  stop(): void {
    this.stopped = true
    try {
      this.worklet?.port.close()
      this.worklet?.disconnect()
    } catch {

    }
    try {
      if (this.processor) {
        this.processor.onaudioprocess = null
        this.processor.disconnect()
      }
    } catch {

    }
    try {
      this.source?.disconnect()
      this.sink?.disconnect()
    } catch {

    }
    this.worklet = null
    this.processor = null
    this.source = null
    this.sink = null
    if (this.stream) {
      this.stream.getTracks().forEach((track) => track.stop())
      this.stream = null
    }
    const context = this.context
    this.context = null
    if (context) {
      void context.close().catch(() => {})
    }
  }
}

export async function listAudioInputs(): Promise<Array<{ deviceId: string; label: string }>> {
  if (typeof navigator === 'undefined' || !navigator.mediaDevices?.enumerateDevices) return []
  try {
    const devices = await navigator.mediaDevices.enumerateDevices()
    return devices
      .filter((d) => d.kind === 'audioinput')
      .map((d, index) => ({
        deviceId: d.deviceId,
        label: d.label || `Microphone ${index + 1}`,
      }))
  } catch {
    return []
  }
}
