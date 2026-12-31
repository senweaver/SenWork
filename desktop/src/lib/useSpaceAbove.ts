// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useLayoutEffect, useState, type RefObject } from 'react'

function readTitlebarHeight(): number {
  if (typeof document === 'undefined') return 0
  const raw = getComputedStyle(document.documentElement).getPropertyValue('--titlebar-height')
  const value = Number.parseFloat(raw)
  return Number.isFinite(value) ? value : 0
}

export function useSpaceAbove(
  anchorRef: RefObject<HTMLElement | null>,
  enabled = true,
  margin = 16,
): number | null {
  const [space, setSpace] = useState<number | null>(null)

  useLayoutEffect(() => {
    if (!enabled) return
    const anchor = anchorRef.current
    if (!anchor) return
    const host =
      anchor.offsetParent instanceof HTMLElement ? anchor.offsetParent : anchor.parentElement
    if (!host) return
    let frame: number | null = null
    const compute = () => {
      frame = null
      const rect = host.getBoundingClientRect()
      const next = Math.max(0, Math.floor(rect.top - readTitlebarHeight() - margin))
      setSpace((prev) => (prev === next ? prev : next))
    }
    const schedule = () => {
      if (frame !== null) return
      frame = requestAnimationFrame(compute)
    }
    compute()
    window.addEventListener('resize', schedule)
    const observer = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(schedule) : null
    observer?.observe(host)
    return () => {
      window.removeEventListener('resize', schedule)
      observer?.disconnect()
      if (frame !== null) cancelAnimationFrame(frame)
    }
  }, [anchorRef, enabled, margin])

  return enabled ? space : null
}
