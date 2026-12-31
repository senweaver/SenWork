// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

const QUIET_MS = 160

let lastActivityAt = 0
let chatScroller: HTMLElement | null = null
let sizeObserver: ResizeObserver | null = null
let lastWidth = 0
let lastHeight = 0
let following = true

type WidthListener = (width: number) => void
type HeightListener = (height: number, previousHeight: number) => void
const widthListeners = new Set<WidthListener>()
const heightListeners = new Set<HeightListener>()

export function notifyScrollActivity(): void {
  lastActivityAt = performance.now()
}

export function isScrollActive(): boolean {
  return performance.now() - lastActivityAt < QUIET_MS
}

function emitSize(el: HTMLElement): void {
  const w = Math.round(el.clientWidth)
  if (w > 0 && w !== lastWidth) {
    lastWidth = w
    for (const listener of widthListeners) listener(w)
  }
  const h = Math.round(el.clientHeight)
  if (h > 0 && h !== lastHeight) {
    const previous = lastHeight
    lastHeight = h
    if (previous > 0) {
      for (const listener of heightListeners) listener(h, previous)
    }
  }
}

export function registerChatScroller(el: HTMLElement | null): void {
  if (el === null && chatScroller === null) return
  chatScroller = el
  if (sizeObserver) {
    sizeObserver.disconnect()
    sizeObserver = null
  }
  lastHeight = 0
  if (el && typeof ResizeObserver !== 'undefined') {
    emitSize(el)
    sizeObserver = new ResizeObserver(() => emitSize(el))
    sizeObserver.observe(el)
  }
}

export function unregisterChatScroller(el: HTMLElement): void {
  if (chatScroller === el) registerChatScroller(null)
}

export function getChatScroller(): HTMLElement | null {
  return chatScroller
}

export function getChatScrollerRootFor(el: Element | null): HTMLElement | null {
  if (!el || !chatScroller) return null
  return chatScroller !== el && chatScroller.contains(el) ? chatScroller : null
}

export function onChatScrollerWidthChange(listener: WidthListener): () => void {
  widthListeners.add(listener)
  if (lastWidth > 0) listener(lastWidth)
  return () => {
    widthListeners.delete(listener)
  }
}

export function onChatScrollerHeightChange(listener: HeightListener): () => void {
  heightListeners.add(listener)
  return () => {
    heightListeners.delete(listener)
  }
}

export function setChatFollowing(value: boolean): void {
  following = value
}

export function isChatFollowing(): boolean {
  return chatScroller !== null && following
}

export function isNearChatTop(px: number): boolean {
  return chatScroller !== null && chatScroller.scrollTop < px
}

export function isNearChatBottom(px: number): boolean {
  if (!chatScroller) return false
  return chatScroller.scrollHeight - chatScroller.scrollTop - chatScroller.clientHeight <= px
}

export function runWhenScrollQuiet(
  cb: () => void,
  checkMs = 120,
  maxWaitMs = 400,
): () => void {
  if (!isScrollActive() || isNearChatTop(600)) {
    cb()
    return () => {}
  }
  const started = performance.now()
  const timer = window.setInterval(() => {
    if (
      !isScrollActive() ||
      isNearChatTop(600) ||
      performance.now() - started >= maxWaitMs
    ) {
      window.clearInterval(timer)
      cb()
    }
  }, checkMs)
  return () => window.clearInterval(timer)
}

export function waitForScrollQuiet(maxWaitMs: number): Promise<number> {
  if (!isScrollActive() || isNearChatTop(600)) return Promise.resolve(0)
  const started = performance.now()
  return new Promise((resolve) => {
    const timer = window.setInterval(() => {
      const waited = performance.now() - started
      if (!isScrollActive() || isNearChatTop(600) || waited >= maxWaitMs) {
        window.clearInterval(timer)
        resolve(Math.round(waited))
      }
    }, 90)
  })
}
