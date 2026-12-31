// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo, useState } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { TerminalChrome } from '../TerminalChrome'
import { ToolResultBlock } from '../ToolResultBlock'
import {
  extractCommand,
  extractTextContent,
  firstWord,
  inputBool,
  inputNumber,
  inputString,
} from '../../../utils/toolFormatters'
import { useTerminalPanelStore } from '../../../stores/terminalPanelStore'
import { useTabStore } from '../../../stores/tabStore'
import { useChatStore } from '../../../stores/chatStore'
import { useTranslation } from '../../../i18n'
import { elidedByteCount, parseShellOutput, type ShellNotice } from './execOutput'
import { TerminalOutput } from './AnsiText'
import { CappedText, FilePathLink, IconCopyButton, ToolChip } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

const EXIT_TAIL_RE = /(?:^|\n)(?:exit code|exit status)[:\s]+(-?\d+)\s*\.?\s*$/i
const TIMEOUT_HEAD_RE = /^\s*Command timed out after \d+s/
const TIMEOUT_TAIL_RE = /(?:^|\n)timed out after \d+s\s*$/i
const DURATION_TAIL_RE = /(?:^|\n)duration: (\d+(?:\.\d+)?)s\n(?:cwd: [^\n]*\n)?[^\n]+\s*$/
const ELISION_STYLE_ON = '\u001b[2;3m'
const ELISION_STYLE_OFF = '\u001b[22;23m'

function localizeElisions(text: string, t: Translator): string {
  if (!text.includes('... [')) return text
  return text
    .split('\n')
    .map((line) => {
      const count = elidedByteCount(line)
      if (count === null) return line
      const label = t('tool.exec.bytesOmitted', { count: count.toLocaleString() })
      return `${ELISION_STYLE_ON}⋯ ${label} ⋯${ELISION_STYLE_OFF}`
    })
    .join('\n')
}

function noticeText(notice: ShellNotice, t: Translator): string {
  switch (notice.kind) {
    case 'sessionDirLost':
      return t('tool.exec.notice.sessionDirLost', { path: notice.path })
    case 'cwdRejected':
      return t('tool.exec.notice.cwdRejected', { path: notice.path })
    case 'orphansTerminated':
      return t('tool.exec.notice.orphansTerminated')
  }
}

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return ''
  if (ms < 1000) return `${Math.round(ms)}ms`
  const seconds = ms / 1000
  if (seconds < 60) return `${seconds.toFixed(seconds < 10 ? 1 : 0)}s`
  const minutes = Math.floor(seconds / 60)
  const rest = Math.round(seconds - minutes * 60)
  return `${minutes}m${rest.toString().padStart(2, '0')}s`
}

function secondaryLabel(input: unknown): string {
  return inputString(input, [
    'prompt',
    'task',
    'instruction',
    'instructions',
    'expression',
    'query',
    'location',
    'city',
    'url',
    'action',
    'service',
  ])
}

function useExitInfo(result: ToolViewProps['result']) {
  return useMemo(() => {
    if (!result) {
      return {
        exitCode: undefined as number | undefined,
        timedOut: false,
        durationMs: undefined as number | undefined,
      }
    }
    const text = extractTextContent(result.content)
    const tail = text.slice(-240)
    const m = EXIT_TAIL_RE.exec(tail)
    const exitCode = result.meta?.exitCode ?? (m ? Number(m[1]) : undefined)
    const timedOut =
      result.meta?.timedOut === true || TIMEOUT_HEAD_RE.test(text.slice(0, 240)) || TIMEOUT_TAIL_RE.test(tail)
    const reported = DURATION_TAIL_RE.exec(text.slice(-1200).replace(/\r\n/g, '\n'))
    const reportedMs = reported ? Math.round(Number(reported[1]) * 1000) : undefined
    const durationMs = result.meta?.durationMs ?? (Number.isFinite(reportedMs) ? reportedMs : undefined)
    return { exitCode, timedOut, durationMs }
  }, [result])
}

function ExitChip({ code, t }: { code: number; t: Translator }) {
  return <ToolChip tone={code === 0 ? 'success' : 'error'}>{t('tool.exec.exitCode', { code })}</ToolChip>
}

export function ExecHeader({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const command = extractCommand(input)
  const { exitCode, timedOut, durationMs: duration } = useExitInfo(result)
  const background = inputBool(input, 'background') === true

  const chips = (
    <>
      {background && <ToolChip tone="outline">{t('tool.exec.background')}</ToolChip>}
      {timedOut && <ToolChip tone="warning">{t('tool.status.timedOut')}</ToolChip>}
      {exitCode !== undefined && <ExitChip code={exitCode} t={t} />}
      {duration !== undefined && duration > 0 && (
        <span className="shrink-0 font-[var(--font-mono)] text-[10px] tabular-nums text-[var(--color-text-tertiary)]">
          {formatDuration(duration)}
        </span>
      )}
    </>
  )

  if (!command) {
    const label = secondaryLabel(input)
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
        <span
          className={`min-w-0 flex-1 truncate font-[var(--font-mono)] text-[11.5px] ${
            label ? 'text-[var(--color-text-secondary)]' : 'italic text-[var(--color-text-tertiary)]'
          }`}
          title={label || undefined}
        >
          {label ? label.replace(/\s+/g, ' ') : t('tool.exec.noCommand')}
        </span>
        {chips}
      </span>
    )
  }
  const head = firstWord(command)
  const rest = command.replace(/\s+/g, ' ').trim()
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]" title={command}>
      <span className="flex min-w-0 flex-1 items-baseline gap-2">
        {head && (
          <span className="max-w-[40%] shrink-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]">
            {head}
          </span>
        )}
        <span className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]">
          {rest.startsWith(head) ? rest.slice(head.length).trim() || rest : rest}
        </span>
      </span>
      {chips}
    </span>
  )
}

export function ExecActions({ isStreaming, parentSessionId, toolUseId, awaitingApproval }: ToolViewProps) {
  const t = useTranslation()
  const cancelTool = useChatStore((s) => s.cancelTool)
  if (!isStreaming || !parentSessionId || awaitingApproval) return null
  return (
    <button
      type="button"
      title={t('execTool.stop')}
      aria-label={t('execTool.stop')}
      onClick={(e) => {
        e.stopPropagation()
        cancelTool(parentSessionId, toolUseId)
      }}
      className="inline-flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-full border border-[var(--color-error)]/40 text-[var(--color-error)] transition-colors hover:bg-[var(--color-error)]/12"
    >
      <span className="material-symbols-outlined text-[12px]">stop</span>
    </button>
  )
}

function GuidanceBanner({ text }: { text: string }) {
  const t = useTranslation()
  const [open, setOpen] = useState(false)
  if (!text.trim()) return null
  return (
    <div className="rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)]">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="flex w-full items-center gap-1.5 px-3 py-1 text-left text-[10.5px] text-[var(--color-text-tertiary)] hover:text-[var(--color-text-secondary)]"
      >
        <span className="material-symbols-outlined text-[13px]">{open ? 'expand_less' : 'tips_and_updates'}</span>
        {open ? t('tool.exec.hideGuidance') : t('tool.exec.showGuidance')}
      </button>
      {open && (
        <div className="border-t border-[var(--color-border)]/50 px-3 py-1.5">
          <CappedText text={text} maxLines={12} tone="muted" />
        </div>
      )}
    </div>
  )
}

function looksLikePath(value: string): boolean {
  return /[\\/]/.test(value) && !/^https?:/i.test(value)
}

function ExecDetailView({
  toolName,
  input,
  result,
  parentSessionId,
  isStreaming,
  liveOutput,
  interrupted,
  awaitingApproval,
}: ToolViewProps) {
  const t = useTranslation()
  const command = extractCommand(input)
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const parsed = useMemo(() => (command && text ? parseShellOutput(text) : null), [command, text])
  const stdoutText = useMemo(() => (parsed ? localizeElisions(parsed.stdout, t) : ''), [parsed, t])
  const stderrText = useMemo(() => (parsed ? localizeElisions(parsed.stderr, t) : ''), [parsed, t])
  const setOpen = useTerminalPanelStore((s) => s.setOpen)
  const ensureAgentMirrorTab = useTerminalPanelStore((s) => s.ensureAgentMirrorTab)
  const syncAgentMirrorForChatSession = useTerminalPanelStore((s) => s.syncAgentMirrorForChatSession)
  const activeTabId = useTabStore((s) => s.activeTabId)
  const sessionForMirror = parentSessionId || activeTabId || null
  const meta = result?.meta
  const cwd = meta?.cwd || parsed?.cwd || inputString(input, ['working_dir', 'cwd', 'workdir', 'directory'])
  const linkCwd = cwd || undefined
  const exitCode = meta?.exitCode ?? parsed?.exitCode
  const durationMs = meta?.durationMs ?? parsed?.durationMs
  const notices = parsed?.notices ?? []
  const timedOut = meta?.timedOut === true || parsed?.timedOut === true
  const truncated = meta?.truncated === true || parsed?.truncated === true
  const cancelled = parsed?.cancelled === true || meta?.interrupted === true || (interrupted === true && !result)
  const killedReason = parsed?.killedReason
  const timeoutMs = inputNumber(input, ['timeout_ms'])
  const background = inputBool(input, 'background') === true
  const bgId =
    parsed?.backgroundId && (parsed.background || background || /background/i.test(text.slice(0, 800)))
      ? parsed.backgroundId
      : undefined

  const openInTerminalPanel = () => {
    setOpen(true)
    ensureAgentMirrorTab(sessionForMirror)
    syncAgentMirrorForChatSession(sessionForMirror)
  }

  if (!command) {
    const prompt = secondaryLabel(input)
    return (
      <div className="min-w-0 space-y-2">
        {prompt && (
          <div className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
            <CappedText text={prompt} maxLines={10} />
          </div>
        )}
        {liveOutput && isStreaming && (
          <TerminalChrome title={toolName}>
            <TerminalOutput text={liveOutput} follow cwd={linkCwd} />
          </TerminalChrome>
        )}
        {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} maxLines={24} />}
      </div>
    )
  }

  const hasStdout = !!parsed && parsed.stdout.trim().length > 0
  const hasStderr = !!parsed && parsed.stderr.trim().length > 0
  const statusRecognized = exitCode !== undefined || timedOut || cancelled || !!killedReason
  const failedWithoutStreams =
    !!result && result.isError && !hasStdout && !hasStderr && !parsed?.banner && !statusRecognized

  return (
    <div className="min-w-0 space-y-2">
      <TerminalChrome title={firstWord(command) || toolName}>
        <div className="flex items-start gap-2 px-3 py-2">
          <div className="min-w-0 flex-1 whitespace-pre-wrap font-[var(--font-mono)] text-[11px] leading-[1.45] text-[var(--color-terminal-fg)] [overflow-wrap:anywhere]">
            <span className="select-none text-[var(--color-terminal-accent)]">$ </span>
            {command}
          </div>
          <IconCopyButton text={command} label={t('common.copy')} className="text-[var(--color-terminal-muted)]" />
        </div>
        {(cwd || exitCode !== undefined || durationMs || timedOut || bgId || cancelled || killedReason || timeoutMs) && (
          <div className="flex flex-wrap items-center gap-1.5 border-t border-[var(--color-terminal-border)] px-3 py-1.5">
            {cwd && (
              <ToolChip tone="neutral" title={cwd}>
                <span className="material-symbols-outlined mr-0.5 align-[-2px] text-[11px]">folder</span>
                {cwd}
              </ToolChip>
            )}
            {exitCode !== undefined && <ExitChip code={exitCode} t={t} />}
            {durationMs !== undefined && durationMs > 0 && (
              <ToolChip tone="neutral">{formatDuration(durationMs)}</ToolChip>
            )}
            {timedOut && <ToolChip tone="warning">{t('tool.status.timedOut')}</ToolChip>}
            {!timedOut && timeoutMs !== undefined && timeoutMs > 0 && (
              <ToolChip tone="outline">{t('tool.process.timeout', { time: formatDuration(timeoutMs) })}</ToolChip>
            )}
            {bgId && <ToolChip tone="accent">{bgId}</ToolChip>}
            {parsed?.background === 'started' && <ToolChip tone="outline">{t('tool.exec.startedBackground')}</ToolChip>}
            {parsed?.background === 'moved' && (
              <ToolChip tone="outline">
                {t('tool.exec.movedToBackground', { time: formatDuration(parsed.backgroundAfterMs ?? 0) })}
              </ToolChip>
            )}
            {cancelled && <ToolChip tone="warning">{t('tool.status.interrupted')}</ToolChip>}
            {killedReason && (
              <ToolChip tone="warning" title={killedReason}>
                {t('tool.exec.killed')}
              </ToolChip>
            )}
          </div>
        )}
      </TerminalChrome>

      {isStreaming && !result && !awaitingApproval && (
        liveOutput && liveOutput.length > 0 ? (
          <TerminalChrome title={t('tool.exec.liveOutput')}>
            <TerminalOutput text={liveOutput} follow cwd={linkCwd} />
          </TerminalChrome>
        ) : (
          <div className="flex items-center gap-2 px-1 text-[11px] text-[var(--color-text-tertiary)]">
            <span className="inline-block h-1.5 w-1.5 animate-pulse rounded-full bg-[var(--color-primary)]" />
            {t('tool.exec.waitingOutput')}
          </div>
        )
      )}

      {parsed && <GuidanceBanner text={parsed.banner} />}

      {notices.length > 0 && (
        <ul className="space-y-1">
          {notices.map((notice, idx) => (
            <li
              key={`${notice.kind}-${idx}`}
              className="flex min-w-0 items-start gap-1.5 text-[11px] text-[var(--color-text-secondary)]"
            >
              <span className="material-symbols-outlined mt-px shrink-0 text-[14px] text-[var(--color-warning)]">info</span>
              <span className="min-w-0 [overflow-wrap:anywhere]">{noticeText(notice, t)}</span>
            </li>
          ))}
        </ul>
      )}

      {timedOut && (
        <div className="flex items-center gap-1.5 text-[11px] text-[var(--color-warning)]">
          <span className="material-symbols-outlined text-[14px]">timer_off</span>
          {t('tool.exec.timedOutNote')}
        </div>
      )}

      {hasStdout && (
        <div className="overflow-hidden rounded-md border border-[var(--color-terminal-border)]">
          <TerminalOutput
            text={stdoutText}
            tone={result?.isError && exitCode === undefined && !hasStderr ? 'error' : 'default'}
            follow
            cwd={linkCwd}
          />
        </div>
      )}

      {hasStderr && (
        <div className="overflow-hidden rounded-md border border-[var(--color-error)]/30">
          <div className="border-b border-[var(--color-terminal-border)] bg-[var(--color-terminal-header)] px-3 py-0.5 text-[10px] uppercase tracking-[0.14em] text-[var(--color-terminal-danger)]">
            {t('tool.exec.stderr')}
          </div>
          <TerminalOutput
            text={stderrText}
            tone={result?.isError || (exitCode !== undefined && exitCode !== 0) ? 'error' : 'default'}
            follow
            cwd={linkCwd}
          />
        </div>
      )}

      {failedWithoutStreams && <CappedText text={text} maxLines={16} tone="error" />}

      {result && !hasStdout && !hasStderr && !failedWithoutStreams && !parsed?.banner && (
        <div className="px-1 text-[11px] text-[var(--color-text-tertiary)]">{t('tool.noOutput')}</div>
      )}

      {truncated && (
        <div className="flex min-w-0 items-center gap-1.5 text-[10.5px] text-[var(--color-text-tertiary)]">
          <span className="material-symbols-outlined text-[13px]">content_cut</span>
          <span className="shrink-0">{t('tool.exec.truncatedNote')}</span>
          {meta?.fullOutputRef &&
            (looksLikePath(meta.fullOutputRef) ? (
              <FilePathLink path={meta.fullOutputRef} className="truncate font-[var(--font-mono)]" />
            ) : (
              <span className="truncate font-[var(--font-mono)]" title={meta.fullOutputRef}>
                {meta.fullOutputRef}
              </span>
            ))}
        </div>
      )}

      {sessionForMirror && (
        <button
          type="button"
          onClick={openInTerminalPanel}
          className="inline-flex items-center gap-1.5 rounded-md border border-[var(--color-outline-variant)]/40 bg-[var(--color-surface-container)] px-2 py-1 text-[11px] font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)]"
          title={t('execTool.openFullLog')}
        >
          <span className="material-symbols-outlined text-[14px]">terminal</span>
          <span>{t('execTool.openFullLog')}</span>
        </button>
      )}
    </div>
  )
}

export const ExecDetail = withToolLinkScope(ExecDetailView)
