// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import { useTranslation } from '../../i18n'
import { getCategoryIcon, getToolCategory } from '../../utils/toolCategory'
import { extractCommand, extractPath, normalizeToolInput, truncate } from '../../utils/toolFormatters'

type Props = {
  toolName: string
  input: unknown
}

export function CommandPreviewCard({ toolName, input }: Props) {
  const t = useTranslation()
  const normalized = useMemo(() => normalizeToolInput(input), [input])
  const category = getToolCategory(toolName)
  const icon = getCategoryIcon(category)
  const command = extractCommand(normalized)
  const target = command || extractPath(normalized)
  const label = target ? target.replace(/\s+/g, ' ') : toolName

  return (
    <div className="mb-2 min-w-0 overflow-hidden rounded-lg border border-dashed border-[var(--color-outline)]/30 bg-[var(--color-surface-container-lowest)]/60 px-3 py-1.5">
      <div className="flex min-w-0 items-center gap-2">
        <span className="material-symbols-outlined shrink-0 text-[13px] text-[var(--color-outline)]">
          {icon}
        </span>
        <span className="shrink-0 text-[11px] font-medium text-[var(--color-text-tertiary)]">
          {t('tool.aboutToRun')}
        </span>
        <span className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-secondary)]" title={target || toolName}>
          {truncate(label, 240)}
        </span>
      </div>
    </div>
  )
}
