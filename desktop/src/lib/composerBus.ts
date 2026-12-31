// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

export const COMPOSER_FILL_EVENT = 'sen:composer-fill'

export type ComposerFillDetail = { text: string; append?: boolean; hiddenPrompt?: string }

let pendingFill: ComposerFillDetail | null = null

export function fillComposer(text: string, options?: { append?: boolean; hiddenPrompt?: string }): void {
  if (typeof window === 'undefined') return
  const detail = { text, append: options?.append, hiddenPrompt: options?.hiddenPrompt }
  pendingFill = detail
  window.dispatchEvent(new CustomEvent<ComposerFillDetail>(COMPOSER_FILL_EVENT, { detail }))
}

export function takePendingFill(): ComposerFillDetail | null {
  const detail = pendingFill
  pendingFill = null
  return detail
}
