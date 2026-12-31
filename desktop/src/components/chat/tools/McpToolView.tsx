// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { CodeViewer } from '../CodeViewer'
import { ToolResultBlock } from '../ToolResultBlock'
import { inputString, stringifyInput, truncate } from '../../../utils/toolFormatters'
import { IconCopyButton, MetaRows, SectionLabel } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

function splitMcpName(toolName: string): { server: string; tool: string } {
  const idx = toolName.indexOf('__')
  if (idx < 0) return { server: '', tool: toolName }
  return { server: toolName.slice(0, idx).replace(/^mcp_/, ''), tool: toolName.slice(idx + 2) }
}

export function McpHeader({ toolName, input }: ToolViewProps) {
  const { server, tool } = splitMcpName(toolName)
  const action = inputString(input, ['action', 'op', 'method', 'kind', 'tool'])
  const summary = inputString(input, ['query', 'pattern', 'path', 'url', 'resource', 'uri', 'name'])

  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      {server && (
        <span className="max-w-[9rem] shrink-0 truncate rounded-full bg-[var(--color-surface-container-high)] px-1.5 py-0.5 font-[var(--font-mono)] text-[10px] text-[var(--color-text-secondary)]" title={server}>
          {server}
        </span>
      )}
      <span className="min-w-0 max-w-[40%] shrink-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={tool || toolName}>
        {tool || toolName}
      </span>
      {action && (
        <span className="max-w-[8rem] shrink-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]">
          · {action}
        </span>
      )}
      {summary && (
        <span className="min-w-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={summary}>
          {truncate(summary, 200)}
        </span>
      )}
    </span>
  )
}

function McpDetailView({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const { server, tool } = splitMcpName(toolName)
  const inputJson = useMemo(() => stringifyInput(input), [input])
  return (
    <div className="min-w-0 space-y-2">
      {server && (
        <MetaRows
          rows={[
            { label: t('tool.meta.server'), value: server },
            { label: t('tool.meta.tool'), value: tool },
          ]}
        />
      )}
      <div className="min-w-0 space-y-1">
        <SectionLabel actions={<IconCopyButton text={inputJson} label={t('common.copy')} />}>{t('tool.output.arguments')}</SectionLabel>
        <CodeViewer code={inputJson} language="json" maxLines={12} />
      </div>
      {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} maxLines={18} />}
    </div>
  )
}

export const McpDetail = withToolLinkScope(McpDetailView)
