// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { useChatStore } from '../../../stores/chatStore'
import { TerminalChrome } from '../TerminalChrome'
import { extractCommand, extractTextContent, inputNumber, inputString } from '../../../utils/toolFormatters'
import { normalizeEol } from '../../../lib/diffParse'
import { formatBytes } from '../../../lib/formatBytes'
import { TerminalOutput } from './AnsiText'
import { CappedText, ErrorBanner, ToolChip } from './ToolPrimitives'
import { formatDuration } from './ExecToolView'
import { withToolLinkScope } from './ToolLinkScope'

type ShellRow = {
  id: string
  command: string
  running: boolean
  exitCode: number | null
  elapsedSecs?: number
  bufferedLines?: number
  totalLines?: number
  droppedLines?: number
  droppedBytes?: number
}

type ProcessState =
  | { kind: 'running'; elapsedSecs?: number }
  | { kind: 'exited'; exitCode: number | null; killed: boolean; elapsedSecs?: number }
  | { kind: 'matched'; elapsedSecs?: number; running?: boolean; line?: string }
  | { kind: 'waitTimeout'; elapsedSecs?: number; patternPending: boolean }
  | { kind: 'terminated'; exitCode: number | null; elapsedSecs?: number }
  | { kind: 'killSent' }
  | { kind: 'notTracked' }
  | { kind: 'none'; id?: string }
  | { kind: 'unknown' }

type ParsedProcess = {
  state: ProcessState
  logs: string
  dropped?: number
  droppedBytes?: number
  shells: ShellRow[] | null
  message: string
}

const LOGS_RUNNING_RE = /^\[(\S+) running for (\d+)s\]$/
const LOGS_EXITED_RE = /^\[(\S+) exited with code (\S+) after (\d+)s\]$/
const LOGS_DROPPED_RE = /^\[(\d+) oldest lines(?: \((\d+) bytes\))?(?: were)? dropped\b/
const OMITTED_MARKER_RE = /^\.\.\. \[(\d+) earlier lines \((\d+) bytes\) omitted from the retained log\] \.\.\.$/
const WAIT_MATCHED_RE = /^(?:pattern matched|matched pattern) after (\d+)s \(running=(true|false)\)(?::\s?(.*))?$/i
const WAIT_EXITED_RE = /exited \((?:exit code: ([^)]*)|code=([^)]*\)?))\) after (\d+)s/i
const WAIT_STILL_RUNNING_RE = /is still running after waiting (\d+)s( and the pattern has not matched yet)?/i
const WAIT_TIMED_OUT_RE = /^timed out after (\d+)s/i
const NOT_TRACKED_RE = /no longer tracked/i
const KILL_ALREADY_EXITED_RE = /had already exited \(exit code: ([^)]*)\)/i
const KILL_TERMINATED_RE = /were terminated(?: after (\d+)s \(exit code: ([^)]*)\))?/i
const KILL_SIGNAL_RE = /kill signal (?:delivered|sent)/i
const KILL_TAIL_MARKER = '--- last output ---'
const NO_SHELLS_RE = /^No background shells? (?:'([^']+)' )?in this session/i

function bgIdFrom(input: unknown): string {
  return inputString(input, ['id', 'bash_id', 'shell_id', 'job_id'])
}

function numberOrUndefined(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined
}

function parseShells(text: string): ShellRow[] | null {
  const trimmed = text.trim()
  if (!trimmed.startsWith('{')) return null
  try {
    const parsed = JSON.parse(trimmed) as { shells?: unknown }
    if (!Array.isArray(parsed.shells)) return null
    const rows: ShellRow[] = []
    for (const raw of parsed.shells) {
      if (!raw || typeof raw !== 'object') continue
      const obj = raw as Record<string, unknown>
      rows.push({
        id: typeof obj.id === 'string' ? obj.id : '',
        command: typeof obj.command === 'string' ? obj.command : '',
        running: obj.running === true,
        exitCode: typeof obj.exit_code === 'number' ? obj.exit_code : null,
        elapsedSecs: numberOrUndefined(obj.elapsed_secs),
        bufferedLines: numberOrUndefined(obj.buffered_lines),
        totalLines: numberOrUndefined(obj.total_lines),
        droppedLines: numberOrUndefined(obj.dropped_lines),
        droppedBytes: numberOrUndefined(obj.dropped_bytes),
      })
    }
    return rows
  } catch {
    return null
  }
}

function parseExitCode(raw: string | undefined): { exitCode: number | null; killed: boolean } {
  if (!raw) return { exitCode: null, killed: false }
  const m = /(-?\d+)/.exec(raw)
  if (m) return { exitCode: Number(m[1]), killed: false }
  return { exitCode: null, killed: /killed/i.test(raw) }
}

function takeOmittedMarker(result: ParsedProcess, logs: string): string {
  const newline = logs.indexOf('\n')
  const first = (newline < 0 ? logs : logs.slice(0, newline)).trim()
  const marker = OMITTED_MARKER_RE.exec(first)
  if (!marker) return logs
  if (result.dropped === undefined) {
    result.dropped = Number(marker[1])
    result.droppedBytes = Number(marker[2])
  }
  return newline < 0 ? '' : logs.slice(newline + 1)
}

function parseProcessText(toolName: string, text: string): ParsedProcess {
  const result: ParsedProcess = { state: { kind: 'unknown' }, logs: '', shells: null, message: '' }
  if (!text) return result
  const normalized = normalizeEol(text)
  if (toolName === 'background_status') {
    result.shells = parseShells(normalized)
    if (!result.shells) {
      const none = NO_SHELLS_RE.exec(normalized.trim())
      if (none) result.state = { kind: 'none', id: none[1] }
      else result.message = normalized.trim()
    }
    return result
  }
  const lines = normalized.split('\n')
  const first = (lines[0] ?? '').trim()
  if (toolName === 'background_logs' || toolName === 'BashOutput') {
    const running = LOGS_RUNNING_RE.exec(first)
    const exited = LOGS_EXITED_RE.exec(first)
    let bodyStart = 0
    if (running) {
      result.state = { kind: 'running', elapsedSecs: Number(running[2]) }
      bodyStart = 1
    } else if (exited) {
      result.state = { kind: 'exited', ...parseExitCode(exited[2]), elapsedSecs: Number(exited[3]) }
      bodyStart = 1
    }
    const dropped = LOGS_DROPPED_RE.exec((lines[bodyStart] ?? '').trim())
    if (dropped) {
      result.dropped = Number(dropped[1])
      if (dropped[2] !== undefined) result.droppedBytes = Number(dropped[2])
      bodyStart++
    }
    result.logs = takeOmittedMarker(result, lines.slice(bodyStart).join('\n'))
    return result
  }
  if (toolName === 'background_wait') {
    const sep = (lines[1] ?? '').trim() === '---' ? 1 : lines.findIndex((l) => l.trim() === '---')
    const head = (sep >= 0 ? lines.slice(0, sep) : lines.slice(0, 1)).join(' ').trim()
    const tail = sep >= 0 ? lines.slice(sep + 1).join('\n') : lines.slice(1).join('\n')
    result.logs = takeOmittedMarker(result, tail)
    const matched = WAIT_MATCHED_RE.exec(sep >= 0 ? first : head)
    const exited = WAIT_EXITED_RE.exec(head)
    const stillRunning = WAIT_STILL_RUNNING_RE.exec(head)
    const timedOut = WAIT_TIMED_OUT_RE.exec(head)
    if (matched) {
      result.state = {
        kind: 'matched',
        elapsedSecs: Number(matched[1]),
        running: matched[2] === 'true',
        line: matched[3] ? matched[3] : undefined,
      }
    } else if (exited) {
      result.state = { kind: 'exited', ...parseExitCode(exited[1] ?? exited[2]), elapsedSecs: Number(exited[3]) }
    } else if (stillRunning) {
      result.state = {
        kind: 'waitTimeout',
        elapsedSecs: Number(stillRunning[1]),
        patternPending: stillRunning[2] !== undefined,
      }
    } else if (timedOut) {
      result.state = { kind: 'waitTimeout', elapsedSecs: Number(timedOut[1]), patternPending: false }
    } else if (NOT_TRACKED_RE.test(head)) {
      result.state = { kind: 'notTracked' }
    } else {
      result.message = head
    }
    return result
  }
  const markerIdx = lines.findIndex((l) => l.trim() === KILL_TAIL_MARKER)
  const head = (markerIdx >= 0 ? lines.slice(0, markerIdx) : lines).join(' ').trim()
  if (markerIdx >= 0) result.logs = lines.slice(markerIdx + 1).join('\n')
  const alreadyExited = KILL_ALREADY_EXITED_RE.exec(head)
  const terminated = alreadyExited ? null : KILL_TERMINATED_RE.exec(head)
  if (alreadyExited) {
    result.state = { kind: 'exited', ...parseExitCode(alreadyExited[1]) }
  } else if (terminated) {
    result.state = {
      kind: 'terminated',
      exitCode: parseExitCode(terminated[2]).exitCode,
      elapsedSecs: terminated[1] !== undefined ? Number(terminated[1]) : undefined,
    }
  } else if (KILL_SIGNAL_RE.test(head)) {
    result.state = { kind: 'killSent' }
  } else if (NOT_TRACKED_RE.test(head)) {
    result.state = { kind: 'notTracked' }
  } else {
    result.message = head
  }
  return result
}

function useOriginCommand(parentSessionId: string | null | undefined, bgId: string): string {
  return useMemo(() => {
    if (!parentSessionId || !bgId) return ''
    const session = useChatStore.getState().sessions[parentSessionId]
    const messages = session?.messages
    if (!messages) return ''
    let toolUseId = ''
    for (const msg of messages) {
      if (msg.type !== 'tool_result') continue
      const text = typeof msg.content === 'string' ? msg.content : extractTextContent(msg.content)
      if (text.includes(bgId)) {
        toolUseId = msg.toolUseId
        break
      }
    }
    if (!toolUseId) return ''
    for (const msg of messages) {
      if (msg.type === 'tool_use' && msg.toolUseId === toolUseId && (msg.toolName === 'shell' || msg.toolName === 'powershell' || msg.toolName === 'Bash')) {
        return extractCommand(msg.input)
      }
    }
    return ''
  }, [parentSessionId, bgId])
}

function ExitCodeChip({ exitCode, t }: { exitCode: number; t: Translator }) {
  return <ToolChip tone={exitCode === 0 ? 'success' : 'error'}>{t('tool.exec.exitCode', { code: exitCode })}</ToolChip>
}

function StateChip({ state, t }: { state: ProcessState; t: Translator }) {
  switch (state.kind) {
    case 'running':
      return (
        <ToolChip tone="accent" pulse>
          {t('tool.status.running')}
        </ToolChip>
      )
    case 'exited':
      if (state.exitCode !== null) return <ExitCodeChip exitCode={state.exitCode} t={t} />
      return state.killed ? (
        <ToolChip tone="warning">{t('tool.process.terminated')}</ToolChip>
      ) : (
        <ToolChip tone="neutral">{t('tool.status.exited')}</ToolChip>
      )
    case 'matched':
      return <ToolChip tone="success">{t('tool.process.matched')}</ToolChip>
    case 'waitTimeout':
      return (
        <ToolChip tone="warning" title={t('tool.process.waitTimedOut')}>
          {t('tool.process.stillRunning')}
        </ToolChip>
      )
    case 'terminated':
      return <ToolChip tone="warning">{t('tool.process.terminated')}</ToolChip>
    case 'killSent':
      return <ToolChip tone="warning">{t('tool.process.killSent')}</ToolChip>
    case 'notTracked':
      return <ToolChip tone="neutral">{t('tool.process.notTracked')}</ToolChip>
    default:
      return null
  }
}

function elapsedOf(state: ProcessState): number | undefined {
  return 'elapsedSecs' in state ? state.elapsedSecs : undefined
}

function ShellStatusTable({ rows }: { rows: ShellRow[] }) {
  const t = useTranslation()
  if (rows.length === 0) {
    return <div className="text-[11px] text-[var(--color-text-tertiary)]">{t('tool.process.none')}</div>
  }
  return (
    <div className="overflow-x-auto rounded-md border border-[var(--color-border)]">
      <table className="w-full table-fixed text-left text-[11px]">
        <thead className="bg-[var(--color-surface-container)] text-[10px] uppercase tracking-[0.12em] text-[var(--color-outline)]">
          <tr>
            <th className="w-[7.5rem] px-2 py-1 font-medium">{t('tool.process.colId')}</th>
            <th className="px-2 py-1 font-medium">{t('tool.process.colCommand')}</th>
            <th className="w-[7rem] px-2 py-1 font-medium">{t('tool.process.colStatus')}</th>
            <th className="w-[4.5rem] px-2 py-1 font-medium">{t('tool.process.colElapsed')}</th>
            <th className="w-[5.5rem] px-2 py-1 font-medium">{t('tool.process.colOutput')}</th>
          </tr>
        </thead>
        <tbody className="divide-y divide-[var(--color-border)]/40">
          {rows.map((row, idx) => {
            const lineCount = row.totalLines ?? row.bufferedLines
            return (
              <tr key={`${row.id}-${idx}`} className="align-top">
                <td className="truncate px-2 py-1 font-[var(--font-mono)] text-[var(--color-text-primary)]" title={row.id}>
                  {row.id}
                </td>
                <td className="px-2 py-1 font-[var(--font-mono)] text-[var(--color-text-secondary)]">
                  <span className="line-clamp-2 [overflow-wrap:anywhere]" title={row.command}>
                    {row.command}
                  </span>
                </td>
                <td className="px-2 py-1">
                  <StateChip
                    state={row.running ? { kind: 'running' } : { kind: 'exited', exitCode: row.exitCode, killed: false }}
                    t={t}
                  />
                </td>
                <td className="px-2 py-1 font-[var(--font-mono)] tabular-nums text-[var(--color-text-tertiary)]">
                  {row.elapsedSecs !== undefined ? formatDuration(row.elapsedSecs * 1000) : '—'}
                </td>
                <td className="px-2 py-1 font-[var(--font-mono)] text-[10.5px] text-[var(--color-text-tertiary)]">
                  {lineCount !== undefined ? t('tool.process.lines', { count: lineCount.toLocaleString() }) : '—'}
                  {row.droppedLines ? (
                    <div
                      className="text-[var(--color-warning)]"
                      title={row.droppedBytes !== undefined ? formatBytes(row.droppedBytes) : undefined}
                    >
                      {t('tool.process.dropped', { count: row.droppedLines.toLocaleString() })}
                    </div>
                  ) : null}
                </td>
              </tr>
            )
          })}
        </tbody>
      </table>
    </div>
  )
}

export function ProcessHeader({ toolName, input, result, parentSessionId }: ToolViewProps) {
  const t = useTranslation()
  const bgId = bgIdFrom(input)
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const parsed = useMemo(() => parseProcessText(toolName, text), [toolName, text])
  const command = useOriginCommand(parentSessionId, bgId)
  if (toolName === 'background_status') {
    const shells = parsed.shells
    const running = shells ? shells.filter((s) => s.running).length : 0
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
        <span className="min-w-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]">
          {bgId || t('tool.process.allShells')}
        </span>
        {shells && <ToolChip tone="neutral">{t('tool.process.shells', { count: shells.length })}</ToolChip>}
        {!shells && parsed.state.kind === 'none' && !result?.isError && (
          <ToolChip tone="outline">{t('tool.process.shells', { count: 0 })}</ToolChip>
        )}
        {running > 0 && (
          <ToolChip tone="accent" pulse>
            {t('tool.process.running', { count: running })}
          </ToolChip>
        )}
      </span>
    )
  }
  const elapsed = elapsedOf(parsed.state)
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      <span className="shrink-0 font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]">{bgId || toolName}</span>
      {command && (
        <span className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={command}>
          {command}
        </span>
      )}
      {!command && <span className="min-w-0 flex-1" />}
      {!result?.isError && <StateChip state={parsed.state} t={t} />}
      {!result?.isError && parsed.state.kind === 'terminated' && parsed.state.exitCode !== null && (
        <ExitCodeChip exitCode={parsed.state.exitCode} t={t} />
      )}
      {elapsed !== undefined && (
        <span className="shrink-0 font-[var(--font-mono)] text-[10px] tabular-nums text-[var(--color-text-tertiary)]">
          {formatDuration(elapsed * 1000)}
        </span>
      )}
    </span>
  )
}

function StateSummary({ state, bgId }: { state: ProcessState; bgId: string }) {
  const t = useTranslation()
  switch (state.kind) {
    case 'matched':
      return (
        <div className="space-y-1 rounded-md border border-[var(--color-success)]/30 bg-[var(--color-success)]/8 px-3 py-1.5">
          <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-[var(--color-success)]">
            <span className="material-symbols-outlined text-[14px]">task_alt</span>
            <span>{t('tool.process.matched')}</span>
            {state.running !== undefined && (
              <ToolChip tone={state.running ? 'accent' : 'neutral'} pulse={state.running}>
                {state.running ? t('tool.status.running') : t('tool.status.exited')}
              </ToolChip>
            )}
          </div>
          {state.line && (
            <div className="whitespace-pre-wrap font-[var(--font-mono)] text-[11px] text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">
              {state.line}
            </div>
          )}
        </div>
      )
    case 'waitTimeout':
      return (
        <div className="flex flex-wrap items-center gap-1.5 rounded-md border border-[var(--color-warning)]/30 bg-[var(--color-warning)]/5 px-3 py-1.5 text-[11px] text-[var(--color-warning)]">
          <span className="material-symbols-outlined text-[14px]">hourglass_top</span>
          <span>{t('tool.process.waitTimedOut')}</span>
          <ToolChip tone="accent" pulse>
            {t('tool.process.stillRunning')}
          </ToolChip>
          {state.patternPending && <ToolChip tone="outline">{t('tool.process.patternPending')}</ToolChip>}
        </div>
      )
    case 'terminated':
      return (
        <div className="flex flex-wrap items-center gap-1.5 rounded-md border border-[var(--color-warning)]/30 bg-[var(--color-warning)]/5 px-3 py-1.5 text-[11px] text-[var(--color-warning)]">
          <span className="material-symbols-outlined text-[14px]">cancel</span>
          <span>{t('tool.process.terminatedNote')}</span>
          {state.exitCode !== null && <ExitCodeChip exitCode={state.exitCode} t={t} />}
        </div>
      )
    case 'killSent':
      return (
        <div className="flex items-center gap-1.5 text-[11px] text-[var(--color-warning)]">
          <span className="material-symbols-outlined text-[14px]">hourglass_top</span>
          <span>{t('tool.process.killSentNote')}</span>
        </div>
      )
    case 'notTracked':
      return <div className="text-[11px] text-[var(--color-text-tertiary)]">{t('tool.process.notTrackedNote')}</div>
    case 'none':
      return (
        <div className="text-[11px] text-[var(--color-text-tertiary)]">
          {state.id || bgId ? t('tool.process.notFound', { id: state.id || bgId }) : t('tool.process.none')}
        </div>
      )
    default:
      return null
  }
}

function ProcessDetailView({ toolName, input, result, parentSessionId }: ToolViewProps) {
  const t = useTranslation()
  const bgId = bgIdFrom(input)
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const parsed = useMemo(() => parseProcessText(toolName, text), [toolName, text])
  const command = useOriginCommand(parentSessionId, bgId)
  const tail = inputNumber(input, ['tail_lines', 'lines'])
  const pattern = inputString(input, ['pattern', 'filter'])
  const timeoutSecs = inputNumber(input, ['timeout_secs'])

  if (!result) return null
  if (result.isError) return <ErrorBanner text={text || t('tool.status.failed')} />

  if (toolName === 'background_status') {
    if (parsed.shells) return <ShellStatusTable rows={parsed.shells} />
    if (parsed.state.kind === 'none') return <StateSummary state={parsed.state} bgId={bgId} />
    return (
      <div className="text-[11px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">{parsed.message || t('tool.process.none')}</div>
    )
  }

  const summary = <StateSummary state={parsed.state} bgId={bgId} />
  const hasLogs = parsed.logs.trim().length > 0
  const exitedNote = parsed.state.kind === 'exited' && !hasLogs

  return (
    <div className="min-w-0 space-y-2">
      {(command || tail !== undefined || pattern || timeoutSecs !== undefined || parsed.dropped) && (
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          {command && (
            <span className="min-w-0 max-w-full truncate rounded bg-[var(--color-terminal-bg)] px-1.5 py-0.5 font-[var(--font-mono)] text-[10.5px] text-[var(--color-terminal-fg)]" title={command}>
              $ {command}
            </span>
          )}
          {tail !== undefined && <ToolChip tone="outline">{t('tool.process.tail', { count: tail })}</ToolChip>}
          {pattern && <ToolChip tone="outline" title={pattern}>{t('tool.process.waitPattern', { pattern })}</ToolChip>}
          {timeoutSecs !== undefined && (
            <ToolChip tone="outline">{t('tool.process.timeout', { time: formatDuration(timeoutSecs * 1000) })}</ToolChip>
          )}
          {parsed.dropped ? (
            <ToolChip tone="warning" title={parsed.droppedBytes !== undefined ? formatBytes(parsed.droppedBytes) : undefined}>
              {t('tool.process.dropped', { count: parsed.dropped.toLocaleString() })}
            </ToolChip>
          ) : null}
        </div>
      )}
      {summary}
      {hasLogs ? (
        <TerminalChrome title={bgId || toolName}>
          <TerminalOutput text={parsed.logs} stderrPrefix="[stderr]" follow />
        </TerminalChrome>
      ) : parsed.message ? (
        <div className="rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-1.5">
          <CappedText text={parsed.message} maxLines={12} tone="muted" />
        </div>
      ) : parsed.state.kind === 'unknown' || parsed.state.kind === 'running' || exitedNote ? (
        <div className="text-[11px] text-[var(--color-text-tertiary)]">{t('tool.noOutput')}</div>
      ) : null}
    </div>
  )
}

export const ProcessDetail = withToolLinkScope(ProcessDetailView)
