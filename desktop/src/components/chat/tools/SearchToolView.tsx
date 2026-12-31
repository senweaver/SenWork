// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { memo, useMemo, useState, type ReactNode } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { ToolResultBlock } from '../ToolResultBlock'
import { extractTextContent, inputBool, inputString } from '../../../utils/toolFormatters'
import {
  contentSearchHitCount,
  parseCodebaseSearch,
  parseContentSearch,
  parseDeepSearch,
  parseMessageSearch,
  type ContentSearchResult,
  type MessageSearchResult,
  type SearchFileGroup,
} from './searchParse'
import { prismLanguageForPath, tokenizeLines, tokenStyle } from './syntaxTokens'
import { CappedMarkdown, CappedText, ErrorBanner, FilePathLink, PathText, ToolChip } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'
import { formatRelativeTime } from '../../../lib/formatRelativeTime'

const POPOVER_PREVIEW_LIMIT = 12
const GROUP_RENDER_LIMIT = 60
const LINE_PREVIEW_CHARS = 400
const MESSAGE_RENDER_LIMIT = 100

const SEMANTIC_TOOLS = new Set(['codebase_search', 'workspace_deep_search', 'tool_search'])
const CONTENT_TOOLS = new Set(['content_search', 'Grep', 'grep'])
const MESSAGE_TOOLS = new Set(['discord_search'])

function searchQuery(input: unknown): string {
  return inputString(input, ['pattern', 'query', 'q', 'regex', 'search', 'keyword', 'text'])
}

function searchScope(input: unknown): string {
  return inputString(input, ['path', 'directory', 'dir', 'cwd'])
}

function includeGlob(input: unknown): string {
  return inputString(input, ['include', 'glob', 'file_pattern', 'type'])
}

export function getSearchVerb({ toolName }: ToolViewProps, t: Translator): string | null {
  return SEMANTIC_TOOLS.has(toolName) || MESSAGE_TOOLS.has(toolName) ? t('tool.verb.searchedSemantic') : null
}

type ParsedSearch =
  | { kind: 'content'; data: ContentSearchResult }
  | { kind: 'codebase'; data: ReturnType<typeof parseCodebaseSearch> }
  | { kind: 'deep'; data: ReturnType<typeof parseDeepSearch> }
  | { kind: 'messages'; data: MessageSearchResult }
  | { kind: 'raw' }

function useParsedSearch(toolName: string, input: unknown, result: ToolViewProps['result']): { text: string; parsed: ParsedSearch } {
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const outputMode = inputString(input, ['output_mode', 'mode'])
  const parsed = useMemo<ParsedSearch>(() => {
    if (!text || result?.isError) return { kind: 'raw' }
    if (toolName === 'codebase_search') return { kind: 'codebase', data: parseCodebaseSearch(text) }
    if (toolName === 'workspace_deep_search') return { kind: 'deep', data: parseDeepSearch(text) }
    if (CONTENT_TOOLS.has(toolName)) return { kind: 'content', data: parseContentSearch(text, outputMode) }
    if (MESSAGE_TOOLS.has(toolName)) {
      const data = parseMessageSearch(text)
      return data.hits.length > 0 || data.empty ? { kind: 'messages', data } : { kind: 'raw' }
    }
    return { kind: 'raw' }
  }, [text, toolName, outputMode, result?.isError])
  return { text, parsed }
}

function hitCountOf(parsed: ParsedSearch): { hits: number; files?: number } | null {
  switch (parsed.kind) {
    case 'content': {
      const d = parsed.data
      if (d.noMatches) return { hits: 0 }
      const hits = contentSearchHitCount(d)
      if (hits === 0 && d.groups.length === 0) return null
      return { hits, files: d.totalFiles ?? (d.groups.length || d.files.length || d.counts.length || undefined) }
    }
    case 'codebase':
      return { hits: parsed.data.hits.length }
    case 'deep':
      return { hits: parsed.data.hits.length }
    case 'messages':
      return { hits: parsed.data.total ?? parsed.data.hits.length }
    default:
      return null
  }
}

function hitLabel(count: number, t: Translator): string {
  return count === 1 ? t('tool.search.hitOne') : t('tool.search.hits', { count: count.toLocaleString() })
}

export function SearchHeader({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const query = searchQuery(input)
  const scope = searchScope(input)
  const { parsed } = useParsedSearch(toolName, input, result)
  const count = result?.isError ? null : hitCountOf(parsed)
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      <span
        className={`min-w-0 truncate font-[var(--font-mono)] text-[12px] ${query ? 'text-[var(--color-text-primary)]' : 'italic text-[var(--color-text-tertiary)]'}`}
        title={query || undefined}
      >
        {query || t('tool.search.emptyPattern')}
      </span>
      {scope && scope !== '.' && (
        <span className="min-w-0 max-w-[30%] truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={scope}>
          {scope}
        </span>
      )}
      {count && (
        <ToolChip tone={count.hits === 0 ? 'outline' : 'neutral'} title={count.files !== undefined ? t('tool.search.inFiles', { count: count.files }) : undefined}>
          {count.hits === 0 ? t('tool.search.noMatches') : hitLabel(count.hits, t)}
        </ToolChip>
      )}
    </span>
  )
}

function buildMatcher(pattern: string, literal: boolean): RegExp | null {
  if (!pattern) return null
  try {
    const source = literal ? pattern.replace(/[.*+?^${}()|[\]\\]/g, '\\$&') : pattern
    return new RegExp(source, 'g')
  } catch {
    return null
  }
}

function highlightMatches(text: string, matcher: RegExp | null): ReactNode {
  const view = text.length > LINE_PREVIEW_CHARS ? `${text.slice(0, LINE_PREVIEW_CHARS)}…` : text
  if (!matcher) return view
  const attempt = (re: RegExp): ReactNode[] | null => {
    const out: ReactNode[] = []
    let last = 0
    let key = 0
    re.lastIndex = 0
    let m: RegExpExecArray | null
    let guard = 0
    while ((m = re.exec(view)) !== null && guard < 50) {
      guard++
      if (m[0].length === 0) {
        re.lastIndex++
        continue
      }
      if (m.index > last) out.push(view.slice(last, m.index))
      out.push(
        <mark key={key++} className="rounded-[2px] bg-[var(--color-warning)]/25 px-[1px] text-[var(--color-text-primary)]">
          {m[0]}
        </mark>,
      )
      last = m.index + m[0].length
    }
    if (out.length === 0) return null
    if (last < view.length) out.push(view.slice(last))
    return out
  }
  const sensitive = attempt(matcher)
  if (sensitive) return sensitive
  try {
    return attempt(new RegExp(matcher.source, 'gi')) ?? view
  } catch {
    return view
  }
}

const FileGroup = memo(function FileGroup({ group, matcher }: { group: SearchFileGroup; matcher: RegExp | null }) {
  const t = useTranslation()
  return (
    <li className="min-w-0">
      <div className="flex min-w-0 items-center gap-2 bg-[var(--color-surface-container-low)] px-3 py-1">
        <span className="material-symbols-outlined shrink-0 text-[13px] text-[var(--color-outline)]">description</span>
        <FilePathLink path={group.path} line={group.lines.find((l) => l.kind === 'match')?.line} className="flex min-w-0 flex-1">
          <PathText path={group.path} className="text-[11px]" />
        </FilePathLink>
        <span className="shrink-0 font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]">
          {hitLabel(group.matchCount, t)}
        </span>
      </div>
      <div className="overflow-x-auto">
        {group.lines.map((line, idx) =>
          line.kind === 'gap' ? (
            <div key={idx} className="px-3 text-[10px] leading-[1.2] text-[var(--color-text-tertiary)]">
              ⋯
            </div>
          ) : (
            <div
              key={idx}
              className={`flex min-w-0 gap-2 px-3 font-[var(--font-mono)] text-[11px] leading-[1.5] ${
                line.kind === 'context' ? 'text-[var(--color-text-tertiary)] opacity-75' : 'text-[var(--color-text-secondary)]'
              }`}
            >
              <FilePathLink path={group.path} line={line.line} className="w-12 shrink-0 text-right text-[10.5px] text-[var(--color-text-tertiary)]">
                {line.line}
              </FilePathLink>
              <span className="min-w-0 whitespace-pre-wrap [overflow-wrap:anywhere]">
                {line.kind === 'match' ? highlightMatches(line.text, matcher) : line.text.slice(0, LINE_PREVIEW_CHARS)}
              </span>
            </div>
          ),
        )}
      </div>
    </li>
  )
})

function ContentSearchView({ input, data, raw }: { input: unknown; data: ContentSearchResult; raw: string }) {
  const t = useTranslation()
  const [showAll, setShowAll] = useState(false)
  const query = searchQuery(input)
  const literal = inputBool(input, 'literal') === true || inputBool(input, 'fixed_strings') === true
  const matcher = useMemo(() => buildMatcher(query, literal), [query, literal])
  const include = includeGlob(input)
  const scope = searchScope(input)
  const groups = showAll ? data.groups : data.groups.slice(0, GROUP_RENDER_LIMIT)
  const fileList = data.files.length > 0 ? data.files : data.counts.map((c) => c.path)

  return (
    <div className="min-w-0 space-y-2">
      <div className="flex min-w-0 flex-wrap items-center gap-1.5">
        <span className="min-w-0 max-w-full truncate rounded bg-[var(--color-surface-container-high)] px-1.5 py-0.5 font-[var(--font-mono)] text-[11px] text-[var(--color-text-primary)]" title={query}>
          {query || t('tool.search.emptyPattern')}
        </span>
        <ToolChip tone="outline">{literal ? t('tool.search.literal') : t('tool.search.regex')}</ToolChip>
        {include && <ToolChip tone="outline" title={include}>{t('tool.search.include', { glob: include })}</ToolChip>}
        {scope && scope !== '.' && (
          <ToolChip tone="outline" title={scope}>
            {scope}
          </ToolChip>
        )}
        {inputBool(input, 'include_hidden') === true && <ToolChip tone="outline">{t('tool.search.hidden')}</ToolChip>}
        {data.total !== undefined && data.totalFiles !== undefined && (
          <ToolChip tone="neutral">
            {hitLabel(data.total, t)} · {t('tool.search.inFiles', { count: data.totalFiles })}
          </ToolChip>
        )}
      </div>

      {data.noMatches ? (
        <div className="rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-2 text-[11px] text-[var(--color-text-tertiary)]">
          <div>{t('tool.search.noMatches')}</div>
          {data.hints.map((hint, idx) => (
            <div key={idx} className="mt-0.5 [overflow-wrap:anywhere]">
              {hint}
            </div>
          ))}
        </div>
      ) : data.groups.length > 0 ? (
        <div className="overflow-hidden rounded-md border border-[var(--color-border)] bg-[var(--color-surface)]">
          <ul className="max-h-[360px] divide-y divide-[var(--color-border)]/40 overflow-y-auto">
            {groups.map((group, idx) => (
              <FileGroup key={`${group.path}-${idx}`} group={group} matcher={matcher} />
            ))}
          </ul>
          {data.groups.length > groups.length && (
            <button
              type="button"
              onClick={() => setShowAll(true)}
              className="w-full border-t border-[var(--color-border)]/50 px-3 py-1 text-left text-[10.5px] text-[var(--color-text-accent)] hover:underline"
            >
              {t('tool.search.moreFiles', { count: data.groups.length - groups.length })}
            </button>
          )}
        </div>
      ) : fileList.length > 0 ? (
        <ul className="max-h-[320px] divide-y divide-[var(--color-border)]/40 overflow-y-auto rounded-md border border-[var(--color-border)] bg-[var(--color-surface)]">
          {fileList.slice(0, showAll ? fileList.length : 300).map((path, idx) => {
            const count = data.counts.find((c) => c.path === path)?.count
            return (
              <li key={`${path}-${idx}`} className="flex min-w-0 items-center gap-2 px-3 py-1">
                <FilePathLink path={path} className="flex min-w-0 flex-1">
                  <PathText path={path} className="text-[11px]" />
                </FilePathLink>
                {count !== undefined && <span className="shrink-0 font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]">{count}</span>}
              </li>
            )
          })}
        </ul>
      ) : (
        raw.trim() && <ToolResultBlock content={raw} isError={false} standalone={false} />
      )}

      {data.showing && (
        <div className="text-[10.5px] text-[var(--color-text-tertiary)]">
          {t('tool.search.showing', {
            range: `${data.showing.from}–${data.showing.to}`,
            total: data.showing.total.toLocaleString(),
          })}
        </div>
      )}
      {data.notes.length > 0 && (
        <div className="space-y-0.5 text-[10.5px] text-[var(--color-text-tertiary)]">
          {data.notes.slice(0, 8).map((note, idx) => (
            <div key={idx} className="[overflow-wrap:anywhere]">
              {note}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

function SnippetBlock({ path, code, startLine }: { path: string; code: string; startLine: number }) {
  const language = useMemo(() => prismLanguageForPath(path), [path])
  const lines = useMemo(() => code.split('\n').slice(0, 80), [code])
  const tokens = useMemo(() => tokenizeLines(lines.join('\n'), language), [lines, language])
  if (!code.trim()) return null
  const width = `${String(startLine + lines.length).length + 1}ch`
  return (
    <div className="max-h-[240px] overflow-auto rounded-md border border-[var(--color-border)]/60 bg-[var(--color-code-bg)] py-1 font-[var(--font-mono)] text-[11.5px] leading-[1.45]">
      <div className="w-max min-w-full">
        {lines.map((line, idx) => (
          <div key={idx} className="flex">
            <span className="shrink-0 select-none pr-2 text-right text-[10.5px] text-[var(--color-text-tertiary)] opacity-70" style={{ width }}>
              {startLine + idx}
            </span>
            <span className="whitespace-pre pr-3 text-[var(--color-code-fg)]">
              {line.length === 0
                ? '\u00a0'
                : tokens?.[idx]
                  ? tokens[idx]!.map((tk, tIdx) => (
                      <span key={tIdx} style={tokenStyle(tk.types)}>
                        {tk.content}
                      </span>
                    ))
                  : line}
            </span>
          </div>
        ))}
      </div>
    </div>
  )
}

function CodebaseView({ data }: { data: ReturnType<typeof parseCodebaseSearch> }) {
  const t = useTranslation()
  if (data.empty || data.hits.length === 0) {
    return (
      <div className="rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-2 text-[11px] text-[var(--color-text-tertiary)]">
        {t('tool.search.noMatches')}
      </div>
    )
  }
  return (
    <ol className="min-w-0 space-y-2">
      {data.hits.map((hit) => (
        <li key={`${hit.index}-${hit.path}-${hit.line}`} className="min-w-0 space-y-1">
          <div className="flex min-w-0 items-center gap-2 text-[11px]">
            <span className="shrink-0 rounded bg-[var(--color-surface-container-high)] px-1 font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]">
              {hit.index}
            </span>
            <FilePathLink path={hit.path} line={hit.line} className="flex min-w-0 flex-1">
              <PathText path={`${hit.path}:${hit.line}`} className="text-[11px]" />
            </FilePathLink>
          </div>
          <SnippetBlock path={hit.path} code={hit.snippet} startLine={hit.line} />
        </li>
      ))}
    </ol>
  )
}

function DeepSearchView({ data }: { data: ReturnType<typeof parseDeepSearch> }) {
  const t = useTranslation()
  return (
    <div className="min-w-0 space-y-2">
      {data.intent && (
        <div className="rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-1 font-[var(--font-mono)] text-[10.5px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">
          <span className="mr-1.5 uppercase tracking-[0.14em] text-[var(--color-outline)]">{t('tool.search.intent')}</span>
          {data.intent}
        </div>
      )}
      {data.hits.length === 0 ? (
        <div className="text-[11px] text-[var(--color-text-tertiary)]">{t('tool.search.noMatches')}</div>
      ) : (
        <ol className="min-w-0 space-y-2">
          {data.hits.map((hit) => (
            <li key={`${hit.index}-${hit.path}-${hit.startLine}`} className="min-w-0 space-y-1">
              <div className="flex min-w-0 flex-wrap items-center gap-1.5 text-[11px]">
                <span className="shrink-0 rounded bg-[var(--color-surface-container-high)] px-1 font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]">
                  {hit.index}
                </span>
                <FilePathLink path={hit.path} line={hit.startLine} className="flex min-w-0 max-w-full">
                  <PathText path={`${hit.path}:${hit.startLine}-${hit.endLine}`} className="text-[11px]" />
                </FilePathLink>
                {hit.score !== undefined && <ToolChip tone="neutral">{t('tool.search.score', { score: hit.score.toFixed(3) })}</ToolChip>}
                {hit.tokens.slice(0, 6).map((token) => (
                  <ToolChip key={token} tone="outline">
                    {token}
                  </ToolChip>
                ))}
              </div>
              <SnippetBlock path={hit.path} code={hit.snippet} startLine={hit.startLine} />
            </li>
          ))}
        </ol>
      )}
      {data.reflection && (
        <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
          <CappedMarkdown content={data.reflection} />
        </div>
      )}
    </div>
  )
}

function MessagesView({ input, data }: { input: unknown; data: MessageSearchResult }) {
  const t = useTranslation()
  const [showAll, setShowAll] = useState(false)
  const channelId = inputString(input, ['channel_id'])
  const since = inputString(input, ['since'])
  const until = inputString(input, ['until'])
  const hits = showAll ? data.hits : data.hits.slice(0, MESSAGE_RENDER_LIMIT)
  return (
    <div className="min-w-0 space-y-2">
      {(channelId || since || until) && (
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          {channelId && <ToolChip tone="outline" title={channelId}>#{channelId}</ToolChip>}
          {(since || until) && (
            <ToolChip tone="outline" title={`${since || '…'} → ${until || '…'}`}>
              {since || '…'} → {until || '…'}
            </ToolChip>
          )}
        </div>
      )}
      {data.hits.length === 0 ? (
        <div className="rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-2 text-[11px] text-[var(--color-text-tertiary)]">
          {t('tool.search.noMatches')}
        </div>
      ) : (
        <ul className="max-h-[360px] min-w-0 divide-y divide-[var(--color-border)]/40 overflow-y-auto rounded-md border border-[var(--color-border)] bg-[var(--color-surface)]">
          {hits.map((hit, idx) => {
            const time = hit.time ? Date.parse(hit.time) : NaN
            return (
              <li key={idx} className="min-w-0 space-y-0.5 px-3 py-1.5">
                {(hit.author || hit.channel || hit.time || hit.score !== undefined) && (
                  <div className="flex min-w-0 flex-wrap items-center gap-1.5 text-[10.5px] text-[var(--color-text-tertiary)]">
                    {hit.author && (
                      <span className="shrink-0 font-medium text-[var(--color-text-secondary)]">@{hit.author}</span>
                    )}
                    {hit.channel && <span className="min-w-0 truncate font-[var(--font-mono)]">#{hit.channel}</span>}
                    {hit.time && (
                      <span className="shrink-0" title={hit.time}>
                        {Number.isFinite(time) ? formatRelativeTime(time) : hit.time}
                      </span>
                    )}
                    {hit.score !== undefined && (
                      <ToolChip tone="neutral">{t('tool.search.score', { score: `${hit.score}%` })}</ToolChip>
                    )}
                  </div>
                )}
                <CappedText text={hit.content} maxLines={8} />
              </li>
            )
          })}
        </ul>
      )}
      {data.hits.length > hits.length && (
        <button
          type="button"
          onClick={() => setShowAll(true)}
          className="text-[10.5px] font-medium text-[var(--color-text-accent)] hover:underline"
        >
          {t('tool.search.moreHits', { count: (data.hits.length - hits.length).toLocaleString() })}
        </button>
      )}
      {data.notes.length > 0 && (
        <div className="space-y-0.5 text-[10.5px] text-[var(--color-text-tertiary)]">
          {data.notes.slice(0, 8).map((note, idx) => (
            <div key={idx} className="[overflow-wrap:anywhere]">
              {note}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

export function getSearchHoverContent({ toolName, input, result }: ToolViewProps): ReactNode | null {
  if (!result || result.isError || !CONTENT_TOOLS.has(toolName)) return null
  const text = extractTextContent(result.content)
  if (!text) return null
  const data = parseContentSearch(text, inputString(input, ['output_mode', 'mode']))
  const matches: Array<{ path: string; line: number; text: string }> = []
  for (const group of data.groups) {
    for (const line of group.lines) {
      if (line.kind !== 'match') continue
      matches.push({ path: group.path, line: line.line, text: line.text })
      if (matches.length > POPOVER_PREVIEW_LIMIT) break
    }
    if (matches.length > POPOVER_PREVIEW_LIMIT) break
  }
  if (matches.length === 0) return null
  return <HitsPopoverContent matches={matches} total={contentSearchHitCount(data)} />
}

function HitsPopoverContent({ matches, total }: { matches: Array<{ path: string; line: number; text: string }>; total: number }) {
  const t = useTranslation()
  const visible = matches.slice(0, POPOVER_PREVIEW_LIMIT)
  const overflow = Math.max(0, total - visible.length)
  return (
    <div className="max-h-[260px] overflow-y-auto py-1">
      <ul className="divide-y divide-[var(--color-border)]/40">
        {visible.map((hit, idx) => (
          <li key={idx} className="min-w-0 px-2 py-1.5">
            <div className="truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-secondary)]" title={`${hit.path}:${hit.line}`}>
              {hit.path}:{hit.line}
            </div>
            <div className="line-clamp-2 font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">
              {hit.text.slice(0, 240)}
            </div>
          </li>
        ))}
      </ul>
      {overflow > 0 && (
        <div className="border-t border-[var(--color-border)]/40 px-2 py-1 text-[10px] text-[var(--color-text-tertiary)]">
          {t('tool.search.moreHits', { count: overflow.toLocaleString() })}
        </div>
      )}
    </div>
  )
}

function SearchDetailView({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const { text, parsed } = useParsedSearch(toolName, input, result)
  if (!result) return null
  if (result.isError) return <ErrorBanner text={text || t('tool.status.failed')} />
  switch (parsed.kind) {
    case 'content':
      return <ContentSearchView input={input} data={parsed.data} raw={text} />
    case 'codebase':
      return <CodebaseView data={parsed.data} />
    case 'deep':
      return <DeepSearchView data={parsed.data} />
    case 'messages':
      return <MessagesView input={input} data={parsed.data} />
    default:
      return <ToolResultBlock content={result.content} isError={false} standalone={false} maxLines={20} />
  }
}

export const SearchDetail = withToolLinkScope(SearchDetailView)
