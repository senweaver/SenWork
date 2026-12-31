// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaverCoding
// Licensed under the MIT License.

const TARGET_RATE = 16000
const FRAME_SAMPLES = 1600

class VoiceCaptureProcessor extends AudioWorkletProcessor {
  constructor() {
    super()
    this.ratio = sampleRate / TARGET_RATE
    this.position = 0
    this.frame = new Int16Array(FRAME_SAMPLES)
    this.frameFill = 0
    this.carry = new Float32Array(0)
    this.sumSquares = 0
    this.sumCount = 0
  }

  pushSample(value) {
    const clamped = value > 1 ? 1 : value < -1 ? -1 : value
    this.frame[this.frameFill++] = clamped < 0 ? clamped * 0x8000 : clamped * 0x7fff
    this.sumSquares += clamped * clamped
    this.sumCount += 1
    if (this.frameFill >= FRAME_SAMPLES) {
      const buffer = this.frame.buffer.slice(0)
      const rms = this.sumCount > 0 ? Math.sqrt(this.sumSquares / this.sumCount) : 0
      this.port.postMessage({ type: 'frame', buffer, rms }, [buffer])
      this.frameFill = 0
      this.sumSquares = 0
      this.sumCount = 0
    }
  }

  process(inputs) {
    const channels = inputs[0]
    if (!channels || channels.length === 0) return true
    const mono = channels[0]
    if (!mono || mono.length === 0) return true

    const merged = new Float32Array(this.carry.length + mono.length)
    merged.set(this.carry, 0)
    merged.set(mono, this.carry.length)

    let index = this.position
    const last = merged.length - 1
    while (index < last) {
      const base = Math.floor(index)
      const frac = index - base
      const a = merged[base]
      const b = merged[base + 1]
      this.pushSample(a + (b - a) * frac)
      index += this.ratio
    }
    const consumed = Math.floor(index)
    this.position = index - consumed
    this.carry = merged.subarray(Math.min(consumed, merged.length)).slice()
    return true
  }
}

registerProcessor('voice-capture-processor', VoiceCaptureProcessor)
