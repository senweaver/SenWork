// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo, type ReactNode } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { CodeViewer } from '../CodeViewer'
import { DiffViewer } from '../DiffViewer'
import { extractPath, extractTextContent, inputBool, inputString } from '../../../utils/toolFormatters'
import { diffFilesFromGitHunks, diffFilesStats, type DiffFile, type GitHunkJson } from '../../../lib/diffParse'
import { formatRelativeTime } from '../../../lib/formatRelativeTime'
import { DiffCountChips, ErrorBanner, FilePathLink, IconCopyButton, MetaRows, PathText, ToolChip, type MetaRow } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

type StatusEntry = { path: string; status: string }

type GitStatus = {
  branch: string
  staged: StatusEntry[]
  unstaged: StatusEntry[]
  untracked: string[]
  conflicted: StatusEntry[]
  clean: boolean
}

type GitCommit = { hash: string; author: string; email: string; date: string; message: string }

type GitParsed =
  | { kind: 'status'; data: GitStatus }
  | { kind: 'diff'; files: DiffFile[] }
  | { kind: 'log'; commits: GitCommit[] }
  | { kind: 'branch'; current: string; branches: Array<{ name: string; current: boolean }> }
  | { kind: 'text' }

function gitAction(input: unknown): string {
  return inputString(input, ['operation', 'action', 'op', 'subcommand', 'command', 'verb'])
}

function entries(value: unknown): StatusEntry[] {
  if (!Array.isArray(value)) return []
  const out: StatusEntry[] = []
  for (const item of value) {
    if (!item || typeof item !== 'object') continue
    const obj = item as Record<string, unknown>
    if (typeof obj.path !== 'string') continue
    out.push({ path: obj.path, status: typeof obj.status === 'string' ? obj.status : '' })
  }
  return out
}

function parseGit(text: string): GitParsed {
  const trimmed = text.trim()
  if (!trimmed.startsWith('{')) return { kind: 'text' }
  let obj: Record<string, unknown>
  try {
    const parsed = JSON.parse(trimmed) as unknown
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return { kind: 'text' }
    obj = parsed as Record<string, unknown>
  } catch {
    return { kind: 'text' }
  }
  if (Array.isArray(obj.hunks)) {
    return { kind: 'diff', files: diffFilesFromGitHunks(obj.hunks as GitHunkJson[]) }
  }
  if (Array.isArray(obj.commits)) {
    const commits: GitCommit[] = []
    for (const raw of obj.commits) {
      if (!raw || typeof raw !== 'object') continue
      const c = raw as Record<string, unknown>
      commits.push({
        hash: typeof c.hash === 'string' ? c.hash : '',
        author: typeof c.author === 'string' ? c.author : '',
        email: typeof c.email === 'string' ? c.email : '',
        date: typeof c.date === 'string' ? c.date : '',
        message: typeof c.message === 'string' ? c.message : '',
      })
    }
    return { kind: 'log', commits }
  }
  if (Array.isArray(obj.branches)) {
    const branches: Array<{ name: string; current: boolean }> = []
    for (const raw of obj.branches) {
      if (!raw || typeof raw !== 'object') continue
      const b = raw as Record<string, unknown>
      if (typeof b.name === 'string') branches.push({ name: b.name, current: b.current === true })
    }
    return { kind: 'branch', current: typeof obj.current === 'string' ? obj.current : '', branches }
  }
  if ('staged' in obj || 'unstaged' in obj || 'untracked' in obj) {
    return {
      kind: 'status',
      data: {
        branch: typeof obj.branch === 'string' ? obj.branch : '',
        staged: entries(obj.staged),
        unstaged: entries(obj.unstaged),
        untracked: Array.isArray(obj.untracked) ? obj.untracked.filter((u): u is string => typeof u === 'string') : [],
        conflicted: entries(obj.conflicted),
        clean: obj.clean === true,
      },
    }
  }
  return { kind: 'text' }
}

function useGit(result: ToolViewProps['result']) {
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const parsed = useMemo<GitParsed>(() => (result && !result.isError ? parseGit(text) : { kind: 'text' }), [result, text])
  return { text, parsed }
}

function statusCount(data: GitStatus): number {
  return data.staged.length + data.unstaged.length + data.untracked.length + data.conflicted.length
}

function headerSummary(input: unknown): string {
  return (
    inputString(input, ['branch']) ||
    inputString(input, ['message']) ||
    inputString(input, ['files', 'paths']) ||
    inputString(input, ['worktree', 'name']) ||
    extractPath(input)
  )
}

export function GitHeader({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const action = gitAction(input)
  const summary = headerSummary(input)
  const { parsed } = useGit(result)
  let chip: ReactNode = null
  if (parsed.kind === 'status') {
    const count = statusCount(parsed.data)
    chip = count === 0 ? (
      <ToolChip tone="success" mono={false}>{t('tool.git.clean')}</ToolChip>
    ) : (
      <ToolChip tone="neutral">{t('tool.git.changes', { count })}</ToolChip>
    )
  } else if (parsed.kind === 'diff') {
    const stats = diffFilesStats(parsed.files)
    chip = (
      <>
        {parsed.files.length > 0 && <ToolChip tone="outline">{t('tool.edit.multiFiles', { count: parsed.files.length })}</ToolChip>}
        <DiffCountChips additions={stats.additions} deletions={stats.deletions} />
      </>
    )
  } else if (parsed.kind === 'log') {
    chip = <ToolChip tone="neutral">{t('tool.git.commits', { count: parsed.commits.length })}</ToolChip>
  } else if (parsed.kind === 'branch') {
    chip = <ToolChip tone="neutral">{t('tool.git.branches', { count: parsed.branches.length })}</ToolChip>
  }
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      <span className="shrink-0 font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]">{action || toolName}</span>
      {summary && (
        <span className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={summary}>
          {summary}
        </span>
      )}
      {!summary && <span className="min-w-0 flex-1" />}
      {parsed.kind === 'status' && parsed.data.branch && (
        <ToolChip tone="outline" title={parsed.data.branch}>
          {t('tool.git.branch', { branch: parsed.data.branch })}
        </ToolChip>
      )}
      {chip}
    </span>
  )
}

function StatusGroup({ title, items, tone }: { title: string; items: Array<{ path: string; status: string }>; tone: string }) {
  if (items.length === 0) return null
  return (
    <div className="min-w-0">
      <div className="mb-0.5 text-[10px] uppercase tracking-[0.14em] text-[var(--color-outline)]">
        {title} · {items.length}
      </div>
      <ul className="space-y-px">
        {items.map((item, idx) => (
          <li key={`${item.path}-${idx}`} className="flex min-w-0 items-center gap-2 text-[11px]">
            <span className={`w-4 shrink-0 text-center font-[var(--font-mono)] text-[10.5px] font-semibold ${tone}`}>{item.status || '?'}</span>
            <FilePathLink path={item.path} className="flex min-w-0 flex-1">
              <PathText path={item.path} className="text-[11px]" />
            </FilePathLink>
          </li>
        ))}
      </ul>
    </div>
  )
}

function StatusView({ data, t }: { data: GitStatus; t: Translator }) {
  if (statusCount(data) === 0) {
    return (
      <div className="flex items-center gap-1.5 rounded-md border border-[var(--color-success)]/30 bg-[var(--color-success)]/8 px-3 py-2 text-[11px] text-[var(--color-success)]">
        <span className="material-symbols-outlined text-[14px]">check_circle</span>
        {t('tool.git.clean')}
        {data.branch && <span className="font-[var(--font-mono)] text-[var(--color-text-tertiary)]">· {data.branch}</span>}
      </div>
    )
  }
  return (
    <div className="min-w-0 space-y-2 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
      <StatusGroup title={t('tool.git.conflicted')} items={data.conflicted} tone="text-[var(--color-error)]" />
      <StatusGroup title={t('tool.git.staged')} items={data.staged} tone="text-[var(--color-success)]" />
      <StatusGroup title={t('tool.git.unstaged')} items={data.unstaged} tone="text-[var(--color-warning)]" />
      <StatusGroup
        title={t('tool.git.untracked')}
        items={data.untracked.map((path) => ({ path, status: '?' }))}
        tone="text-[var(--color-text-tertiary)]"
      />
    </div>
  )
}

function parseGitDate(raw: string): number {
  const direct = Date.parse(raw)
  if (Number.isFinite(direct)) return direct
  const iso = raw.trim().replace(' ', 'T').replace(/\s+([+-]\d{2})(\d{2})$/, '$1:$2')
  return Date.parse(iso)
}

function LogView({ commits }: { commits: GitCommit[] }) {
  return (
    <ul className="max-h-[360px] min-w-0 divide-y divide-[var(--color-border)]/40 overflow-y-auto rounded-md border border-[var(--color-border)] bg-[var(--color-surface)]">
      {commits.map((commit, idx) => {
        const time = parseGitDate(commit.date)
        return (
          <li key={`${commit.hash}-${idx}`} className="flex min-w-0 items-start gap-2 px-3 py-1.5">
            <span
              className="mt-px shrink-0 rounded bg-[var(--color-surface-container-high)] px-1 font-[var(--font-mono)] text-[10.5px] text-[var(--color-text-secondary)]"
              title={commit.hash}
            >
              {commit.hash.slice(0, 7)}
            </span>
            <div className="min-w-0 flex-1">
              <div className="text-[11.5px] text-[var(--color-text-primary)] [overflow-wrap:anywhere]">{commit.message}</div>
              <div className="truncate text-[10.5px] text-[var(--color-text-tertiary)]" title={`${commit.author} <${commit.email}> · ${commit.date}`}>
                {commit.author}
                {Number.isFinite(time) ? ` · ${formatRelativeTime(time)}` : commit.date ? ` · ${commit.date}` : ''}
              </div>
            </div>
            <IconCopyButton text={commit.hash} label={commit.hash} />
          </li>
        )
      })}
    </ul>
  )
}

function GitDetailView({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const action = gitAction(input)
  const { text, parsed } = useGit(result)
  const rows: MetaRow[] = []
  const branch = inputString(input, ['branch'])
  const message = inputString(input, ['message'])
  const files = inputString(input, ['files', 'paths'])
  const path = extractPath(input)
  if (branch) rows.push({ label: t('tool.git.branchLabel'), value: branch })
  if (message) rows.push({ label: t('tool.meta.description'), value: message, multiline: true, mono: false })
  if (files) rows.push({ label: t('tool.meta.path'), value: files })
  if (path) rows.push({ label: t('tool.meta.repo'), value: <FilePathLink path={path} />, title: path })
  const cached = inputBool(input, 'cached') === true

  return (
    <div className="min-w-0 space-y-2">
      {(rows.length > 0 || cached) && (
        <div className="space-y-1">
          <MetaRows rows={rows} />
          {cached && <ToolChip tone="outline">{t('tool.git.cached')}</ToolChip>}
        </div>
      )}
      {!result ? null : result.isError ? (
        <ErrorBanner title={action || toolName} text={text || t('tool.status.failed')} />
      ) : parsed.kind === 'status' ? (
        <StatusView data={parsed.data} t={t} />
      ) : parsed.kind === 'diff' ? (
        parsed.files.length === 0 ? (
          <div className="text-[11px] text-[var(--color-text-tertiary)]">{t('tool.git.noDiff')}</div>
        ) : (
          <div className="space-y-2">
            {parsed.files.map((file, idx) => (
              <DiffViewer key={`${file.path}-${idx}`} filePath={file.path} hunks={file.hunks} />
            ))}
          </div>
        )
      ) : parsed.kind === 'log' ? (
        <LogView commits={parsed.commits} />
      ) : parsed.kind === 'branch' ? (
        <ul className="space-y-px rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-1.5">
          {parsed.branches.map((b) => (
            <li key={b.name} className="flex min-w-0 items-center gap-2 font-[var(--font-mono)] text-[11px]">
              <span className={`material-symbols-outlined shrink-0 text-[12px] ${b.current ? 'text-[var(--color-success)]' : 'text-[var(--color-outline)]'}`}>
                {b.current ? 'radio_button_checked' : 'radio_button_unchecked'}
              </span>
              <span className={`min-w-0 truncate ${b.current ? 'text-[var(--color-text-primary)]' : 'text-[var(--color-text-secondary)]'}`} title={b.name}>
                {b.name}
              </span>
              {b.current && <ToolChip tone="success">{t('tool.git.current')}</ToolChip>}
            </li>
          ))}
        </ul>
      ) : text.trim() ? (
        <CodeViewer code={text} language={/^diff --git/m.test(text) ? 'diff' : 'text'} maxLines={24} />
      ) : (
        <div className="text-[11px] text-[var(--color-text-tertiary)]">{t('tool.noOutput')}</div>
      )}
    </div>
  )
}

export const GitDetail = withToolLinkScope(GitDetailView)
