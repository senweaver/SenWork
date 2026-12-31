// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useState, type MouseEvent, type ReactNode } from 'react'
import { useTranslation } from '../../../i18n'
import { MarkdownRenderer } from '../../markdown/MarkdownRenderer'
import { CodeViewer } from '../CodeViewer'
import { copyTextToClipboard } from '../clipboard'
import { splitPathForDisplay } from '../../../utils/toolFormatters'
import { ScopedFileLink, useToolLinkScope } from './ToolLinkScope'

export function IconCopyButton({
  text,
  label,
  className = '',
}: {
  text: string
  label: string
  className?: string
}) {
  const t = useTranslation()
  const [copied, setCopied] = useState(false)
  useEffect(() => {
    if (!copied) return
    const timer = window.setTimeout(() => setCopied(false), 1500)
    return () => window.clearTimeout(timer)
  }, [copied])
  const onClick = async (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation()
    event.preventDefault()
    const ok = await copyTextToClipboard(text)
    setCopied(ok)
  }
  const current = copied ? t('common.copied') : label
  return (
    <button
      type="button"
      onClick={onClick}
      aria-label={current}
      title={current}
      className={`inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--color-surface-container-high)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-brand)] ${className}`}
    >
      <span className="material-symbols-outlined text-[13px]">{copied ? 'check' : 'content_copy'}</span>
    </button>
  )
}

export type ChipTone = 'neutral' | 'success' | 'error' | 'warning' | 'info' | 'accent' | 'outline'

const CHIP_TONES: Record<ChipTone, string> = {
  neutral: 'bg-[var(--color-surface-container-high)] text-[var(--color-text-tertiary)]',
  success: 'bg-[var(--color-success)]/12 text-[var(--color-success)]',
  error: 'bg-[var(--color-error)]/12 text-[var(--color-error)]',
  warning: 'bg-[var(--color-warning)]/14 text-[var(--color-warning)]',
  info: 'bg-[var(--color-secondary)]/12 text-[var(--color-secondary)]',
  accent: 'bg-[var(--color-primary)]/12 text-[var(--color-primary)]',
  outline: 'border border-[var(--color-border)] text-[var(--color-text-tertiary)]',
}

export function ToolChip({
  children,
  tone = 'neutral',
  title,
  mono = true,
  pulse = false,
  className = '',
}: {
  children: ReactNode
  tone?: ChipTone
  title?: string
  mono?: boolean
  pulse?: boolean
  className?: string
}) {
  return (
    <span
      className={`inline-flex min-w-0 max-w-[min(100%,16rem)] items-center gap-1 truncate rounded-full px-1.5 py-0.5 text-[10px] leading-[14px] ${
        mono ? 'font-[var(--font-mono)]' : 'font-medium'
      } ${CHIP_TONES[tone]} ${className}`}
      title={title}
    >
      {pulse && <span className="inline-block h-1.5 w-1.5 shrink-0 animate-pulse rounded-full bg-current" />}
      <span className="min-w-0 truncate">{children}</span>
    </span>
  )
}

export function DiffCountChips({
  additions,
  deletions,
  compact = false,
}: {
  additions: number
  deletions: number
  compact?: boolean
}) {
  if (additions <= 0 && deletions <= 0) return null
  return (
    <span className={`inline-flex shrink-0 items-center gap-1 font-[var(--font-mono)] ${compact ? 'text-[10px]' : 'text-[10.5px]'}`}>
      {additions > 0 && <span className="text-[var(--color-diff-added-text)]">+{additions}</span>}
      {deletions > 0 && <span className="text-[var(--color-diff-removed-text)]">−{deletions}</span>}
    </span>
  )
}

export type MetaRow = {
  label: string
  value: ReactNode
  title?: string
  mono?: boolean
  multiline?: boolean
}

export function MetaRows({ rows, className = '' }: { rows: MetaRow[]; className?: string }) {
  if (rows.length === 0) return null
  return (
    <div
      className={`grid grid-cols-[minmax(0,auto)_minmax(0,1fr)] gap-x-3 gap-y-1 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-1.5 text-[12px] ${className}`}
    >
      {rows.map((row, idx) => (
        <div key={`${row.label}-${idx}`} className="contents">
          <span className="max-w-[9rem] truncate pt-px text-[10px] uppercase tracking-[0.14em] text-[var(--color-outline)]" title={row.label}>
            {row.label}
          </span>
          <span
            className={`min-w-0 text-[var(--color-text-secondary)] ${row.mono === false ? '' : 'font-[var(--font-mono)]'} ${
              row.multiline ? 'whitespace-pre-wrap [overflow-wrap:anywhere]' : 'truncate'
            }`}
            title={row.title ?? (typeof row.value === 'string' ? row.value : undefined)}
          >
            {row.value}
          </span>
        </div>
      ))}
    </div>
  )
}

export function SectionLabel({ children, actions }: { children: ReactNode; actions?: ReactNode }) {
  return (
    <div className="flex min-w-0 items-center justify-between gap-2 px-0.5 text-[10px] uppercase tracking-[0.16em] text-[var(--color-outline)]">
      <span className="min-w-0 truncate">{children}</span>
      {actions}
    </div>
  )
}

function sliceLines(text: string, maxLines: number): { head: string; hidden: number } {
  let count = 0
  for (let i = 0; i < text.length; i++) {
    if (text.charCodeAt(i) === 10) {
      count++
      if (count >= maxLines) {
        let rest = 0
        for (let j = i + 1; j < text.length; j++) if (text.charCodeAt(j) === 10) rest++
        return { head: text.slice(0, i), hidden: rest + 1 }
      }
    }
  }
  return { head: text, hidden: 0 }
}

export function CappedText({
  text,
  maxLines = 24,
  maxChars = 20_000,
  className = '',
  tone = 'default',
}: {
  text: string
  maxLines?: number
  maxChars?: number
  className?: string
  tone?: 'default' | 'error' | 'muted'
}) {
  const t = useTranslation()
  const [expanded, setExpanded] = useState(false)
  const view = useMemo(() => {
    const charCapped = text.length > maxChars ? text.slice(0, maxChars) : text
    if (expanded) return { body: charCapped, hidden: 0, charsCut: text.length > maxChars }
    const { head, hidden } = sliceLines(charCapped, maxLines)
    return { body: head, hidden, charsCut: text.length > maxChars }
  }, [text, maxLines, maxChars, expanded])
  const toneClass =
    tone === 'error'
      ? 'text-[var(--color-error)]'
      : tone === 'muted'
        ? 'text-[var(--color-text-tertiary)]'
        : 'text-[var(--color-text-secondary)]'
  return (
    <div className={className}>
      <div className={`whitespace-pre-wrap font-[var(--font-mono)] text-[12px] leading-[1.5] [overflow-wrap:anywhere] ${toneClass}`}>
        {view.body}
      </div>
      {(view.hidden > 0 || expanded) && (
        <button
          type="button"
          onClick={() => setExpanded((v) => !v)}
          className="mt-1 text-[10.5px] font-medium text-[var(--color-text-accent)] hover:underline"
        >
          {expanded ? t('tool.showLess') : t('tool.output.showMoreLines', { count: view.hidden })}
        </button>
      )}
      {view.charsCut && expanded && (
        <div className="mt-1 text-[10px] text-[var(--color-text-tertiary)]">
          {t('tool.output.charsCapped', { count: maxChars.toLocaleString() })}
        </div>
      )}
    </div>
  )
}

export function ErrorBanner({ text, title }: { text: string; title?: string }) {
  return (
    <div
      role="alert"
      className="overflow-hidden rounded-md border border-[var(--color-error)]/35 bg-[var(--color-error-container)]/45 px-3 py-2"
    >
      {title && (
        <div className="mb-1 flex items-center gap-1.5 text-[12px] font-semibold text-[var(--color-error)]">
          <span className="material-symbols-outlined text-[14px]">error</span>
          <span className="min-w-0 truncate">{title}</span>
        </div>
      )}
      <CappedText text={text} maxLines={12} tone="error" />
    </div>
  )
}

export function NoteList({ notes }: { notes: readonly string[] }) {
  const visible = notes.filter((n) => n.trim().length > 0)
  if (visible.length === 0) return null
  return (
    <ul className="space-y-0.5 rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-1.5">
      {visible.map((note, idx) => (
        <li key={`${idx}-${note.slice(0, 24)}`} className="flex items-start gap-1.5 text-[12px] text-[var(--color-text-tertiary)]">
          <span className="material-symbols-outlined mt-px shrink-0 text-[12px]">info</span>
          <span className="min-w-0 [overflow-wrap:anywhere]">{note}</span>
        </li>
      ))}
    </ul>
  )
}

const MARKDOWN_RENDER_LIMIT = 100_000

export function CappedMarkdown({ content, className = '' }: { content: string; className?: string }) {
  const t = useTranslation()
  const scope = useToolLinkScope()
  const [plain, setPlain] = useState(false)
  const capped = content.length > MARKDOWN_RENDER_LIMIT
  const visible = useMemo(
    () => (capped ? content.slice(0, MARKDOWN_RENDER_LIMIT) : content),
    [content, capped],
  )
  return (
    <div className={`min-w-0 [overflow-wrap:anywhere] ${className}`}>
      {plain ? (
        <CodeViewer code={content} language="text" maxLines={60} />
      ) : (
        <MarkdownRenderer content={visible} workDir={scope.workDir} />
      )}
      {capped && (
        <div className="mt-1.5 flex flex-wrap items-center gap-2 text-[10.5px] text-[var(--color-text-tertiary)]">
          {!plain && <span>{t('tool.output.charsCapped', { count: MARKDOWN_RENDER_LIMIT.toLocaleString() })}</span>}
          <button
            type="button"
            onClick={() => setPlain((v) => !v)}
            className="font-medium text-[var(--color-text-accent)] hover:underline"
          >
            {plain ? t('tool.output.viewRendered') : t('tool.output.viewPlain')}
          </button>
        </div>
      )}
    </div>
  )
}

export function PathText({
  path,
  className = '',
  tailClassName = 'text-[var(--color-text-primary)]',
  dirClassName = 'text-[var(--color-text-tertiary)]',
}: {
  path: string
  className?: string
  tailClassName?: string
  dirClassName?: string
}) {
  const { dir, tail, separator } = splitPathForDisplay(path)
  return (
    <span className={`flex min-w-0 items-baseline font-[var(--font-mono)] ${className}`} title={path}>
      {dir && (
        <span className={`min-w-0 shrink truncate ${dirClassName}`}>
          {dir}
          {separator}
        </span>
      )}
      <span className={`min-w-0 truncate ${dir ? 'max-w-[85%] shrink-0' : ''} ${tailClassName}`}>{tail || path}</span>
    </span>
  )
}

export function FilePathLink({
  path,
  line,
  column,
  className = '',
  children,
  title,
  verify,
  baseDir,
}: {
  path: string
  line?: number
  column?: number
  className?: string
  children?: ReactNode
  title?: string
  verify?: boolean
  baseDir?: string | null
}) {
  if (!path) return null
  const label = line !== undefined ? `${path}:${line}${column !== undefined ? `:${column}` : ''}` : path
  return (
    <ScopedFileLink
      fileRef={{ path, line: line && line > 0 ? line : undefined, column: column && column > 0 ? column : undefined }}
      className={`min-w-0 ${className}`}
      title={title ?? label}
      verify={verify}
      baseDir={baseDir}
    >
      {children ?? label}
    </ScopedFileLink>
  )
}

export function RunningLine({ label }: { label: string }) {
  return (
    <div
      className="flex items-center gap-2 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2 font-[var(--font-mono)] text-[12px] text-[var(--color-text-tertiary)]"
      aria-live="polite"
    >
      <span className="inline-block h-1.5 w-1.5 shrink-0 animate-pulse rounded-full bg-[var(--color-primary)]" />
      <span className="min-w-0 truncate">{label}</span>
    </div>
  )
}
