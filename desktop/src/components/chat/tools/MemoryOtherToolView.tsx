// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { CodeViewer } from '../CodeViewer'
import { ToolResultBlock } from '../ToolResultBlock'
import { inputString, stringifyInput, truncate } from '../../../utils/toolFormatters'
import { CappedText, IconCopyButton, MetaRows, SectionLabel } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

const KEY_KEYS = ['key', 'name', 'label', 'topic', 'path'] as const
const VALUE_KEYS = ['value', 'fact', 'note', 'content'] as const

export function MemoryOtherHeader({ toolName, input }: ToolViewProps) {
  const action = inputString(input, ['action', 'op', 'kind', 'method']) || toolName.replace(/^memory_/, '') || toolName
  const key = inputString(input, KEY_KEYS)
  const preview = inputString(input, VALUE_KEYS)
  return (
    <span className="flex min-w-0 flex-1 items-baseline gap-2 text-[12px] text-[var(--color-text-secondary)]" title={truncate(preview || key || action, 400)}>
      <span className="max-w-[30%] shrink-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]">{action}</span>
      {key && <span className="max-w-[30%] shrink-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]">{key}</span>}
      {preview && (
        <span className="min-w-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]">
          {truncate(preview.replace(/\s+/g, ' '), 200)}
        </span>
      )}
    </span>
  )
}

function MemoryOtherDetailView({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const key = inputString(input, KEY_KEYS)
  const value = inputString(input, VALUE_KEYS)
  const inputJson = useMemo(() => stringifyInput(input), [input])

  return (
    <div className="min-w-0 space-y-2">
      {key && <MetaRows rows={[{ label: t('tool.meta.key'), value: key }]} />}
      {value && (
        <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
          <CappedText text={value} maxLines={14} />
        </div>
      )}
      {!key && !value && (
        <div className="min-w-0 space-y-1">
          <SectionLabel actions={<IconCopyButton text={inputJson} label={t('common.copy')} />}>{t('tool.output.input')}</SectionLabel>
          <CodeViewer code={inputJson} language="json" maxLines={10} />
        </div>
      )}
      {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} />}
    </div>
  )
}

export const MemoryOtherDetail = withToolLinkScope(MemoryOtherDetailView)
