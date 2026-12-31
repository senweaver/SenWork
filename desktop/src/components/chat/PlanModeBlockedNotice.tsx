// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useTranslation, type TranslationKey } from '../../i18n'
import { CODING_MODE_ACCENT } from '../../types/codingMode'
import type { CodingModeId } from '../../types/codingMode'

type BlockedTool = {
  name: string
  input?: unknown
}

export type ModeBlockedReason = 'plan' | 'read_only' | 'tool_not_allowed' | 'truncated'

type Props = {
  tools: BlockedTool[]
  superseded?: boolean
  mode?: CodingModeId
  reason?: ModeBlockedReason
  detail?: string
}

const NOTICE_TEXT: Record<ModeBlockedReason, { title: TranslationKey; body: TranslationKey }> = {
  plan: { title: 'plan.blockedTitle', body: 'plan.blockedBody' },
  read_only: { title: 'modeBlocked.readOnly.title', body: 'modeBlocked.readOnly.body' },
  tool_not_allowed: {
    title: 'modeBlocked.toolNotAllowed.title',
    body: 'modeBlocked.toolNotAllowed.body',
  },
  truncated: { title: 'modeBlocked.truncated.title', body: 'modeBlocked.truncated.body' },
}

export function ModeBlockedNotice({
  tools,
  superseded,
  mode = 'plan',
  reason = 'plan',
  detail,
}: Props) {
  const t = useTranslation()
  if (tools.length === 0 && !detail) return null

  const uniqueNames = Array.from(new Set(tools.map((tool) => tool.name)))
  const toolList = uniqueNames.join(', ')
  const truncated = reason === 'truncated'

  const accent =
    CODING_MODE_ACCENT[mode] ?? CODING_MODE_ACCENT.plan ?? CODING_MODE_ACCENT.agent
  const accentColor = truncated
    ? 'var(--color-warning)'
    : (accent?.accent ?? 'var(--color-text-secondary)')
  const accentBg = truncated
    ? 'var(--color-surface-container)'
    : (accent?.container ?? 'var(--color-surface-container)')
  const accentFg = truncated
    ? 'var(--color-text-primary)'
    : (accent?.onContainer ?? 'var(--color-text-primary)')

  const text = NOTICE_TEXT[reason] ?? NOTICE_TEXT.plan
  const title = t(text.title)
  const body = t(text.body, { tools: toolList })
  const shownDetail = truncated ? '' : detail

  return (
    <div
      className={`mb-3 ${superseded ? 'opacity-60 saturate-50 pointer-events-none' : ''}`}
    >
      <div
        className="rounded-[var(--radius-md)] border px-3 py-2 flex items-start gap-2"
        style={{
          borderColor: `color-mix(in srgb, ${accentColor} 40%, transparent)`,
          backgroundColor: accentBg,
          color: accentFg,
        }}
      >
        <span
          className="material-symbols-outlined text-[16px] leading-[18px] shrink-0"
          style={{ color: accentColor }}
        >
          {truncated ? 'content_cut' : 'shield'}
        </span>
        <div className="min-w-0 flex-1">
          <div className="text-[12px] font-semibold">{title}</div>
          {body && (
            <div className="mt-0.5 text-[11px] leading-snug text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">
              {body}
            </div>
          )}
          {shownDetail && (
            <div className="mt-1 text-[11px] leading-snug text-[var(--color-text-secondary)] whitespace-pre-wrap break-words">
              {shownDetail}
            </div>
          )}
        </div>
      </div>
    </div>
  )
}

export const PlanModeBlockedNotice = ModeBlockedNotice
