// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { ReactNode } from 'react'

type Props = {
  title?: string
  children: ReactNode
  className?: string
}

export function TerminalChrome({ title, children, className = '' }: Props) {
  return (
    <div className={`min-w-0 overflow-hidden rounded-xl border border-[var(--color-outline-variant)]/20 bg-[var(--color-surface-dim)] ${className}`}>
      <div className="flex min-w-0 items-center gap-2 border-b border-[var(--color-terminal-border)] bg-[var(--color-terminal-header)] px-3 py-1.5">
        <div className="flex shrink-0 gap-1.5">
          <div className="h-2.5 w-2.5 rounded-full bg-[var(--color-terminal-danger)]" />
          <div className="h-2.5 w-2.5 rounded-full bg-[var(--color-terminal-warning)]" />
          <div className="h-2.5 w-2.5 rounded-full bg-[var(--color-terminal-accent)]" />
        </div>
        {title && (
          <span className="ml-2 min-w-0 truncate font-[var(--font-mono)] text-[10px] text-[var(--color-terminal-muted)]" title={title}>
            {title}
          </span>
        )}
      </div>
      <div className="min-w-0 bg-[var(--color-terminal-bg)] text-[var(--color-terminal-fg)]">
        {children}
      </div>
    </div>
  )
}
