// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

export type VoiceCue = 'start' | 'stop' | 'sent' | 'error'

type Tone = { frequency: number; offsetMs: number; durationMs: number; gain?: number }

const CUES: Record<VoiceCue, Tone[]> = {
  start: [
    { frequency: 660, offsetMs: 0, durationMs: 70 },
    { frequency: 880, offsetMs: 80, durationMs: 90 },
  ],
  stop: [
    { frequency: 880, offsetMs: 0, durationMs: 70 },
    { frequency: 660, offsetMs: 80, durationMs: 90 },
  ],
  sent: [
    { frequency: 990, offsetMs: 0, durationMs: 60 },
    { frequency: 990, offsetMs: 90, durationMs: 60 },
  ],
  error: [{ frequency: 220, offsetMs: 0, durationMs: 220, gain: 0.12 }],
}

let context: AudioContext | null = null

function audioContext(): AudioContext | null {
  if (typeof window === 'undefined') return null
  const Ctor = window.AudioContext
  if (!Ctor) return null
  if (!context) {
    try {
      context = new Ctor()
    } catch {
      return null
    }
  }
  if (context.state === 'suspended') {
    void context.resume().catch(() => undefined)
  }
  return context
}

export function playVoiceCue(cue: VoiceCue): void {
  const ctx = audioContext()
  if (!ctx) return
  const now = ctx.currentTime
  for (const tone of CUES[cue]) {
    const oscillator = ctx.createOscillator()
    const gain = ctx.createGain()
    const start = now + tone.offsetMs / 1000
    const end = start + tone.durationMs / 1000
    const peak = tone.gain ?? 0.08
    oscillator.type = 'sine'
    oscillator.frequency.setValueAtTime(tone.frequency, start)
    gain.gain.setValueAtTime(0.0001, start)
    gain.gain.exponentialRampToValueAtTime(peak, start + 0.012)
    gain.gain.exponentialRampToValueAtTime(0.0001, end)
    oscillator.connect(gain)
    gain.connect(ctx.destination)
    oscillator.start(start)
    oscillator.stop(end + 0.02)
    oscillator.onended = () => {
      oscillator.disconnect()
      gain.disconnect()
    }
  }
}
