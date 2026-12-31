// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { memo, useMemo, useState, type ReactNode } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { useTranslation, type TranslationKey } from '../../../i18n'
import { ToolResultBlock } from '../ToolResultBlock'
import { findFileReferences } from '../../../lib/fileLinks'
import { basename, extractPath, extractTextContent, inputNumber, inputString } from '../../../utils/toolFormatters'
import { normalizeEol } from '../../../lib/diffParse'
import { CappedMarkdown, ErrorBanner, FilePathLink, IconCopyButton, MetaRows, SectionLabel, type MetaRow } from './ToolPrimitives'
import { ScopedFileLink, withToolLinkScope } from './ToolLinkScope'

const LSP_OPERATION_KEYS: Record<string, TranslationKey> = {
  goto_definition: 'tool.lsp.gotoDefinition',
  find_references: 'tool.lsp.findReferences',
  hover: 'tool.lsp.hover',
  document_symbols: 'tool.lsp.documentSymbols',
  workspace_symbols: 'tool.lsp.workspaceSymbols',
  diagnostics: 'tool.lsp.diagnostics',
  call_hierarchy: 'tool.lsp.callHierarchy',
  list_servers: 'tool.lsp.listServers',
  shutdown_server: 'tool.lsp.shutdownServer',
  restart_server: 'tool.lsp.restartServer',
  server_status: 'tool.lsp.serverStatus',
}

const MARKDOWN_TOOLS = new Set(['multi_persona_review', 'scenario_matrix', 'security_audit', 'code_review', 'code_to_spec'])
const LINK_LINE_LIMIT = 400

function operationOf(toolName: string, input: unknown): string {
  return inputString(input, toolName === 'lsp' ? ['operation', 'action', 'method'] : ['operation', 'action', 'method', 'kind', 'mode'])
}

function operationLabel(operation: string, t: Translator): string {
  const key = LSP_OPERATION_KEYS[operation]
  return key ? t(key) : operation.replace(/_/g, ' ')
}

function symbolOf(input: unknown): string {
  return inputString(input, ['symbol', 'symbol_name', 'name', 'query', 'selector', 'target', 'spec', 'signature', 'focus', 'topic'])
}

function locationOf(input: unknown): { path: string; line?: number; column?: number } {
  return {
    path: inputString(input, ['path', 'file_path', 'file', 'filepath']) || extractPath(input),
    line: inputNumber(input, ['line', 'line_number']),
    column: inputNumber(input, ['character', 'column', 'col']),
  }
}

function prettyText(text: string): string {
  const trimmed = text.trim()
  if (!(trimmed.startsWith('{') || trimmed.startsWith('['))) return text
  try {
    return JSON.stringify(JSON.parse(trimmed), null, 2)
  } catch {
    return text
  }
}

const LinkifiedLine = memo(function LinkifiedLine({ line }: { line: string }) {
  const refs = useMemo(() => (line.length <= 2000 ? findFileReferences(line) : []), [line])
  if (refs.length === 0) return <>{line.length > 0 ? line : '\u00a0'}</>
  const parts: ReactNode[] = []
  let cursor = 0
  refs.forEach((ref, idx) => {
    if (ref.start > cursor) parts.push(line.slice(cursor, ref.start))
    parts.push(
      <ScopedFileLink key={idx} fileRef={ref.ref} className="text-[var(--color-text-accent)]">
        {ref.text}
      </ScopedFileLink>,
    )
    cursor = ref.end
  })
  if (cursor < line.length) parts.push(line.slice(cursor))
  return <>{parts}</>
})

function LinkifiedOutput({ text }: { text: string }) {
  const t = useTranslation()
  const [showAll, setShowAll] = useState(false)
  const lines = useMemo(() => normalizeEol(prettyText(text)).replace(/\n+$/, '').split('\n'), [text])
  const visible = showAll ? lines : lines.slice(0, LINK_LINE_LIMIT)
  return (
    <div className="min-w-0 space-y-1">
      <SectionLabel actions={<IconCopyButton text={text} label={t('common.copy')} />}>{t('tool.output.label')}</SectionLabel>
      <div className="max-h-[360px] overflow-auto rounded-md border border-[var(--color-border)] bg-[var(--color-code-bg)] px-3 py-2 font-[var(--font-mono)] text-[11px] leading-[1.5] text-[var(--color-code-fg)]">
        {visible.map((line, idx) => (
          <div key={idx} className="whitespace-pre-wrap [overflow-wrap:anywhere]">
            <LinkifiedLine line={line} />
          </div>
        ))}
      </div>
      {lines.length > visible.length && (
        <button
          type="button"
          onClick={() => setShowAll(true)}
          className="text-[10.5px] font-medium text-[var(--color-text-accent)] hover:underline"
        >
          {t('tool.output.showMoreLines', { count: lines.length - visible.length })}
        </button>
      )}
    </div>
  )
}

export function CodeIntelHeader({ toolName, input }: ToolViewProps) {
  const t = useTranslation()
  const operation = operationOf(toolName, input)
  const symbol = symbolOf(input)
  const loc = locationOf(input)
  const position = loc.path
    ? `${basename(loc.path)}${loc.line !== undefined ? `:${loc.line}${loc.column !== undefined ? `:${loc.column}` : ''}` : ''}`
    : ''
  const label = [operation ? operationLabel(operation, t) : '', symbol].filter(Boolean).join(' · ') || toolName
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      <span className="min-w-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={label}>
        {label}
      </span>
      {position && (
        <span className="min-w-0 max-w-[45%] shrink truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={loc.path}>
          {position}
        </span>
      )}
    </span>
  )
}

function CodeIntelDetailView({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const operation = operationOf(toolName, input)
  const symbol = symbolOf(input)
  const loc = locationOf(input)
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const rows: MetaRow[] = []
  if (operation) rows.push({ label: t('tool.meta.operation'), value: operationLabel(operation, t) })
  if (loc.path) {
    rows.push({
      label: t('tool.meta.location'),
      value: <FilePathLink path={loc.path} line={loc.line} column={loc.column} />,
      title: loc.path,
    })
  }
  if (symbol) rows.push({ label: t('tool.meta.symbol'), value: symbol, multiline: true })

  return (
    <div className="min-w-0 space-y-2">
      <MetaRows rows={rows} />
      {!result ? null : result.isError ? (
        <ErrorBanner text={text || t('tool.status.failed')} />
      ) : MARKDOWN_TOOLS.has(toolName) && text.trim() ? (
        <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
          <CappedMarkdown content={text} />
        </div>
      ) : text.trim() ? (
        <LinkifiedOutput text={text} />
      ) : (
        <ToolResultBlock content={result.content} isError={false} standalone={false} />
      )}
    </div>
  )
}

export const CodeIntelDetail = withToolLinkScope(CodeIntelDetailView)
