// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

export type FileRefDragPayload = {
  relPath: string
  name: string
  isDir: boolean
}

export type RefSegment =
  | { type: 'text'; text: string }
  | { type: 'ref'; name: string; relPath: string }
  | { type: 'cred'; name: string; field?: string }
  | { type: 'skill'; name: string; goal: string }

export type RefKind = 'file' | 'folder' | 'session' | 'expert'

export const SESSION_REF_PREFIX = 'session:'

export const EXPERT_REF_PREFIX = 'expert:'

const CRED_NAME_CHARS = '[A-Za-z0-9_-]+'
const SKILL_TOKEN_RE = /\[\[skill:([A-Za-z0-9_-]+)(?::([^\]\r\n]*))?\]\]/g
const COMBINED_TOKEN_RE = new RegExp(
  `@\\[([^\\]\\n]*)\\]\\(([^)\\n]*)\\)|\\$\\{cred\\.(${CRED_NAME_CHARS})(?:\\.(${CRED_NAME_CHARS}))?\\}|\\[\\[skill:([A-Za-z0-9_-]+)(?::([^\\]\\n]*))?\\]\\]`,
  'g',
)

const LINE_RANGE_RE = /:(\d+)(?:-(\d+))?$/

export function selectionRefLabel(
  name: string,
  startLine: number,
  endLine: number,
): string {
  return startLine === endLine
    ? `${name} (${startLine})`
    : `${name} (${startLine}-${endLine})`
}

export function selectionRefPath(
  relPath: string,
  startLine: number,
  endLine: number,
): string {
  return startLine === endLine
    ? `${relPath}:${startLine}`
    : `${relPath}:${startLine}-${endLine}`
}

export function makeCredToken(name: string, field?: string): string {
  if (field) return `\${cred.${name}.${field}}`
  return `\${cred.${name}}`
}

export function credChipLabel(name: string, field?: string): string {
  return field ? `${name}.${field}` : name
}

export function makeSessionRefToken(name: string, sessionId: string): string {
  return makeRefToken(name, `${SESSION_REF_PREFIX}${sessionId}`)
}

export function isSessionRef(relPath: string): boolean {
  return relPath.trim().startsWith(SESSION_REF_PREFIX)
}

export function sessionIdFromRef(relPath: string): string {
  const trimmed = relPath.trim()
  return trimmed.startsWith(SESSION_REF_PREFIX)
    ? trimmed.slice(SESSION_REF_PREFIX.length)
    : ''
}

export function isExpertRef(relPath: string): boolean {
  return relPath.trim().startsWith(EXPERT_REF_PREFIX)
}

export function refKind(relPath: string): RefKind {
  if (isSessionRef(relPath)) return 'session'
  if (isExpertRef(relPath)) return 'expert'
  if (LINE_RANGE_RE.test(relPath)) return 'file'
  const base = lastSegment(relPath)
  return /\.[^.\\/]+$/.test(base) ? 'file' : 'folder'
}

export function makeSkillToken(name: string, goal = ''): string {
  const safeName = name.trim().replace(/[^A-Za-z0-9_-]/g, '') || 'skill'
  const safeGoal = goal.replace(/[\]\r\n]/g, ' ').trim()
  return safeGoal ? `[[skill:${safeName}:${safeGoal}]]` : `[[skill:${safeName}]]`
}

export function makeRefToken(name: string, relPath: string): string {
  const safeName = name.replace(/[\]\n]/g, ' ').trim() || lastSegment(relPath) || 'ref'
  const safePath = relPath.replace(/[)\n]/g, ' ').trim()
  return `@[${safeName}](${safePath})`
}

export function extractSkillRequests(value: string): { skills: string[]; request: string } {
  const skills: string[] = []
  let request = ''
  let lastIndex = 0
  SKILL_TOKEN_RE.lastIndex = 0
  let match: RegExpExecArray | null
  while ((match = SKILL_TOKEN_RE.exec(value)) !== null) {
    request += value.slice(lastIndex, match.index)
    if (match[1] && !skills.includes(match[1])) skills.push(match[1])
    if (match[2]) request += match[2]
    lastIndex = match.index + match[0].length
  }
  request += value.slice(lastIndex)
  return { skills, request: request.trim() }
}

export function extractSkillRequest(value: string): { skill?: string; request: string } {
  const { skills, request } = extractSkillRequests(value)
  return { skill: skills[0], request }
}

export function buildSkillPrefill(skillTag: string | undefined, text: string): string {
  const segments = parseRefSegments(text)
  const hasSkill = segments.some((segment) => segment.type === 'skill')
  if (!skillTag && !hasSkill) return text
  let name = skillTag
  let request = ''
  for (const segment of segments) {
    if (segment.type === 'skill') {
      if (!name) name = segment.name
      if (segment.goal) request += segment.goal
    } else if (segment.type === 'text') {
      request += segment.text
    } else if (segment.type === 'ref') {
      request += makeRefToken(segment.name, segment.relPath)
    } else {
      request += makeCredToken(segment.name, segment.field)
    }
  }
  const trimmed = request.trim()
  const token = makeSkillToken(name ?? '')
  return trimmed ? `${token} ${trimmed}` : `${token} `
}

const SKILL_PLACEHOLDERS: Array<{ marker: string; offset: number; length: number }> = [
  { marker: '「……」', offset: 1, length: 2 },
  { marker: '“…”', offset: 1, length: 1 },
  { marker: '……', offset: 0, length: 2 },
  { marker: '…', offset: 0, length: 1 },
]

export function skillPlaceholderSelection(value: string): { start: number; end: number } | null {
  let best: { index: number; start: number; end: number } | null = null
  for (const { marker, offset, length } of SKILL_PLACEHOLDERS) {
    const index = value.indexOf(marker)
    if (index < 0) continue
    if (!best || index < best.index) {
      best = { index, start: index + offset, end: index + offset + length }
    }
  }
  return best ? { start: best.start, end: best.end } : null
}

export function parseRefSegments(value: string): RefSegment[] {
  const segments: RefSegment[] = []
  let lastIndex = 0
  COMBINED_TOKEN_RE.lastIndex = 0
  let match: RegExpExecArray | null
  while ((match = COMBINED_TOKEN_RE.exec(value)) !== null) {
    if (match.index > lastIndex) {
      segments.push({ type: 'text', text: value.slice(lastIndex, match.index) })
    }
    if (match[3] !== undefined) {
      segments.push({
        type: 'cred',
        name: match[3],
        field: match[4] || undefined,
      })
    } else if (match[5] !== undefined) {
      segments.push({ type: 'skill', name: match[5], goal: match[6] ?? '' })
    } else {
      segments.push({ type: 'ref', name: match[1] ?? '', relPath: match[2] ?? '' })
    }
    lastIndex = match.index + match[0].length
  }
  if (lastIndex < value.length) {
    segments.push({ type: 'text', text: value.slice(lastIndex) })
  }
  return segments
}

export function hasRefTokens(value: string): boolean {
  COMBINED_TOKEN_RE.lastIndex = 0
  return COMBINED_TOKEN_RE.test(value)
}

export function refsToPlainText(value: string): string {
  if (!hasRefTokens(value)) return value
  return parseRefSegments(value)
    .map((segment) => {
      if (segment.type === 'text') return segment.text
      if (segment.type === 'cred') return credChipLabel(segment.name, segment.field)
      if (segment.type === 'skill') return segment.goal
      return `@${segment.name || segment.relPath}`
    })
    .join('')
}

export function refIconName(relPath: string): string {
  if (isSessionRef(relPath)) return 'forum'
  if (isExpertRef(relPath)) return 'person_celebrate'
  if (LINE_RANGE_RE.test(relPath)) return 'description'
  const base = lastSegment(relPath)
  return /\.[^.\\/]+$/.test(base) ? 'description' : 'folder'
}

export function toRelativeRefPath(absPath: string, cwd: string, fallbackName: string): string {
  if (!cwd) return fallbackName
  const normPath = absPath.replace(/\\/g, '/')
  const normCwd = cwd.replace(/\\/g, '/').replace(/\/$/, '')
  if (normPath === normCwd) return fallbackName
  if (normPath.startsWith(`${normCwd}/`)) {
    return normPath.slice(normCwd.length + 1)
  }
  return normPath
}

function lastSegment(value: string): string {
  const parts = value.split(/[\\/]/)
  return parts[parts.length - 1] ?? value
}
