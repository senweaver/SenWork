// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { ToolResultBlock } from '../ToolResultBlock'
import { extractTextContent, inputString } from '../../../utils/toolFormatters'
import { CappedMarkdown, CappedText, ErrorBanner, MetaRows, type MetaRow } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

const SESSION_ID_KEYS = ['session_id', 'sessionId', 'id', 'target_session'] as const

export function SessionsHeader({ toolName, input }: ToolViewProps) {
  const action =
    inputString(input, ['action', 'op', 'method', 'kind']) ||
    (toolName.startsWith('sessions_') ? toolName.slice('sessions_'.length) : '')
  const sessionId = inputString(input, SESSION_ID_KEYS)
  const query = inputString(input, ['query', 'q', 'keyword'])
  const label = [action, sessionId || query].filter(Boolean).join(' · ') || toolName
  return (
    <span className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={label}>
      {label}
    </span>
  )
}

function SessionsDetailView({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const sessionId = inputString(input, SESSION_ID_KEYS)
  const title = inputString(input, ['title', 'subject'])
  const query = inputString(input, ['query', 'q', 'keyword'])
  const content = inputString(input, ['content', 'message', 'body'])
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const rows: MetaRow[] = []
  if (sessionId) rows.push({ label: t('tool.meta.session'), value: sessionId })
  if (title) rows.push({ label: t('tool.meta.title'), value: title, mono: false })
  if (query) rows.push({ label: t('tool.meta.query'), value: query })

  return (
    <div className="min-w-0 space-y-2">
      <MetaRows rows={rows} />
      {content && (
        <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
          <CappedText text={content} maxLines={14} />
        </div>
      )}
      {!result ? null : result.isError ? (
        <ErrorBanner text={text || t('tool.status.failed')} />
      ) : text.trim() ? (
        text.trim().startsWith('{') || text.trim().startsWith('[') ? (
          <ToolResultBlock content={result.content} isError={false} standalone={false} maxLines={20} />
        ) : (
          <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
            <CappedMarkdown content={text} />
          </div>
        )
      ) : null}
    </div>
  )
}

export const SessionsDetail = withToolLinkScope(SessionsDetailView)
