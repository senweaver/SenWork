// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { CodeViewer } from '../CodeViewer'
import { ToolResultBlock } from '../ToolResultBlock'
import { inputString, stringifyInput, truncate } from '../../../utils/toolFormatters'
import { IconCopyButton, SectionLabel, ToolChip } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

const SUMMARY_KEYS = [
  'path',
  'file_path',
  'target',
  'query',
  'pattern',
  'command',
  'url',
  'name',
  'id',
  'key',
  'topic',
  'label',
] as const

const ACTION_KEYS = ['action', 'op', 'operation', 'method', 'subcommand', 'kind', 'verb'] as const

function summarizeInput(input: unknown): string {
  if (input === null || input === undefined) return ''
  if (typeof input === 'string') return truncate(input.replace(/\s+/g, ' '), 120)
  if (typeof input !== 'object') return String(input)
  if (Object.keys(input as object).length === 0) return ''
  try {
    return truncate(JSON.stringify(input), 120)
  } catch {
    return ''
  }
}

export function GenericHeader({ toolName, input }: ToolViewProps) {
  const action = inputString(input, ACTION_KEYS)
  const summary = inputString(input, SUMMARY_KEYS) || summarizeInput(input)
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[11px] text-[var(--color-text-tertiary)]">
      <span className="max-w-[40%] shrink-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-secondary)]" title={toolName}>
        {toolName}
      </span>
      {action && <ToolChip tone="neutral">{action}</ToolChip>}
      {summary && (
        <span className="min-w-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={truncate(summary, 600)}>
          {truncate(summary.replace(/\s+/g, ' '), 200)}
        </span>
      )}
    </span>
  )
}

function GenericDetailView({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const inputJson = useMemo(() => stringifyInput(input), [input])
  const hasInput = inputJson.trim() !== '' && inputJson.trim() !== '{}' && inputJson.trim() !== 'null'

  return (
    <div className="min-w-0 space-y-2">
      {hasInput && (
        <div className="min-w-0 space-y-1">
          <SectionLabel actions={<IconCopyButton text={inputJson} label={t('common.copy')} />}>{t('tool.output.input')}</SectionLabel>
          <CodeViewer code={inputJson} language="json" maxLines={12} />
        </div>
      )}
      {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} />}
    </div>
  )
}

export const GenericDetail = withToolLinkScope(GenericDetailView)
