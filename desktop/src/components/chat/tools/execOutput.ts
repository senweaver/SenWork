// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { normalizeEol } from '../../../lib/diffParse'

export type BackgroundHandoff = 'started' | 'moved'

export type ShellNotice =
  | { kind: 'sessionDirLost'; path: string }
  | { kind: 'cwdRejected'; path: string }
  | { kind: 'orphansTerminated' }

export type ShellOutput = {
  stdout: string
  stderr: string
  banner: string
  exitCode?: number
  durationMs?: number
  timedOut: boolean
  cancelled: boolean
  truncated: boolean
  killedReason?: string
  cwd?: string
  notices: ShellNotice[]
  backgroundId?: string
  background?: BackgroundHandoff
  backgroundAfterMs?: number
}

const EXIT_LINE_RE = /^(?:exit code|exit status|exited with code)[:\s]+(-?\d+)\s*\.?$/i
const TIMED_OUT_LINE_RE = /^timed out after \d+s$/i
const KILLED_LINE_RE = /^killed \((.+)\)$/i
const CWD_LINE_RE = /^cwd: (.+)$/
const DURATION_LINE_RE = /^duration: (\d+(?:\.\d+)?)s$/
const STDERR_HEADER_RE = /^(?:stderr:?|STDERR:?|--- stderr ---|--- partial stderr before timeout ---)\s*$/
const STDOUT_HEADER_RE = /^(?:stdout:?|STDOUT:?|--- stdout ---|--- partial stdout before timeout ---)\s*$/
const LEGACY_TRUNCATION_RE = /^\.\.\. \[(?:output|stderr) truncated at [^\]]+\]$/
const TRUNCATION_NOTE_RE =
  /^\[(?:Output truncated: \d+ chars in total[.;].*|Use `(?:head|findstr)`.*|output clipped to fit the context window:.*)\]$/
const SESSION_DIR_LOST_RE =
  /^\[the session working directory (.+) no longer exists or is no longer allowed; this command ran in the workspace root\]$/
const CWD_REJECTED_RE =
  /^\[the command changed directory to (.+), which is outside the allowed roots; the session keeps its previous working directory\]$/
const ORPHANS_TERMINATED_RE =
  /^\[processes the command left running were still attached to its output and were terminated;.*\]$/
const ELISION_LINE_RE =
  /^\.\.\. \[(\d+) bytes (?:omitted|elided of \d+ total; head and tail preserved)\] \.\.\.$/
const CANCELLED_MARKER = '[command cancelled by user]'
const CANCELLED_BANNER_RE = /^The user manually cancelled this command\./
const TIMEOUT_RE = /^Command timed out after \d+s and was killed\./
const BACKGROUND_ID_RE = /\b(bg-[A-Za-z0-9_-]+)\b/
const BACKGROUND_START_RE = /^\[background-shell:([^\]\s]+)\] command started in (.*)$/
const BACKGROUND_MOVED_RE = /^Command still running after (\d+)ms; moved to background as '([^']+)'\.\s*(.*)$/
const BACKGROUND_OUTPUT_MARKER = '--- output so far ---'

function extractLeadingBanner(text: string): { banner: string; rest: string } {
  const start = text.search(/\S/)
  if (start < 0 || text.charAt(start) !== '[') return { banner: '', rest: text }
  const next = text.charAt(start + 1)
  if (!/[A-Za-z\u4e00-\u9fff]/.test(next)) return { banner: '', rest: text }
  const limit = Math.min(text.length, start + 2400)
  let depth = 0
  for (let i = start; i < limit; i++) {
    const ch = text.charAt(i)
    if (ch === '[') depth++
    else if (ch === ']') {
      depth--
      if (depth === 0) {
        const after = text.charAt(i + 1)
        if (after !== '' && after !== '\n') return { banner: '', rest: text }
        const body = text.slice(start + 1, i)
        if (!/\s/.test(body.trim())) return { banner: '', rest: text }
        return { banner: body.trim(), rest: text.slice(i + 1).replace(/^\n/, '') }
      }
    }
  }
  return { banner: '', rest: text }
}

function emptyOutput(): ShellOutput {
  return {
    stdout: '',
    stderr: '',
    banner: '',
    timedOut: false,
    cancelled: false,
    truncated: false,
    notices: [],
  }
}

function absorbNote(out: ShellOutput, line: string): boolean {
  if (line === CANCELLED_MARKER || CANCELLED_BANNER_RE.test(line)) {
    out.cancelled = true
    return true
  }
  if (TRUNCATION_NOTE_RE.test(line)) {
    out.truncated = true
    return true
  }
  const lost = SESSION_DIR_LOST_RE.exec(line)
  if (lost) {
    out.notices.push({ kind: 'sessionDirLost', path: (lost[1] ?? '').trim() })
    return true
  }
  const rejected = CWD_REJECTED_RE.exec(line)
  if (rejected) {
    out.notices.push({ kind: 'cwdRejected', path: (rejected[1] ?? '').trim() })
    return true
  }
  if (ORPHANS_TERMINATED_RE.test(line)) {
    out.notices.push({ kind: 'orphansTerminated' })
    return true
  }
  return false
}

export function elidedByteCount(line: string): number | null {
  const match = ELISION_LINE_RE.exec(line.trim())
  if (!match) return null
  const count = Number(match[1])
  return Number.isFinite(count) ? count : null
}

function parseBackgroundHandoff(lines: string[]): ShellOutput | null {
  const first = (lines[0] ?? '').trim()
  const started = BACKGROUND_START_RE.exec(first)
  if (started) {
    const out = emptyOutput()
    out.backgroundId = started[1]
    out.background = 'started'
    const cwd = (started[2] ?? '').trim()
    if (cwd) out.cwd = cwd
    const rest = lines.slice(1)
    if (rest.length > 0 && rest[0]!.startsWith('$ ')) rest.shift()
    out.banner = rest.join('\n').trim()
    return out
  }
  const moved = BACKGROUND_MOVED_RE.exec(first)
  if (moved) {
    const out = emptyOutput()
    out.backgroundId = moved[2]
    out.background = 'moved'
    out.backgroundAfterMs = Number(moved[1])
    const marker = lines.findIndex((l) => l.trim() === BACKGROUND_OUTPUT_MARKER)
    const guidance = [moved[3] ?? '', ...(marker >= 0 ? lines.slice(1, marker) : lines.slice(1))]
    out.banner = guidance.join('\n').trim()
    out.stdout = marker >= 0 ? lines.slice(marker + 1).join('\n').replace(/\n+$/, '') : ''
    return out
  }
  return null
}

export function parseShellOutput(input: string): ShellOutput {
  const out = emptyOutput()
  if (!input) return out
  let text = normalizeEol(input)
  const bannerParts: string[] = []

  const handoff = parseBackgroundHandoff(text.split('\n'))
  if (handoff) return handoff

  const leading = extractLeadingBanner(text)
  if (leading.banner) {
    if (!absorbNote(out, `[${leading.banner}]`)) bannerParts.push(leading.banner)
    text = leading.rest
  }

  const lines = text.split('\n')
  if (lines.length > 0 && TIMEOUT_RE.test(lines[0]!.trim())) {
    out.timedOut = true
    bannerParts.push(lines.shift()!.trim())
  }

  while (lines.length > 0 && !lines[lines.length - 1]!.trim()) lines.pop()
  if (lines.length > 0) {
    const last = lines[lines.length - 1]!.trim()
    const exit = EXIT_LINE_RE.exec(last)
    const killed = exit ? null : KILLED_LINE_RE.exec(last)
    let statusSeen = false
    if (exit) {
      out.exitCode = Number(exit[1])
      statusSeen = true
    } else if (TIMED_OUT_LINE_RE.test(last)) {
      out.timedOut = true
      statusSeen = true
    } else if (killed) {
      const reason = (killed[1] ?? '').trim()
      if (/^cancelled by user$/i.test(reason)) out.cancelled = true
      else out.killedReason = reason
      statusSeen = true
    }
    if (statusSeen) {
      lines.pop()
      const cwd = lines.length > 0 ? CWD_LINE_RE.exec(lines[lines.length - 1]!.trim()) : null
      if (cwd) {
        out.cwd = cwd[1]!.trim()
        lines.pop()
      }
      const duration = lines.length > 0 ? DURATION_LINE_RE.exec(lines[lines.length - 1]!.trim()) : null
      if (duration) {
        const seconds = Number(duration[1])
        if (Number.isFinite(seconds)) out.durationMs = Math.round(seconds * 1000)
        lines.pop()
      }
    }
  }

  const stdout: string[] = []
  const stderr: string[] = []
  let target = stdout
  for (const line of lines) {
    const trimmed = line.trim()
    if (absorbNote(out, trimmed)) continue
    if (STDERR_HEADER_RE.test(trimmed)) {
      target = stderr
      continue
    }
    if (STDOUT_HEADER_RE.test(trimmed)) {
      target = stdout
      continue
    }
    if (LEGACY_TRUNCATION_RE.test(trimmed) || ELISION_LINE_RE.test(trimmed)) out.truncated = true
    target.push(line)
  }
  while (stdout.length > 0 && !stdout[stdout.length - 1]!.trim()) stdout.pop()
  while (stderr.length > 0 && !stderr[stderr.length - 1]!.trim()) stderr.pop()
  out.stdout = stdout.join('\n')
  out.stderr = stderr.join('\n')
  out.banner = bannerParts.join('\n')
  const bg = BACKGROUND_ID_RE.exec(input.slice(0, 4000))
  if (bg) out.backgroundId = bg[1]
  return out
}
