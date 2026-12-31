// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { stripAnsi } from '../../../lib/ansi'
import { normalizeEol } from '../../../lib/diffParse'

export type Severity = 'error' | 'warning' | 'info' | 'hint'

export type Diagnostic = {
  severity: Severity
  message: string
  code?: string
  source?: string
  file?: string
  line?: number
  column?: number
}

export type PostEditSummary = {
  newErrors: number
  omitted: number
}

export type DiagnosticsSummary = {
  items: Diagnostic[]
  errors: number
  warnings: number
  infos: number
  clean: boolean
  summaryLines: string[]
  postEdit?: PostEditSummary
}

const CLEAN_RE = /^(?:No diagnostics found|No problems found|No diagnostics\.?$|.*compiles cleanly)/i
const RUST_HEADER_RE = /^(error|warning|note|help)(?:\[([A-Za-z]+\d+)\])?:\s*(.+)$/
const RUST_LOCATION_RE = /^\s*-->\s*(.+?):(\d+):(\d+)\s*$/
const RUST_GUTTER_RE = /^\s*(?:\d+\s*)?[|=]/
const SHORT_RE = /^(.+?):(\d+):(\d+):\s*(fatal error|error|warning|note|info|information|hint|help)(?:\[([^\]]+)\])?:\s*(.*)$/i
const SHORT_NO_COL_RE = /^(.+?):(\d+):\s*(fatal error|error|warning|note|info|hint)(?:\[([^\]]+)\])?:\s*(.*)$/i
const TSC_RE = /^(.+?)\((\d+),(\d+)\):\s*(error|warning|message)\s+(TS\d+):\s*(.*)$/i
const ESLINT_COMPACT_RE = /^(.+?): line (\d+), col (\d+), (Error|Warning|Info) - (.*?)(?: \(([\w@/-]+)\))?$/
const BRACKETED_RE = /^\[(ERROR|WARN|WARNING|INFO|HINT)\]\s+(?:(.+?):(\d+)(?::(\d+))?\s+[-—:]\s+)?(.*)$/i
const GENERIC_LOC_RE = /^(.+?\.[A-Za-z0-9_+-]{1,10}):(\d+):(\d+):\s+(.+)$/
const PY_FILE_RE = /^\s*File "(.+)", line (\d+)/
const PY_ERROR_RE = /^([A-Za-z_][\w.]*(?:Error|Exception|Warning)):\s*(.*)$/
const SUMMARY_RE = /could not compile|aborting due to|generated \d+ warnings?|build failed|warnings? emitted|^Found \d+ errors?/i
const LSP_SUFFIX_RE = /^(.*?)(?:\s+\[([^\]]+)\])?(?:\s+\(([^()]+)\))?$/
const CODE_SUFFIX_RE = /^(.*?)(?:\s+\[([^\]]+)\])?$/
const POST_EDIT_HEADER_RE = /^Post-edit diagnostics:?\s*(?:(\d+)\s+new\b.*|.*)$/i
const POST_EDIT_MORE_RE = /^\.\.\. and (\d+) more\b/i
const POST_EDIT_FOOTER_RE = /^Fix these before continuing\b/i
const POST_EDIT_ROW_RE = /^(.+?):(\d+)(?::(\d+))?:\s+(.+)$/

function normalizeSeverity(raw: string): Severity {
  const s = raw.toLowerCase()
  if (s === 'error' || s === 'fatal error') return 'error'
  if (s === 'warn' || s === 'warning') return 'warning'
  if (s === 'hint' || s === 'help' || s === 'note') return 'hint'
  return 'info'
}

function splitLspSuffix(message: string): { message: string; code?: string; source?: string } {
  const m = LSP_SUFFIX_RE.exec(message)
  if (!m) return { message }
  return { message: (m[1] ?? message).trim(), code: m[2] || undefined, source: m[3] || undefined }
}

function splitCodeSuffix(message: string): { message: string; code?: string } {
  const m = CODE_SUFFIX_RE.exec(message)
  if (!m) return { message }
  return { message: (m[1] ?? message).trim(), code: m[2] || undefined }
}

export function parseDiagnosticsText(input: string): DiagnosticsSummary {
  const summary: DiagnosticsSummary = { items: [], errors: 0, warnings: 0, infos: 0, clean: false, summaryLines: [] }
  if (!input) return summary
  const lines = stripAnsi(normalizeEol(input)).split('\n')
  let pyLocation: { file: string; line: number } | null = null
  let postEdit: PostEditSummary | null = null
  let inPostEdit = false
  let postEditRows = 0

  for (let i = 0; i < lines.length; i++) {
    const raw = lines[i]!
    const line = raw.replace(/\s+$/, '')
    const body = line.trim()
    if (!body) continue
    if (CLEAN_RE.test(body)) {
      summary.clean = true
      continue
    }

    const postEditHeader = POST_EDIT_HEADER_RE.exec(body)
    if (postEditHeader) {
      postEdit = { newErrors: postEditHeader[1] ? Number(postEditHeader[1]) : 0, omitted: 0 }
      inPostEdit = true
      postEditRows = 0
      continue
    }
    if (inPostEdit && postEdit) {
      const more = POST_EDIT_MORE_RE.exec(body)
      if (more) {
        postEdit.omitted = Number(more[1])
        continue
      }
      if (POST_EDIT_FOOTER_RE.test(body)) {
        inPostEdit = false
        continue
      }
    }

    const gutter = RUST_GUTTER_RE.test(line)

    const tsc = gutter ? null : TSC_RE.exec(body)
    if (tsc) {
      summary.items.push({
        severity: normalizeSeverity(tsc[4]!),
        file: tsc[1]!.trim(),
        line: Number(tsc[2]),
        column: Number(tsc[3]),
        code: tsc[5],
        message: tsc[6] ?? '',
      })
      if (inPostEdit) postEditRows++
      continue
    }

    const short = gutter ? null : SHORT_RE.exec(body)
    if (short) {
      const parts: { message: string; code?: string; source?: string } = inPostEdit
        ? splitCodeSuffix(short[6] ?? '')
        : splitLspSuffix(short[6] ?? '')
      summary.items.push({
        severity: normalizeSeverity(short[4]!),
        file: short[1]!.trim(),
        line: Number(short[2]),
        column: Number(short[3]),
        code: short[5] ?? parts.code,
        source: parts.source,
        message: parts.message,
      })
      if (inPostEdit) postEditRows++
      continue
    }

    const shortNoCol = gutter ? null : SHORT_NO_COL_RE.exec(body)
    if (shortNoCol) {
      summary.items.push({
        severity: normalizeSeverity(shortNoCol[3]!),
        file: shortNoCol[1]!.trim(),
        line: Number(shortNoCol[2]),
        code: shortNoCol[4],
        message: shortNoCol[5] ?? '',
      })
      if (inPostEdit) postEditRows++
      continue
    }

    if (inPostEdit && !gutter) {
      const row = POST_EDIT_ROW_RE.exec(body)
      if (row) {
        const parts = splitCodeSuffix(row[4] ?? '')
        summary.items.push({
          severity: 'error',
          file: row[1]!.trim(),
          line: Number(row[2]),
          column: row[3] !== undefined ? Number(row[3]) : undefined,
          code: parts.code,
          message: parts.message,
        })
        postEditRows++
        continue
      }
    }

    const rust = RUST_HEADER_RE.exec(line)
    if (rust) {
      const message = rust[3] ?? ''
      if (SUMMARY_RE.test(message)) {
        summary.summaryLines.push(line)
        continue
      }
      const item: Diagnostic = {
        severity: normalizeSeverity(rust[1]!),
        code: rust[2],
        message,
      }
      for (let j = i + 1; j < Math.min(lines.length, i + 5); j++) {
        const loc = RUST_LOCATION_RE.exec(lines[j]!)
        if (loc) {
          item.file = loc[1]!.trim()
          item.line = Number(loc[2])
          item.column = Number(loc[3])
          break
        }
        if (RUST_HEADER_RE.test(lines[j]!)) break
      }
      summary.items.push(item)
      continue
    }

    const eslint = ESLINT_COMPACT_RE.exec(line)
    if (eslint) {
      summary.items.push({
        severity: normalizeSeverity(eslint[4]!),
        file: eslint[1]!.trim(),
        line: Number(eslint[2]),
        column: Number(eslint[3]),
        message: eslint[5] ?? '',
        code: eslint[6],
      })
      continue
    }

    const bracketed = BRACKETED_RE.exec(line)
    if (bracketed) {
      summary.items.push({
        severity: normalizeSeverity(bracketed[1]!),
        file: bracketed[2]?.trim() || undefined,
        line: bracketed[3] ? Number(bracketed[3]) : undefined,
        column: bracketed[4] ? Number(bracketed[4]) : undefined,
        message: bracketed[5] ?? '',
      })
      continue
    }

    const pyFile = PY_FILE_RE.exec(line)
    if (pyFile) {
      pyLocation = { file: pyFile[1]!, line: Number(pyFile[2]) }
      continue
    }
    const pyError = PY_ERROR_RE.exec(body)
    if (pyError && pyLocation) {
      summary.items.push({
        severity: /Warning$/.test(pyError[1]!) ? 'warning' : 'error',
        file: pyLocation.file,
        line: pyLocation.line,
        code: pyError[1],
        message: pyError[2] ?? '',
      })
      pyLocation = null
      continue
    }

    if (/^\s/.test(line) || /^[|=]/.test(body)) continue

    const generic = GENERIC_LOC_RE.exec(line)
    if (generic) {
      summary.items.push({
        severity: 'warning',
        file: generic[1]!.trim(),
        line: Number(generic[2]),
        column: Number(generic[3]),
        message: generic[4] ?? '',
      })
      continue
    }

    if (SUMMARY_RE.test(line)) summary.summaryLines.push(line)
  }

  for (const item of summary.items) {
    if (item.severity === 'error') summary.errors++
    else if (item.severity === 'warning') summary.warnings++
    else summary.infos++
  }
  if (postEdit) {
    if (postEdit.newErrors <= 0) postEdit.newErrors = postEditRows + postEdit.omitted
    summary.postEdit = postEdit
  }
  return summary
}
