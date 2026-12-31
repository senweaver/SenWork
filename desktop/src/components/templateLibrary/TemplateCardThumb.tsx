// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { TemplateItem } from '../../api/templateLibrary'
import { TemplateCover } from './TemplateCover'

const THUMB_LOGICAL_W = 1200
const THUMB_LOGICAL_H = 750

export function TemplateCardThumb({ item }: { item: TemplateItem }) {
  return (
    <div
      aria-hidden
      className="pointer-events-none relative w-full select-none overflow-hidden rounded-md border border-[var(--color-border)] bg-white"
      style={{ aspectRatio: `${THUMB_LOGICAL_W} / ${THUMB_LOGICAL_H}` }}
    >
      <TemplateCover item={item} />
    </div>
  )
}
