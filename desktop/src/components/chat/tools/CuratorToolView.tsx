// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { useChatStore } from '../../../stores/chatStore'
import { extractTextContent, inputArray, inputBool, inputString } from '../../../utils/toolFormatters'
import { parseCuratorSessionReport, stripToolErrorPrefix } from '../../../utils/parseCuratorMd'
import {
  CappedMarkdown,
  CappedText,
  MetaRows,
  RunningLine,
  ToolChip,
  type ChipTone,
  type MetaRow,
} from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

export const CURATOR_TOOL_NAMES: ReadonlySet<string> = new Set([
  'enter_curator_mode',
  'exit_curator_mode',
  'curator_collect',
  'curator_deep_collect',
  'curator_git_reference',
  'curator_local_reference',
  'curator_template_list',
  'curator_template_apply',
])

type ReceiptMark = 'ok' | 'existing' | 'failed' | 'skipped'

type Receipt = { mark: ReceiptMark; text: string }

type GateSection = { title: string; items: string[] }

const RECEIPT_RE = /^\s*\d+\.\s+(✓|✗|=|⏭)\s+(.*)$/
const FETCHED_RE = /fetched (\d+)\/(\d+) sources/
const REGISTERED_ID_RE = /\[(?:S|G|L)\d+\]/
const ALREADY_RE = /already registered as (\[(?:S|G|L)\d+\])/
const APPLIED_RE = /^Applied template `([^`]+)`/

function resultText(result: ToolViewProps['result']): string {
  return result ? stripToolErrorPrefix(extractTextContent(result.content)).trim() : ''
}

function receiptMark(symbol: string): ReceiptMark {
  if (symbol === '✓') return 'ok'
  if (symbol === '=') return 'existing'
  if (symbol === '⏭') return 'skipped'
  return 'failed'
}

function parseReceipts(text: string): { receipts: Receipt[]; rest: string } {
  const receipts: Receipt[] = []
  const rest: string[] = []
  for (const line of text.split('\n')) {
    const match = RECEIPT_RE.exec(line)
    if (match) {
      receipts.push({ mark: receiptMark(match[1] ?? ''), text: (match[2] ?? '').trim() })
    } else {
      rest.push(line)
    }
  }
  return { receipts, rest: rest.join('\n').trim() }
}

function parseGateReport(text: string): { lead: string; sections: GateSection[] } {
  const lines = text.split('\n')
  const lead: string[] = []
  const sections: GateSection[] = []
  let current: GateSection | null = null
  for (const raw of lines) {
    const line = raw.trimEnd()
    if (!line.trim()) continue
    const item = /^\s*-\s+(.*)$/.exec(line)
    if (item && current) {
      current.items.push(item[1] ?? '')
      continue
    }
    if (/^\S.*:$/.test(line) && !line.startsWith('exit_curator_mode')) {
      current = { title: line.slice(0, -1), items: [] }
      sections.push(current)
      continue
    }
    if (current && current.items.length > 0 && /^\s{2,}/.test(raw)) {
      const last = current.items.length - 1
      current.items[last] = `${current.items[last]} ${line.trim()}`
      continue
    }
    if (current) {
      current.items.push(line.trim())
    } else {
      lead.push(line.trim())
    }
  }
  return { lead: lead.join('\n'), sections }
}

function markIcon(mark: ReceiptMark): { icon: string; cls: string } {
  switch (mark) {
    case 'ok':
      return { icon: 'check_circle', cls: 'text-[var(--color-success)]' }
    case 'existing':
      return { icon: 'bookmark', cls: 'text-[var(--color-secondary)]' }
    case 'skipped':
      return { icon: 'schedule', cls: 'text-[var(--color-text-tertiary)]' }
    default:
      return { icon: 'cancel', cls: 'text-[var(--color-error)]' }
  }
}

function ReceiptList({ receipts }: { receipts: Receipt[] }) {
  return (
    <ul className="space-y-1 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
      {receipts.map((receipt, idx) => {
        const icon = markIcon(receipt.mark)
        return (
          <li key={`${idx}-${receipt.text.slice(0, 24)}`} className="flex min-w-0 items-start gap-2 text-[12px] leading-snug">
            <span className={`material-symbols-outlined mt-px shrink-0 text-[14px] ${icon.cls}`}>{icon.icon}</span>
            <span className="min-w-0 flex-1 text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">{receipt.text}</span>
          </li>
        )
      })}
    </ul>
  )
}

function sessionStateLabel(state: string | null, t: Translator): { label: string; tone: ChipTone } | null {
  switch (state) {
    case 'opened':
      return { label: t('tool.curator.opened'), tone: 'success' }
    case 'reopened':
      return { label: t('tool.curator.reopened'), tone: 'info' }
    case 'resumed':
      return { label: t('tool.curator.resumed'), tone: 'neutral' }
    default:
      return null
  }
}

function referenceItems(toolName: string, input: unknown): number {
  return inputArray(input, toolName === 'curator_git_reference' ? 'repos' : 'projects').length
}

function countMarks(receipts: Receipt[], mark: ReceiptMark): number {
  return receipts.filter((r) => r.mark === mark).length
}

function HeaderText({ primary, secondary }: { primary: string; secondary?: string }) {
  return (
    <span className="min-w-0 flex-1 truncate text-[12px] text-[var(--color-text-secondary)]" title={secondary ? `${primary} · ${secondary}` : primary}>
      <span className="text-[var(--color-text-primary)]">{primary}</span>
      {secondary && <span className="ml-2 text-[var(--color-text-tertiary)]">{secondary}</span>}
    </span>
  )
}

export function CuratorHeader({ toolName, input, result, isStreaming }: ToolViewProps) {
  const t = useTranslation()
  const text = useMemo(() => resultText(result), [result])
  const failed = result?.isError === true

  if (toolName === 'enter_curator_mode') {
    const report = text && !failed ? parseCuratorSessionReport(text) : null
    const state = sessionStateLabel(report?.state ?? null, t)
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2">
        <HeaderText primary={inputString(input, ['intent']) || toolName} />
        {report?.slug && <ToolChip tone="outline" title={report.slug}>{report.slug}</ToolChip>}
        {state && <ToolChip tone={state.tone} mono={false}>{state.label}</ToolChip>}
      </span>
    )
  }

  if (toolName === 'curator_collect') {
    const kind = inputString(input, ['kind']).toLowerCase()
    const primary =
      kind === 'source'
        ? inputString(input, ['title']) || inputString(input, ['url'])
        : inputString(input, ['path']) || inputString(input, ['commentary', 'note']) || t('tool.curator.note')
    const already = ALREADY_RE.exec(text)?.[1]
    const registered = already ? '' : (REGISTERED_ID_RE.exec(text)?.[0] ?? '')
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2">
        <ToolChip tone="neutral" mono={false}>{kind === 'source' ? t('tool.curator.source') : t('tool.curator.note')}</ToolChip>
        <HeaderText primary={primary} />
        {!failed && registered && <ToolChip tone="success">{registered}</ToolChip>}
        {!failed && already && <ToolChip tone="info">{t('tool.curator.alreadyRegistered', { id: already })}</ToolChip>}
      </span>
    )
  }

  if (toolName === 'curator_deep_collect') {
    const fetched = FETCHED_RE.exec(text)
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2">
        <HeaderText primary={inputString(input, ['query']) || toolName} />
        {fetched && (
          <ToolChip tone={fetched[1] === '0' ? 'error' : 'success'}>
            {t('tool.curator.fetched', { ok: fetched[1] ?? '0', total: fetched[2] ?? '0' })}
          </ToolChip>
        )}
      </span>
    )
  }

  if (toolName === 'curator_git_reference' || toolName === 'curator_local_reference') {
    const { receipts } = parseReceipts(text)
    const ok = countMarks(receipts, 'ok') + countMarks(receipts, 'existing')
    const bad = countMarks(receipts, 'failed')
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2">
        <HeaderText
          primary={toolName === 'curator_git_reference' ? t('tool.curator.gitReferences') : t('tool.curator.localReferences')}
          secondary={t('tool.curator.items', { count: referenceItems(toolName, input) })}
        />
        {ok > 0 && <ToolChip tone="success">{t('tool.curator.registeredCount', { count: ok })}</ToolChip>}
        {bad > 0 && <ToolChip tone="error">{t('tool.curator.failedCount', { count: bad })}</ToolChip>}
      </span>
    )
  }

  if (toolName === 'curator_template_apply') {
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2">
        <HeaderText primary={t('tool.curator.templateApply')} secondary={inputString(input, ['template'])} />
        {!failed && APPLIED_RE.test(text) && <ToolChip tone="success" mono={false}>{t('tool.curator.applied')}</ToolChip>}
      </span>
    )
  }

  if (toolName === 'curator_template_list') {
    return <HeaderText primary={t('tool.curator.templateList')} />
  }

  const abandon = inputBool(input, 'abandon') === true
  const running = !result && isStreaming
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2">
      <HeaderText primary={abandon ? t('tool.curator.closeDocument') : t('tool.curator.delivering')} secondary={inputString(input, ['slug'])} />
      {running && <ToolChip tone="accent" mono={false} pulse>{t('tool.curator.validating')}</ToolChip>}
      {failed && <ToolChip tone="error" mono={false}>{t('tool.curator.rejected')}</ToolChip>}
      {result && !failed && <ToolChip tone="neutral" mono={false}>{abandon ? t('tool.curator.abandoned') : t('tool.curator.finished')}</ToolChip>}
    </span>
  )
}

function GateReport({ text }: { text: string }) {
  const report = useMemo(() => parseGateReport(text), [text])
  if (report.sections.length === 0) {
    return <CappedText text={text} maxLines={30} tone="error" />
  }
  return (
    <div className="space-y-2 rounded-md border border-[var(--color-error)]/35 bg-[var(--color-error-container)]/30 px-3 py-2">
      {report.lead && <div className="text-[12px] font-medium text-[var(--color-error)] [overflow-wrap:anywhere]">{report.lead}</div>}
      {report.sections.map((section, idx) => (
        <div key={`${idx}-${section.title}`} className="space-y-1">
          <div className="text-[11px] font-semibold text-[var(--color-text-primary)] [overflow-wrap:anywhere]">{section.title}</div>
          <ul className="space-y-1">
            {section.items.map((item, itemIdx) => (
              <li key={`${itemIdx}-${item.slice(0, 24)}`} className="flex min-w-0 items-start gap-1.5 text-[11.5px] leading-snug text-[var(--color-text-secondary)]">
                <span className="material-symbols-outlined mt-px shrink-0 text-[13px] text-[var(--color-error)]">priority_high</span>
                <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{item}</span>
              </li>
            ))}
          </ul>
        </div>
      ))}
    </div>
  )
}

function ContinueWritingButton({ sessionId }: { sessionId: string }) {
  const t = useTranslation()
  const continueCuratorWriting = useChatStore((s) => s.continueCuratorWriting)
  const busy = useChatStore((s) => (s.sessions[sessionId]?.chatState ?? 'idle') !== 'idle')
  return (
    <button
      type="button"
      disabled={busy}
      onClick={(e) => {
        e.stopPropagation()
        continueCuratorWriting(sessionId)
      }}
      className="inline-flex items-center gap-1 rounded-md bg-[var(--color-curator-accent)] px-2.5 py-1 text-[11px] font-semibold text-[var(--color-on-curator-accent)] transition-colors hover:bg-[var(--color-curator-accent-hover)] disabled:cursor-not-allowed disabled:opacity-50"
    >
      <span className="material-symbols-outlined text-[14px]">edit_note</span>
      {t('curator.continueWriting')}
    </button>
  )
}

function CuratorDetailView({ toolName, input, result, isStreaming, parentSessionId }: ToolViewProps) {
  const t = useTranslation()
  const text = useMemo(() => resultText(result), [result])
  const failed = result?.isError === true

  if (toolName === 'exit_curator_mode') {
    if (!result) {
      return isStreaming ? <RunningLine label={t('tool.curator.validatingDetail')} /> : null
    }
    if (failed) {
      return (
        <div className="min-w-0 space-y-2">
          <GateReport text={text || t('tool.status.failed')} />
          {parentSessionId && (
            <div className="flex justify-end">
              <ContinueWritingButton sessionId={parentSessionId} />
            </div>
          )}
        </div>
      )
    }
    return <CappedText text={text} maxLines={12} />
  }

  if (toolName === 'curator_template_list') {
    return text ? <CappedMarkdown content={text} /> : null
  }

  const rows: MetaRow[] = []
  const push = (labelKey: Parameters<Translator>[0], keys: readonly string[], multiline = false) => {
    const value = inputString(input, keys)
    if (value) rows.push({ label: t(labelKey), value, multiline })
  }
  if (toolName === 'enter_curator_mode') {
    push('tool.curator.intent', ['intent'], true)
    push('tool.meta.template', ['template'])
    push('tool.meta.slug', ['slug'])
  } else if (toolName === 'curator_collect') {
    push('tool.meta.title', ['title'], true)
    push('tool.meta.url', ['url'])
    push('tool.meta.path', ['path'])
    push('tool.curator.commentary', ['commentary', 'note'], true)
  } else if (toolName === 'curator_deep_collect') {
    push('tool.meta.query', ['query'], true)
  } else if (toolName === 'curator_template_apply') {
    push('tool.meta.template', ['template'])
  }

  const { receipts, rest } = parseReceipts(text)
  const excerpt = toolName === 'curator_collect' ? inputString(input, ['excerpt']) : ''

  return (
    <div className="min-w-0 space-y-2">
      <MetaRows rows={rows} />
      {excerpt && <CappedText text={excerpt} maxLines={8} tone="muted" />}
      {receipts.length > 0 && <ReceiptList receipts={receipts} />}
      {rest && <CappedText text={rest} maxLines={receipts.length > 0 ? 6 : 16} tone={failed ? 'error' : 'muted'} />}
    </div>
  )
}

export const CuratorDetail = withToolLinkScope(CuratorDetailView)
