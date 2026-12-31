// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { CodeViewer } from '../CodeViewer'
import { ToolResultBlock } from '../ToolResultBlock'
import { inputString, stringifyInput } from '../../../utils/toolFormatters'
import { MetaRows, type MetaRow } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

const FROM_KEYS = ['from', 'previous', 'old', 'old_model', 'source'] as const
const TO_KEYS = ['to', 'next', 'new', 'new_model', 'target', 'model'] as const

export function ModelHeader({ toolName, input }: ToolViewProps) {
  const from = inputString(input, FROM_KEYS)
  const to = inputString(input, TO_KEYS)
  const provider = inputString(input, ['provider', 'vendor'])
  const action = inputString(input, ['action', 'op', 'method', 'kind'])
  if (from && to) {
    return (
      <span className="flex min-w-0 flex-1 items-baseline gap-1.5 text-[12px] text-[var(--color-text-secondary)]" title={`${from} → ${to}`}>
        <span className="min-w-0 max-w-[45%] truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]">{from}</span>
        <span className="shrink-0 text-[11px] text-[var(--color-text-tertiary)]">→</span>
        <span className="min-w-0 max-w-[45%] truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]">{to}</span>
      </span>
    )
  }
  const label = [action, provider, to].filter(Boolean).join(' · ') || toolName
  return (
    <span className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={label}>
      {label}
    </span>
  )
}

function ModelDetailView({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const from = inputString(input, FROM_KEYS)
  const to = inputString(input, TO_KEYS)
  const provider = inputString(input, ['provider', 'vendor'])
  const reason = inputString(input, ['reason', 'why'])
  const inputJson = useMemo(() => stringifyInput(input), [input])
  const rows: MetaRow[] = []
  if (from || to) rows.push({ label: t('tool.meta.swap'), value: `${from || '—'} → ${to || '—'}` })
  if (provider) rows.push({ label: t('tool.meta.provider'), value: provider })
  if (reason) rows.push({ label: t('tool.meta.reason'), value: reason, multiline: true, mono: false })

  return (
    <div className="min-w-0 space-y-2">
      {rows.length > 0 ? <MetaRows rows={rows} /> : <CodeViewer code={inputJson} language="json" maxLines={10} />}
      {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} />}
    </div>
  )
}

export const ModelDetail = withToolLinkScope(ModelDetailView)
