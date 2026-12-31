// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

type ComposerFocusHandler = () => void

let activeHandler: ComposerFocusHandler | null = null

export function registerComposerFocus(handler: ComposerFocusHandler): () => void {
  activeHandler = handler
  return () => {
    if (activeHandler === handler) activeHandler = null
  }
}

export function focusChatComposer(): boolean {
  if (!activeHandler) return false
  activeHandler()
  return true
}
