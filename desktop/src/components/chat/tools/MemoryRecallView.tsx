// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { ToolResultBlock } from '../ToolResultBlock'
import { extractQuery, truncate } from '../../../utils/toolFormatters'
import { MetaRows } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

export function MemoryRecallHeader({ input }: ToolViewProps) {
  const t = useTranslation()
  const query = extractQuery(input)
  return (
    <span
      className={`min-w-0 flex-1 truncate font-[var(--font-mono)] text-[12px] ${query ? 'text-[var(--color-text-primary)]' : 'italic text-[var(--color-text-tertiary)]'}`}
      title={query || undefined}
    >
      {query ? truncate(query.replace(/\s+/g, ' '), 200) : t('tool.memory.fallback')}
    </span>
  )
}

function MemoryRecallDetailView({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const query = extractQuery(input)
  return (
    <div className="min-w-0 space-y-2">
      {query && <MetaRows rows={[{ label: t('tool.meta.query'), value: query, multiline: true }]} />}
      {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} maxLines={16} />}
    </div>
  )
}

export const MemoryRecallDetail = withToolLinkScope(MemoryRecallDetailView)
