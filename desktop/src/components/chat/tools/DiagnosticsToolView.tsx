// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo, useState, type ReactNode } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { useTranslation, type TranslationKey } from '../../../i18n'
import { ToolResultBlock } from '../ToolResultBlock'
import { basename, extractTextContent, inputArray, inputString } from '../../../utils/toolFormatters'
import { parseDiagnosticsText, type Diagnostic, type Severity } from './diagnosticsParse'
import {
  CappedMarkdown,
  CappedText,
  ErrorBanner,
  FilePathLink,
  MetaRows,
  ToolChip,
  type MetaRow,
} from './ToolPrimitives'
import { ImageThumbGrid, absoluteImagePath, localImageUrl } from './ImageThumbs'
import { isTauriRuntime } from '../../../lib/desktopRuntime'
import { openFileReference, resolveWorkspaceRelPath } from '../../../lib/fileLinks'
import { revealInExplorer } from '../../../lib/revealInExplorer'
import { useToolLinkScope, withToolLinkScope } from './ToolLinkScope'

const SEVERITY_STYLE: Record<Severity, { text: string; icon: string; key: TranslationKey }> = {
  error: { text: 'text-[var(--color-error)]', icon: 'error', key: 'tool.severity.error' },
  warning: { text: 'text-[var(--color-warning)]', icon: 'warning', key: 'tool.severity.warning' },
  info: { text: 'text-[var(--color-secondary)]', icon: 'info', key: 'tool.severity.info' },
  hint: { text: 'text-[var(--color-text-tertiary)]', icon: 'lightbulb', key: 'tool.severity.hint' },
}

const ROW_LIMIT = 200

export function DiagnosticRows({
  items,
  resolvePath,
}: {
  items: Diagnostic[]
  resolvePath?: (file: string) => string
}) {
  const t = useTranslation()
  const [showAll, setShowAll] = useState(false)
  const visible = showAll ? items : items.slice(0, ROW_LIMIT)
  return (
    <div className="min-w-0">
      <ul className="max-h-[340px] divide-y divide-[var(--color-border)]/40 overflow-y-auto rounded-md border border-[var(--color-border)] bg-[var(--color-surface)]">
        {visible.map((item, idx) => {
          const style = SEVERITY_STYLE[item.severity]
          return (
            <li key={idx} className="flex min-w-0 items-start gap-2 px-3 py-1.5">
              <span className={`material-symbols-outlined mt-px shrink-0 text-[14px] ${style.text}`} title={t(style.key)}>
                {style.icon}
              </span>
              <div className="min-w-0 flex-1">
                <div className="font-[var(--font-mono)] text-[11px] leading-[1.45] text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">
                  {item.message || t('tool.diagnostics.noMessage')}
                </div>
                {item.file && (
                  <div className="mt-0.5 flex min-w-0 items-center gap-1.5 font-[var(--font-mono)] text-[10.5px] text-[var(--color-text-tertiary)]">
                    <FilePathLink
                      path={resolvePath ? resolvePath(item.file) : item.file}
                      line={item.line}
                      column={item.column}
                      className="truncate"
                    >
                      {item.line !== undefined
                        ? `${item.file}:${item.line}${item.column !== undefined ? `:${item.column}` : ''}`
                        : item.file}
                    </FilePathLink>
                    {item.source && <span className="shrink-0">· {item.source}</span>}
                  </div>
                )}
              </div>
              {item.code && <ToolChip tone={item.severity === 'error' ? 'error' : item.severity === 'warning' ? 'warning' : 'neutral'}>{item.code}</ToolChip>}
            </li>
          )
        })}
      </ul>
      {items.length > ROW_LIMIT && !showAll && (
        <button
          type="button"
          onClick={() => setShowAll(true)}
          className="mt-1 text-[10.5px] font-medium text-[var(--color-text-accent)] hover:underline"
        >
          {t('tool.output.showMoreLines', { count: items.length - ROW_LIMIT })}
        </button>
      )}
    </div>
  )
}

function CountChips({ errors, warnings, infos }: { errors: number; warnings: number; infos: number }) {
  const t = useTranslation()
  return (
    <>
      {errors > 0 && (
        <ToolChip tone="error">{errors === 1 ? t('tool.diagnostics.errorOne') : t('tool.diagnostics.errors', { count: errors })}</ToolChip>
      )}
      {warnings > 0 && (
        <ToolChip tone="warning">
          {warnings === 1 ? t('tool.diagnostics.warningOne') : t('tool.diagnostics.warnings', { count: warnings })}
        </ToolChip>
      )}
      {infos > 0 && errors === 0 && warnings === 0 && (
        <ToolChip tone="info">{t('tool.diagnostics.infos', { count: infos })}</ToolChip>
      )}
    </>
  )
}

function qaActionLabel(action: string, t: Translator): string {
  switch (action) {
    case 'start':
      return t('tool.qa.action.start')
    case 'add_case':
      return t('tool.qa.action.addCase')
    case 'add_finding':
      return t('tool.qa.action.addFinding')
    case 'attach_screenshot':
      return t('tool.qa.action.attachScreenshot')
    case 'attach_console_logs':
      return t('tool.qa.action.attachConsoleLogs')
    case 'add_coverage_entry':
      return t('tool.qa.action.addCoverage')
    case 'record_network_error':
      return t('tool.qa.action.networkError')
    case 'add_test_plan':
      return t('tool.qa.action.testPlan')
    case 'add_analysis_note':
      return t('tool.qa.action.analysisNote')
    case 'add_runbook_section':
      return t('tool.qa.action.runbookSection')
    case 'finalize':
      return t('tool.qa.action.finalize')
    case 'write_doc':
      return t('tool.qa.action.writeDoc')
    default:
      return action
  }
}

function parseJsonObject(text: string): Record<string, unknown> | null {
  const trimmed = text.trim()
  if (!trimmed.startsWith('{')) return null
  try {
    const parsed = JSON.parse(trimmed) as unknown
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? (parsed as Record<string, unknown>) : null
  } catch {
    return null
  }
}

function str(obj: Record<string, unknown> | null, key: string): string {
  const v = obj?.[key]
  return typeof v === 'string' ? v : typeof v === 'number' ? String(v) : ''
}

function stringList(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === 'string' && v.trim().length > 0) : []
}

async function openLocalDocument(path: string, workDir: string | null): Promise<void> {
  if (!path) return
  if (resolveWorkspaceRelPath({ path }, workDir) || !isTauriRuntime()) {
    await openFileReference({ path }, workDir)
    return
  }
  try {
    await revealInExplorer(path)
  } catch {
    await openFileReference({ path }, workDir)
  }
}

function DocButton({ path, icon, label }: { path: string; icon: string; label: string }) {
  const scope = useToolLinkScope()
  if (!path) return null
  return (
    <button
      type="button"
      onClick={(e) => {
        e.stopPropagation()
        void openLocalDocument(path, scope.workDir)
      }}
      title={path}
      className="inline-flex max-w-full items-center gap-1 rounded-full border border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container-high)] px-2.5 py-1 text-[10.5px] font-medium text-[var(--color-text-primary)] transition-colors hover:bg-[var(--color-primary-container)] hover:text-[var(--color-on-primary-container)]"
    >
      <span className="material-symbols-outlined text-[12px]">{icon}</span>
      <span className="truncate">{label}</span>
    </button>
  )
}

function caseTone(status: string): 'success' | 'error' | 'warning' | 'neutral' {
  const s = status.toLowerCase()
  if (s === 'passed' || s === 'pass') return 'success'
  if (s === 'failed' || s === 'fail') return 'error'
  if (s === 'blocked') return 'warning'
  return 'neutral'
}

function severityTone(severity: string): 'error' | 'warning' | 'info' | 'neutral' {
  const s = severity.toLowerCase()
  if (s === 'critical' || s === 'high') return 'error'
  if (s === 'medium') return 'warning'
  if (s === 'low' || s === 'info') return 'info'
  return 'neutral'
}

function QaReportDetail({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const scope = useToolLinkScope()
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const data = useMemo(() => parseJsonObject(text), [text])
  const action = inputString(input, ['action'])
  if (result?.isError) return <ErrorBanner title={qaActionLabel(action, t)} text={text || t('tool.status.failed')} />
  const runId = str(data, 'run_id') || inputString(input, ['run_id'])
  const rows: MetaRow[] = []
  if (runId) rows.push({ label: t('tool.qa.runId'), value: runId })
  const title = inputString(input, ['title']) || str(data, 'title')

  let body: ReactNode = null
  switch (action) {
    case 'start': {
      const targets = stringList(input && typeof input === 'object' ? (input as Record<string, unknown>).target_urls : undefined)
      if (title) rows.push({ label: t('tool.meta.title'), value: title })
      if (targets.length > 0) rows.push({ label: t('tool.qa.targets'), value: targets.join('\n'), multiline: true })
      const reportDir = str(data, 'report_dir')
      if (reportDir) rows.push({ label: t('tool.meta.path'), value: <FilePathLink path={reportDir} />, title: reportDir })
      break
    }
    case 'add_case': {
      const status = inputString(input, ['status']) || 'passed'
      const steps = stringList(inputArray(input, 'steps'))
      body = (
        <div className="space-y-1.5">
          <div className="flex min-w-0 items-center gap-2">
            <ToolChip tone={caseTone(status)}>{status}</ToolChip>
            <span className="min-w-0 text-[12px] font-medium text-[var(--color-text-primary)] [overflow-wrap:anywhere]">{title}</span>
          </div>
          {steps.length > 0 && (
            <ol className="list-decimal space-y-0.5 pl-5 text-[11.5px] text-[var(--color-text-secondary)]">
              {steps.map((step, idx) => (
                <li key={idx} className="[overflow-wrap:anywhere]">{step}</li>
              ))}
            </ol>
          )}
        </div>
      )
      break
    }
    case 'add_finding': {
      const severity = inputString(input, ['severity']) || 'medium'
      const category = inputString(input, ['category'])
      const description = inputString(input, ['description'])
      const repro = stringList(inputArray(input, 'repro_steps'))
      const rootCause = inputString(input, ['root_cause'])
      const fix = inputString(input, ['fix_suggestion'])
      body = (
        <div className="space-y-1.5">
          <div className="flex min-w-0 flex-wrap items-center gap-1.5">
            <ToolChip tone={severityTone(severity)}>{severity}</ToolChip>
            {category && <ToolChip tone="outline">{category}</ToolChip>}
            <span className="min-w-0 text-[12px] font-medium text-[var(--color-text-primary)] [overflow-wrap:anywhere]">{title}</span>
          </div>
          {description && <CappedText text={description} maxLines={8} />}
          {repro.length > 0 && (
            <div>
              <div className="text-[10px] uppercase tracking-[0.14em] text-[var(--color-outline)]">{t('tool.qa.repro')}</div>
              <ol className="list-decimal space-y-0.5 pl-5 text-[11.5px] text-[var(--color-text-secondary)]">
                {repro.map((step, idx) => (
                  <li key={idx} className="[overflow-wrap:anywhere]">{step}</li>
                ))}
              </ol>
            </div>
          )}
          {(rootCause || fix) && (
            <MetaRows
              rows={[
                ...(rootCause ? [{ label: t('tool.qa.rootCause'), value: rootCause, multiline: true, mono: false }] : []),
                ...(fix ? [{ label: t('tool.qa.fix'), value: fix, multiline: true, mono: false }] : []),
              ]}
            />
          )}
        </div>
      )
      break
    }
    case 'add_coverage_entry': {
      const url = inputString(input, ['url']) || str(data, 'url')
      const depth = str(data, 'depth') || inputString(input, ['depth'])
      if (url) rows.push({ label: t('tool.meta.url'), value: url, multiline: true })
      body = (
        <div className="flex flex-wrap gap-1.5">
          {depth && <ToolChip tone="outline">{t('tool.qa.depth', { depth })}</ToolChip>}
          {inputString(input, ['http_status']) && <ToolChip tone="neutral">{t('tool.qa.httpStatus', { status: inputString(input, ['http_status']) })}</ToolChip>}
        </div>
      )
      break
    }
    case 'record_network_error': {
      const method = inputString(input, ['method'])
      const url = inputString(input, ['url']) || str(data, 'url')
      const status = str(data, 'status') || inputString(input, ['status'])
      rows.push({ label: t('tool.meta.url'), value: `${method ? `${method} ` : ''}${url}`, multiline: true })
      if (status) rows.push({ label: t('tool.qa.status'), value: status })
      break
    }
    case 'attach_screenshot': {
      const savedTo = str(data, 'saved_to')
      const caption = inputString(input, ['caption'])
      body = savedTo ? (
        <ImageThumbGrid
          images={[
            {
              src: localImageUrl(absoluteImagePath(savedTo, scope.workDir)),
              alt: caption || savedTo,
              caption: caption || undefined,
            },
          ]}
        />
      ) : null
      if (str(data, 'path')) rows.push({ label: t('tool.meta.path'), value: str(data, 'path') })
      break
    }
    case 'attach_console_logs':
      rows.push({ label: t('tool.qa.logs'), value: t('tool.qa.appended', { count: str(data, 'appended') || '0' }) })
      break
    case 'add_test_plan':
      rows.push({
        label: t('tool.qa.action.testPlan'),
        value: t('tool.qa.planCounts', { dimensions: str(data, 'dimensions') || '0', cases: str(data, 'cases_outline') || '0' }),
      })
      break
    case 'add_analysis_note':
    case 'add_runbook_section': {
      const kind = inputString(input, ['category', 'section_kind'])
      const content = inputString(input, ['description', 'body'])
      body = (
        <div className="space-y-1.5">
          <div className="flex min-w-0 flex-wrap items-center gap-1.5">
            {kind && <ToolChip tone="outline">{kind}</ToolChip>}
            <span className="min-w-0 text-[12px] font-medium text-[var(--color-text-primary)] [overflow-wrap:anywhere]">{title}</span>
          </div>
          {content && (
            <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
              <CappedMarkdown content={content} />
            </div>
          )}
        </div>
      )
      break
    }
    case 'finalize': {
      const pii = data?.pii_redacted
      const piiTotal = pii && typeof pii === 'object' ? (pii as Record<string, unknown>).total : undefined
      body = (
        <div className="space-y-1.5">
          <div className="text-[10px] uppercase tracking-[0.14em] text-[var(--color-outline)]">{t('debug.qa.docs.title')}</div>
          <div className="flex flex-wrap gap-1.5">
            <DocButton path={str(data, 'report_path')} icon="assignment_turned_in" label={t('debug.qa.docs.openReport')} />
            <DocButton path={str(data, 'analysis_path')} icon="insights" label={t('debug.qa.docs.openAnalysis')} />
            <DocButton path={str(data, 'runbook_path')} icon="menu_book" label={t('debug.qa.docs.openRunbook')} />
            <DocButton path={str(data, 'tech_doc_path')} icon="description" label={t('tool.qa.openTechDoc')} />
          </div>
          {typeof piiTotal === 'number' && piiTotal > 0 && (
            <ToolChip tone="info" mono={false}>{t('tool.qa.piiRedacted', { count: piiTotal })}</ToolChip>
          )}
        </div>
      )
      break
    }
    case 'write_doc': {
      const docPath = str(data, 'doc_path')
      body = docPath ? (
        <div className="flex flex-wrap gap-1.5">
          <DocButton path={docPath} icon="description" label={str(data, 'relative_path') || basename(docPath)} />
        </div>
      ) : null
      break
    }
    default:
      break
  }

  return (
    <div className="min-w-0 space-y-2">
      <MetaRows rows={rows} />
      {body}
      {!data && text && <ToolResultBlock content={result?.content} isError={false} standalone={false} />}
    </div>
  )
}

export function DiagnosticsHeader({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const parsed = useMemo(
    () => (toolName === 'debug_test_report' || result?.isError ? null : parseDiagnosticsText(text)),
    [toolName, text, result?.isError],
  )
  if (toolName === 'debug_test_report') {
    const action = inputString(input, ['action'])
    const title = inputString(input, ['title'])
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
        <span className="shrink-0 font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]">{qaActionLabel(action, t) || toolName}</span>
        {title && (
          <span className="min-w-0 truncate text-[11.5px] text-[var(--color-text-tertiary)]" title={title}>
            {title}
          </span>
        )}
      </span>
    )
  }
  const scope = inputString(input, ['path', 'file', 'file_path'])
  const label = toolName === 'diagnostics' ? (scope ? basename(scope) : t('tool.diagnostics.workspace')) : toolName
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      <span className="min-w-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={scope || label}>
        {label}
      </span>
      {parsed && <CountChips errors={parsed.errors} warnings={parsed.warnings} infos={parsed.infos} />}
      {parsed && parsed.clean && parsed.items.length === 0 && (
        <ToolChip tone="success" mono={false}>{t('tool.diagnostics.clean')}</ToolChip>
      )}
    </span>
  )
}

function DiagnosticsDetailView(props: ToolViewProps) {
  const { toolName, result } = props
  const t = useTranslation()
  const [raw, setRaw] = useState(false)
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const parsed = useMemo(() => (toolName === 'debug_test_report' ? null : parseDiagnosticsText(text)), [toolName, text])
  if (toolName === 'debug_test_report') return <QaReportDetail {...props} />
  if (!result) return null
  if (result.isError) return <ErrorBanner text={text || t('tool.status.failed')} />
  if (!parsed || parsed.items.length === 0) {
    if (parsed?.clean || !text.trim()) {
      return (
        <div className="flex items-center gap-1.5 rounded-md border border-[var(--color-success)]/30 bg-[var(--color-success)]/8 px-3 py-2 text-[11px] text-[var(--color-success)]">
          <span className="material-symbols-outlined text-[14px]">check_circle</span>
          {t('tool.diagnostics.clean')}
        </div>
      )
    }
    return <ToolResultBlock content={result.content} isError={false} standalone={false} maxLines={24} />
  }
  return (
    <div className="min-w-0 space-y-1.5">
      <DiagnosticRows items={parsed.items} />
      {parsed.summaryLines.length > 0 && (
        <div className="font-[var(--font-mono)] text-[10.5px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">
          {parsed.summaryLines.join(' · ')}
        </div>
      )}
      <button
        type="button"
        onClick={() => setRaw((v) => !v)}
        className="text-[10.5px] font-medium text-[var(--color-text-accent)] hover:underline"
      >
        {raw ? t('tool.showLess') : t('tool.output.viewPlain')}
      </button>
      {raw && <ToolResultBlock content={result.content} isError={false} standalone={false} maxLines={40} />}
    </div>
  )
}

export const DiagnosticsDetail = withToolLinkScope(DiagnosticsDetailView)
