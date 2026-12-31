// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { ToolResultBlock } from '../ToolResultBlock'
import { inputArray, inputString, truncate } from '../../../utils/toolFormatters'
import { CappedText, MetaRows } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

const RECIPIENT_KEYS = ['to', 'recipient', 'channel', 'agent', 'agent_id', 'target', 'target_agent', 'from'] as const
const BODY_KEYS = ['message', 'text', 'content', 'question', 'prompt', 'body'] as const

function readStringArray(input: unknown, keys: readonly string[]): string[] {
  for (const key of keys) {
    const values = inputArray(input, key).filter((s): s is string => typeof s === 'string' && s.trim().length > 0)
    if (values.length > 0) return values
  }
  return []
}

function readOptions(input: unknown): string[] {
  for (const key of ['options', 'choices', 'answers']) {
    const raw = inputArray(input, key)
    const values = raw
      .map((item) => {
        if (typeof item === 'string') return item
        if (item && typeof item === 'object') {
          const obj = item as Record<string, unknown>
          const label = obj.label ?? obj.text ?? obj.value ?? obj.title
          return typeof label === 'string' ? label : ''
        }
        return ''
      })
      .filter((s) => s.trim().length > 0)
    if (values.length > 0) return values
  }
  return []
}

function recipientOf(input: unknown): string {
  return inputString(input, RECIPIENT_KEYS) || readStringArray(input, ['to', 'recipients']).join(', ')
}

export function CommunicationHeader({ toolName, input }: ToolViewProps) {
  const recipient = recipientOf(input)
  const body = inputString(input, BODY_KEYS)
  return (
    <span
      className="flex min-w-0 flex-1 items-baseline gap-2 text-[12px]"
      title={`${recipient ? `${recipient} — ` : ''}${truncate(body, 400)}`}
    >
      {recipient && (
        <span className="min-w-0 max-w-[35%] shrink-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]">
          {recipient}
        </span>
      )}
      {body ? (
        <span className="min-w-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]">
          {truncate(body.replace(/\s+/g, ' '), 200)}
        </span>
      ) : (
        !recipient && (
          <span className="truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-tertiary)]">{toolName}</span>
        )
      )}
    </span>
  )
}

function CommunicationDetailView({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const recipient = recipientOf(input)
  const body = inputString(input, BODY_KEYS)
  const options = readOptions(input)

  return (
    <div className="min-w-0 space-y-2">
      {recipient && <MetaRows rows={[{ label: t('tool.meta.to'), value: recipient }]} />}
      {body && (
        <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
          <CappedText text={body} maxLines={16} />
        </div>
      )}
      {options.length > 0 && (
        <ul className="divide-y divide-[var(--color-border)]/40 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)]">
          {options.map((opt, idx) => (
            <li key={`${idx}-${opt.slice(0, 24)}`} className="px-3 py-1 font-[var(--font-mono)] text-[11px] text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">
              {idx + 1}. {opt}
            </li>
          ))}
        </ul>
      )}
      {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} />}
    </div>
  )
}

export const CommunicationDetail = withToolLinkScope(CommunicationDetailView)
