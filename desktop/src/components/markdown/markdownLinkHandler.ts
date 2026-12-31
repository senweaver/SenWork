// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import {
  isExternalUrl,
  openExternalUrl,
  openFileReference,
  openLinkTarget,
  parseFileReference,
} from '../../lib/fileLinks'

type ActivationTarget =
  | { kind: 'link'; element: Element; href: string }
  | { kind: 'file'; element: Element; text: string }

type PointerLikeEvent = {
  target: EventTarget | null
  button: number
  defaultPrevented: boolean
  preventDefault: () => void
}

type KeyLikeEvent = {
  target: EventTarget | null
  key: string
  defaultPrevented: boolean
  preventDefault: () => void
}

function resolveTarget(target: EventTarget | null): ActivationTarget | null {
  const el =
    target instanceof Element
      ? target
      : target instanceof Node
        ? target.parentElement
        : null
  if (!el) return null
  const anchor = el.closest('a[href]')
  if (anchor) return { kind: 'link', element: anchor, href: anchor.getAttribute('href') ?? '' }
  const fileRef = el.closest('[data-file-ref]')
  if (fileRef) {
    return { kind: 'file', element: fileRef, text: fileRef.getAttribute('data-file-ref') ?? '' }
  }
  return null
}

function selectionInside(element: Element): boolean {
  const selection = typeof window !== 'undefined' ? window.getSelection() : null
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) return false
  if (selection.toString().length === 0) return false
  const anchor = selection.anchorNode
  return anchor !== null && element.contains(anchor)
}

function activate(resolved: ActivationTarget, workDir?: string | null): void {
  if (resolved.kind === 'file') {
    const ref = parseFileReference(resolved.text)
    if (ref) void openFileReference(ref, workDir)
    return
  }
  const href = resolved.href.trim()
  if (!href || href.startsWith('#')) return
  if (isExternalUrl(href)) {
    void openExternalUrl(href)
    return
  }
  void openLinkTarget(href, workDir)
}

export function handleMarkdownPointerActivation(
  event: PointerLikeEvent,
  workDir?: string | null,
): boolean {
  if (event.defaultPrevented) return false
  if (event.button !== 0 && event.button !== 1) return false
  const resolved = resolveTarget(event.target)
  if (!resolved) return false
  event.preventDefault()
  if (selectionInside(resolved.element)) return true
  activate(resolved, workDir)
  return true
}

export function handleMarkdownKeyActivation(
  event: KeyLikeEvent,
  workDir?: string | null,
): boolean {
  if (event.defaultPrevented) return false
  if (event.key !== 'Enter' && event.key !== ' ') return false
  const resolved = resolveTarget(event.target)
  if (!resolved || resolved.kind !== 'file') return false
  event.preventDefault()
  activate(resolved, workDir)
  return true
}
