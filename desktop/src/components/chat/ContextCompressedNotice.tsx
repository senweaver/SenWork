// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { memo } from 'react'
import { useTranslation } from '../../i18n'
import { formatTokenCount } from '../../utils/contextWindow'

type Props = {
  tokensBefore?: number
  tokensAfter?: number
  superseded?: boolean
}

function ContextCompressedNoticeImpl({ tokensBefore, tokensAfter, superseded }: Props) {
  const t = useTranslation()
  const hasTokens =
    typeof tokensBefore === 'number' &&
    typeof tokensAfter === 'number' &&
    tokensBefore > 0 &&
    tokensAfter >= 0
  const label = hasTokens
    ? t('chat.contextCompressedTokens', {
        before: formatTokenCount(tokensBefore),
        after: formatTokenCount(tokensAfter),
      })
    : t('chat.contextCompressed')
  const exact = hasTokens
    ? `${tokensBefore.toLocaleString()} → ${tokensAfter.toLocaleString()}`
    : undefined

  return (
    <div
      role="status"
      className={`mb-2 flex min-w-0 items-center gap-2 py-1 text-[11px] text-[var(--color-text-tertiary)] ${
        superseded ? 'opacity-60 saturate-50' : ''
      }`}
    >
      <span className="h-px min-w-4 flex-1 bg-[var(--color-border)]/60" aria-hidden />
      <span className="material-symbols-outlined shrink-0 text-[13px]" aria-hidden>
        compress
      </span>
      <span className="min-w-0 [overflow-wrap:anywhere]" title={exact}>
        {label}
      </span>
      <span className="h-px min-w-4 flex-1 bg-[var(--color-border)]/60" aria-hidden />
    </div>
  )
}

export const ContextCompressedNotice = memo(ContextCompressedNoticeImpl)
