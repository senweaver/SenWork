import { useEffect, useRef, type KeyboardEvent } from 'react'

export function activateMinimalButton(event: KeyboardEvent<HTMLElement>) {
  if (event.target !== event.currentTarget || event.nativeEvent.isComposing) return
  if (event.key !== 'Enter' && event.key !== ' ') return
  event.preventDefault()
  event.stopPropagation()
  if (!event.repeat) event.currentTarget.click()
}

export function handleMinimalMenuTrigger(event: KeyboardEvent<HTMLElement>, open: () => void) {
  if (event.target !== event.currentTarget || event.nativeEvent.isComposing) return
  if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10') || event.key === 'ArrowDown') {
    event.preventDefault()
    if (!event.repeat) open()
    return
  }
  activateMinimalButton(event)
}

export function navigateMinimalMenu(event: KeyboardEvent<HTMLDivElement>) {
  if (event.defaultPrevented || event.nativeEvent.isComposing || event.target instanceof HTMLInputElement) return
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return
  const rows = Array.from(event.currentTarget.querySelectorAll<HTMLElement>('button:enabled'))
  if (!rows.length) return
  event.preventDefault()
  const index = rows.findIndex((row) => row === document.activeElement)
  const next = event.key === 'Home' ? 0 : event.key === 'End' ? rows.length - 1 :
    event.key === 'ArrowDown' ? (index + 1) % rows.length :
      index <= 0 ? rows.length - 1 : index - 1
  rows[next]?.focus()
}

export function useMinimalMenu(onClose: () => void, onHeightChange: (height: number) => void) {
  const panelRef = useRef<HTMLDivElement>(null)
  const contentsRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    const panel = panelRef.current
    const contents = contentsRef.current
    if (!panel || !contents) return
    const report = () => {
      const height = Math.ceil(contents.getBoundingClientRect().height + panel.offsetHeight - panel.clientHeight)
      if (height > 0) onHeightChange(height)
    }
    const observer = new ResizeObserver(report)
    observer.observe(contents)
    report()
    return () => observer.disconnect()
  }, [onHeightChange])

  useEffect(() => {
    const panel = panelRef.current
    if (!panel) return
    const trigger = document.querySelector<HTMLElement>('[data-minimal-trigger]')
    const focusFrame = requestAnimationFrame(() => {
      panel.querySelector<HTMLElement>('button:enabled')?.focus({ preventScroll: true })
    })
    const onPointerDown = (event: PointerEvent) => {
      if (event.target instanceof Node && !panel.contains(event.target)) onClose()
    }
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return
      event.preventDefault()
      trigger?.focus({ preventScroll: true })
      onClose()
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      cancelAnimationFrame(focusFrame)
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
      if (document.hasFocus() && document.activeElement === document.body) trigger?.focus({ preventScroll: true })
    }
  }, [onClose])

  return { panelRef, contentsRef }
}
