// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { CodeViewer } from '../CodeViewer'
import { ToolResultBlock } from '../ToolResultBlock'
import { inputNumber, inputString, stringifyInput, truncate } from '../../../utils/toolFormatters'
import { CappedText, IconCopyButton, MetaRows, SectionLabel, type MetaRow } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

const ACTION_KEYS = ['action', 'op', 'operation', 'command', 'method', 'kind', 'verb', 'mode'] as const
const TARGET_KEYS = [
  'target',
  'name',
  'template',
  'pattern',
  'path',
  'output_path',
  'id',
  'key',
  'resource',
  'canvas_id',
  'prompt',
  'title',
] as const

function opsLabel(toolName: string, t: Translator): string {
  switch (toolName) {
    case 'backup':
      return t('tool.ops.backup')
    case 'data_management':
      return t('tool.ops.data')
    case 'security_ops':
      return t('tool.ops.security')
    case 'cloud_ops':
      return t('tool.ops.cloud')
    case 'cloud_patterns':
      return t('tool.ops.cloudPattern')
    case 'canvas':
      return t('tool.ops.canvas')
    case 'report_template':
      return t('tool.ops.reportTemplate')
    case 'deck_compile':
      return t('tool.ops.deck')
    case 'media_generate':
      return t('tool.ops.media')
    default:
      return toolName
  }
}

export function OpsHeader({ toolName, input }: ToolViewProps) {
  const t = useTranslation()
  const action = inputString(input, ACTION_KEYS)
  const target = inputString(input, TARGET_KEYS)
  const count = inputNumber(input, ['count', 'size', 'items_count'])
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      <span className="shrink-0 rounded-full bg-[var(--color-surface-container-high)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-secondary)]">
        {opsLabel(toolName, t)}
      </span>
      {action && (
        <span className="max-w-[35%] shrink-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={action}>
          {action}
        </span>
      )}
      {target && (
        <span className="min-w-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={target}>
          · {truncate(target.replace(/\s+/g, ' '), 200)}
        </span>
      )}
      {count !== undefined && <span className="shrink-0 font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]">· {count}</span>}
    </span>
  )
}

function OpsDetailView({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const action = inputString(input, ACTION_KEYS)
  const target = inputString(input, TARGET_KEYS)
  const description = inputString(input, ['description', 'summary', 'content'])
  const inputJson = useMemo(() => stringifyInput(input), [input])
  const rows: MetaRow[] = [{ label: t('tool.meta.tool'), value: `${opsLabel(toolName, t)} · ${toolName}` }]
  if (action) rows.push({ label: t('tool.meta.action'), value: action })
  if (target) rows.push({ label: t('tool.meta.target'), value: target, multiline: true })

  return (
    <div className="min-w-0 space-y-2">
      <MetaRows rows={rows} />
      {description && (
        <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
          <CappedText text={description} maxLines={12} />
        </div>
      )}
      {!action && !target && (
        <div className="min-w-0 space-y-1">
          <SectionLabel actions={<IconCopyButton text={inputJson} label={t('common.copy')} />}>{t('tool.output.input')}</SectionLabel>
          <CodeViewer code={inputJson} language="json" maxLines={10} />
        </div>
      )}
      {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} maxLines={16} />}
    </div>
  )
}

export const OpsDetail = withToolLinkScope(OpsDetailView)
