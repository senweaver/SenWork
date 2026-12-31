// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { CodeViewer } from '../CodeViewer'
import { ToolResultBlock } from '../ToolResultBlock'
import { inputString, stringifyInput, truncate } from '../../../utils/toolFormatters'
import { IconCopyButton, MetaRows, SectionLabel, type MetaRow } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

const ACTION_KEYS = ['action', 'op', 'method', 'kind', 'verb', 'endpoint', 'command'] as const
const TARGET_KEYS = [
  'target',
  'resource',
  'path',
  'id',
  'name',
  'issue_key',
  'page_id',
  'database_id',
  'project',
  'to',
  'recipient',
  'query',
] as const

const NODE_TOOL_RE = /^node:([^:]+):(.+)$/

function serviceLabel(toolName: string): string {
  const node = NODE_TOOL_RE.exec(toolName)
  if (node) return `${node[1]} · ${node[2]}`
  switch (toolName) {
    case 'linkedin':
      return 'LinkedIn'
    case 'notion':
      return 'Notion'
    case 'jira':
      return 'Jira'
    case 'microsoft365':
      return 'Microsoft 365'
    case 'whatsapp':
      return 'WhatsApp'
    default:
      return toolName
  }
}

export function IntegrationHeader({ toolName, input }: ToolViewProps) {
  const service = serviceLabel(toolName)
  const action = inputString(input, ACTION_KEYS)
  const target = inputString(input, TARGET_KEYS)
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      <span className="shrink-0 rounded-full bg-[var(--color-surface-container-high)] px-1.5 py-0.5 font-[var(--font-mono)] text-[10px] text-[var(--color-text-secondary)]">
        {service}
      </span>
      {action && (
        <span className="max-w-[35%] shrink-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={action}>
          {action}
        </span>
      )}
      {target && (
        <span className="min-w-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={target}>
          · {truncate(target, 200)}
        </span>
      )}
    </span>
  )
}

function IntegrationDetailView({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const action = inputString(input, ACTION_KEYS)
  const target = inputString(input, TARGET_KEYS)
  const inputJson = useMemo(() => stringifyInput(input), [input])
  const rows: MetaRow[] = [{ label: t('tool.meta.service'), value: serviceLabel(toolName) }]
  if (action) rows.push({ label: t('tool.meta.action'), value: action })
  if (target) rows.push({ label: t('tool.meta.target'), value: target, multiline: true })

  return (
    <div className="min-w-0 space-y-2">
      <MetaRows rows={rows} />
      <div className="min-w-0 space-y-1">
        <SectionLabel actions={<IconCopyButton text={inputJson} label={t('common.copy')} />}>{t('tool.output.arguments')}</SectionLabel>
        <CodeViewer code={inputJson} language="json" maxLines={10} />
      </div>
      {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} maxLines={16} />}
    </div>
  )
}

export const IntegrationDetail = withToolLinkScope(IntegrationDetailView)
