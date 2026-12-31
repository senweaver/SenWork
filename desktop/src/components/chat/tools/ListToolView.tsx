// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo, useState } from 'react'
import type { ToolViewProps } from './ToolViewProps'
import { CodeViewer } from '../CodeViewer'
import { ToolResultBlock } from '../ToolResultBlock'
import { useTranslation } from '../../../i18n'
import {
  extractPath,
  extractQuery,
  extractTextContent,
  inputArray,
  inputBool,
  meaningfulListPath,
} from '../../../utils/toolFormatters'
import { normalizeEol } from '../../../lib/diffParse'
import { ErrorBanner, FilePathLink, IconCopyButton, PathText, RunningLine, ToolChip } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

const FILE_LIST_TOOLS = new Set(['glob_search', 'Glob'])
const SHOWING_RE = /^Showing (\d+) of (\d+) files?/i
const FILE_RENDER_LIMIT = 400

type FileListing = {
  files: string[]
  showing?: { count: number; total: number }
  notes: string[]
}

function parseFileListing(text: string): FileListing {
  const out: FileListing = { files: [], notes: [] }
  for (const raw of normalizeEol(text).split('\n')) {
    const line = raw.trim()
    if (!line) continue
    const showing = SHOWING_RE.exec(line)
    if (showing) {
      out.showing = { count: Number(showing[1]), total: Number(showing[2]) }
      continue
    }
    if (/^No files matching/i.test(line) || /\s{2,}/.test(line) || line.endsWith('.')) {
      out.notes.push(line)
      continue
    }
    out.files.push(line)
  }
  return out
}

function listLabel(input: unknown): { label: string; title: string } {
  const pattern = extractQuery(input)
  const path = meaningfulListPath(extractPath(input))
  if (pattern && path) return { label: pattern, title: `${path} · ${pattern}` }
  return { label: pattern || path, title: pattern || path }
}

function useListing(toolName: string, result: ToolViewProps['result']) {
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const listing = useMemo(
    () => (FILE_LIST_TOOLS.has(toolName) && result && !result.isError && text ? parseFileListing(text) : null),
    [toolName, result, text],
  )
  return { text, listing }
}

export function ListHeader({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const { label, title } = listLabel(input)
  const { listing } = useListing(toolName, result)
  const presented = toolName === 'present_files' ? inputArray(input, 'files').length || inputArray(input, 'paths').length : 0
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px]">
      <span
        className={`min-w-0 flex-1 truncate font-[var(--font-mono)] text-[12px] ${label ? 'text-[var(--color-text-primary)]' : 'italic text-[var(--color-text-tertiary)]'}`}
        title={title || t('tool.list.workspaceRoot')}
      >
        {label || t('tool.list.workspaceRoot')}
      </span>
      {listing && (
        <ToolChip tone={listing.files.length === 0 ? 'outline' : 'neutral'}>
          {listing.files.length === 0
            ? t('tool.list.noFiles')
            : t('tool.list.files', { count: (listing.showing?.total ?? listing.files.length).toLocaleString() })}
        </ToolChip>
      )}
      {presented > 0 && <ToolChip tone="neutral">{t('tool.list.files', { count: presented })}</ToolChip>}
    </span>
  )
}

function FileList({ listing }: { listing: FileListing }) {
  const t = useTranslation()
  const [showAll, setShowAll] = useState(false)
  const files = showAll ? listing.files : listing.files.slice(0, FILE_RENDER_LIMIT)
  return (
    <div className="min-w-0 space-y-1">
      <ul className="max-h-[320px] divide-y divide-[var(--color-border)]/30 overflow-y-auto rounded-md border border-[var(--color-border)] bg-[var(--color-surface)]">
        {files.map((file, idx) => (
          <li key={`${file}-${idx}`} className="flex min-w-0 items-center gap-2 px-3 py-0.5">
            <span className="material-symbols-outlined shrink-0 text-[12px] text-[var(--color-outline)]">draft</span>
            <FilePathLink path={file} className="flex min-w-0 flex-1">
              <PathText path={file} className="text-[11px]" />
            </FilePathLink>
          </li>
        ))}
      </ul>
      {listing.files.length > files.length && (
        <button
          type="button"
          onClick={() => setShowAll(true)}
          className="text-[10.5px] font-medium text-[var(--color-text-accent)] hover:underline"
        >
          {t('tool.search.moreFiles', { count: listing.files.length - files.length })}
        </button>
      )}
      {listing.showing && (
        <div className="text-[10.5px] text-[var(--color-text-tertiary)]">
          {t('tool.list.showing', {
            count: listing.showing.count.toLocaleString(),
            total: listing.showing.total.toLocaleString(),
          })}
        </div>
      )}
      {listing.notes.map((note, idx) => (
        <div key={idx} className="text-[10.5px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">
          {note}
        </div>
      ))}
    </div>
  )
}

function ListDetailView({ toolName, input, result, isStreaming, awaitingApproval }: ToolViewProps) {
  const t = useTranslation()
  const rawPath = extractPath(input)
  const path = meaningfulListPath(rawPath)
  const { label, title } = listLabel(input)
  const { text, listing } = useListing(toolName, result)
  const includeIgnored = inputBool(input, 'include_ignored') === true

  return (
    <div className="min-w-0 space-y-2">
      {(label || path) && (
        <div className="flex min-w-0 items-center gap-2 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-1.5">
          {path ? (
            <FilePathLink path={path} className="flex min-w-0 flex-1">
              <PathText path={title} className="text-[11px]" />
            </FilePathLink>
          ) : (
            <span className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-secondary)]" title={title}>
              {title}
            </span>
          )}
          {includeIgnored && <ToolChip tone="outline">{t('tool.list.includeIgnored')}</ToolChip>}
          <IconCopyButton text={title} label={t('diff.copyPath')} />
        </div>
      )}
      {!result ? (
        isStreaming && !awaitingApproval ? <RunningLine label={label || t('tool.list.workspaceRoot')} /> : null
      ) : result.isError ? (
        <ErrorBanner text={text || t('tool.status.failed')} />
      ) : listing ? (
        <FileList listing={listing} />
      ) : text.trim() ? (
        toolName === 'dir_list' || toolName === 'LS' ? (
          <CodeViewer code={text} language="text" maxLines={30} />
        ) : (
          <ToolResultBlock content={result.content} isError={false} standalone={false} maxLines={24} />
        )
      ) : (
        <div className="rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-2 text-[11px] text-[var(--color-text-tertiary)]">
          {t('tool.noOutput')}
        </div>
      )}
    </div>
  )
}

export const ListDetail = withToolLinkScope(ListDetailView)
