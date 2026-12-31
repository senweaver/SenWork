// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { MouseEvent } from 'react'
import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { ToolResultBlock } from '../ToolResultBlock'
import { openExternalUrl } from '../../../lib/fileLinks'
import { extractAction, extractQuery, extractUrl, inputString, truncate, urlHost } from '../../../utils/toolFormatters'
import { MetaRows, type MetaRow } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

export function WebHeader({ input, toolName }: ToolViewProps) {
  const url = extractUrl(input)
  const query = extractQuery(input)
  const action = extractAction(input)
  const host = url ? urlHost(url) : ''
  const label = host || url || query || action || toolName
  const title = url || query || action || toolName
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px]">
      <span className="min-w-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={title}>
        {truncate(label.replace(/\s+/g, ' '), 200)}
      </span>
      {host && url && (
        <span className="min-w-0 max-w-[45%] truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={url}>
          {url.replace(/^https?:\/\/(www\.)?/, '').slice(host.length)}
        </span>
      )}
    </span>
  )
}

function WebDetailView({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const url = extractUrl(input)
  const query = extractQuery(input)
  const method = inputString(input, ['method'])
  const rows: MetaRow[] = []
  if (url) {
    rows.push({
      label: method || t('tool.meta.url'),
      title: url,
      value: (
        <a
          href={url}
          onClick={(e: MouseEvent<HTMLAnchorElement>) => {
            e.preventDefault()
            e.stopPropagation()
            void openExternalUrl(url)
          }}
          className="text-[var(--color-text-accent)] hover:underline [overflow-wrap:anywhere]"
        >
          {url}
        </a>
      ),
      multiline: true,
    })
  }
  if (query) rows.push({ label: t('tool.meta.query'), value: query, multiline: true })
  return (
    <div className="min-w-0 space-y-2">
      <MetaRows rows={rows} />
      {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} maxLines={20} />}
    </div>
  )
}

export const WebDetail = withToolLinkScope(WebDetailView)
