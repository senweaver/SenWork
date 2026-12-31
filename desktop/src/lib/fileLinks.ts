// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { t } from '../i18n'
import { ApiError, api } from '../api/client'
import { useUIStore } from '../stores/uiStore'
import { useWorkspaceFilesStore } from '../stores/workspaceFilesStore'
import type { FileTreeResponse } from '../types/workspaceFile'
import { getActiveTabWorkDir } from './activeWorkDir'
import { stripWinLongPathPrefix } from './workspacePath'

export type FileReference = {
  path: string
  line?: number
  column?: number
}

export type FileReferenceMatch = {
  start: number
  end: number
  text: string
  ref: FileReference
}

export type TextLinkMatch =
  | { kind: 'url'; start: number; end: number; text: string; url: string }
  | { kind: 'file'; start: number; end: number; text: string; ref: FileReference }

export type OpenFileOptions = {
  baseDir?: string | null
  verify?: boolean
}

const EXTERNAL_URL_RE = /^(https?:\/\/|mailto:)/i
const FILE_URI_RE = /^file:\/\/(?:localhost)?\/*/i
const URL_SCHEME_RE = /^[a-z][a-z0-9+.-]*:\/\//i
const WINDOWS_ABS_RE = /^[A-Za-z]:[\\/]/
const EXTENSION_RE = /\.([A-Za-z0-9_+-]{1,12})$/
const URL_SCAN_RE = /(?:https?|file):\/\/[\x21\x23-\x26\x28-\x3b\x3d\x3f-\x5f\x61-\x7e]+/gi
const PYTHON_LINE_TAIL_RE = /^["']?, line (\d+)/
const PROBE_TIMEOUT_MS = 4_000

const KNOWN_BARE_FILES = new Set([
  'Makefile',
  'Dockerfile',
  'LICENSE',
  'README',
  'Gemfile',
  'Rakefile',
  'Procfile',
  'Justfile',
  'CODEOWNERS',
])

const CODE_IDIOMS = new Set(['console.log', 'process.env', 'meta.env'])

const SOURCE_EXTENSIONS = new Set([
  'rs', 'ts', 'tsx', 'js', 'jsx', 'mjs', 'cjs', 'mts', 'cts', 'py', 'pyi', 'go', 'java', 'kt',
  'kts', 'swift', 'c', 'h', 'cc', 'cpp', 'cxx', 'hpp', 'hh', 'cs', 'fs', 'rb', 'php', 'vue',
  'svelte', 'astro', 'json', 'jsonc', 'json5', 'toml', 'yaml', 'yml', 'md', 'mdx', 'css',
  'scss', 'sass', 'less', 'html', 'htm', 'xml', 'sql', 'sh', 'bash', 'zsh', 'ps1', 'psm1',
  'bat', 'cmd', 'txt', 'lock', 'gradle', 'proto', 'ini', 'cfg', 'conf', 'env', 'dart', 'lua',
  'r', 'scala', 'ex', 'exs', 'erl', 'zig', 'nim', 'sol', 'tf', 'graphql', 'gql', 'prisma',
  'vb', 'm', 'mm', 'pl', 'pm', 'clj', 'cljs', 'elm', 'hs', 'ml', 'mli', 'csv', 'tsv', 'svg',
  'wasm', 'ipynb', 'plist', 'cmake', 'mk', 'dockerfile', 'editorconfig', 'gitignore', 'patch',
  'diff', 'log',
])

const SUFFIX_PATTERNS: Array<{ re: RegExp; line: number; column?: number }> = [
  { re: /^(.+?):(\d+):(\d+)(?:-\d+)?$/, line: 2, column: 3 },
  { re: /^(.+?):(\d+)(?:-\d+)?$/, line: 2 },
  { re: /^(.+?)#L(\d+)(?:C(\d+))?(?:-L?\d+)?$/, line: 2, column: 3 },
  { re: /^(.+?)\((\d+)(?:,\s*(\d+))?\)$/, line: 2, column: 3 },
  { re: /^(.+?), line (\d+)$/i, line: 2 },
]

const SCAN_PREFIX = String.raw`(?:[A-Za-z]:[\\/]|\.{1,2}[\\/]|[\\/])?(?:[\w@.+-]+[\\/])*`
const SCAN_NAME = String.raw`[\w@+-][\w@.+-]*\.[A-Za-z0-9_+-]{1,12}`
const SCAN_BARE = `(?:${[...KNOWN_BARE_FILES].join('|')})(?![\\w.+-])`
const SCAN_SUFFIX = String.raw`(?:(?::\d+(?::\d+)?)|(?:\(\d+(?:,\s*\d+)?\))|(?:#L\d+(?:C\d+)?))?`
const REFERENCE_SCAN_SOURCE = `${SCAN_PREFIX}(?:${SCAN_NAME}|${SCAN_BARE})${SCAN_SUFFIX}`

function toPositiveInt(raw: string | undefined): number | undefined {
  if (!raw) return undefined
  const n = Number.parseInt(raw, 10)
  return Number.isFinite(n) && n > 0 ? n : undefined
}

function safeDecode(raw: string): string {
  try {
    return decodeURIComponent(raw)
  } catch {
    return raw
  }
}

function stripWrapping(raw: string): string {
  let text = raw.trim()
  while (text.length > 1) {
    const first = text[0]
    const last = text[text.length - 1]
    if (
      (first === '`' && last === '`') ||
      (first === '"' && last === '"') ||
      (first === "'" && last === "'") ||
      (first === '<' && last === '>')
    ) {
      text = text.slice(1, -1).trim()
      continue
    }
    break
  }
  return text.replace(/[.,;!?]+$/, '').replace(/:+$/, '')
}

export function formatFileReference(ref: FileReference): string {
  if (ref.line === undefined) return ref.path
  return ref.column !== undefined
    ? `${ref.path}:${ref.line}:${ref.column}`
    : `${ref.path}:${ref.line}`
}

export function isExternalUrl(href: string): boolean {
  return EXTERNAL_URL_RE.test(href.trim())
}

export function looksLikeFilePath(raw: string): boolean {
  const text = raw.trim()
  if (!text || text.length > 512) return false
  if (/\s/.test(text) && !WINDOWS_ABS_RE.test(text)) return false
  if (URL_SCHEME_RE.test(text) && !FILE_URI_RE.test(text)) return false
  if (/^[#$%]/.test(text)) return false
  if (/^\d+(\.\d+)*$/.test(text)) return false
  const base = text.split(/[\\/]/).pop() ?? text
  if (!base) return false
  if (KNOWN_BARE_FILES.has(base)) return /[\\/]/.test(text) || base === text
  const ext = EXTENSION_RE.exec(base)?.[1]
  if (!ext) return false
  if (/^v?\d+(\.\d+)+$/.test(base)) return false
  if (/[\\/]/.test(text)) return true
  if (!SOURCE_EXTENSIONS.has(ext.toLowerCase())) return false
  if (/^[A-Z][A-Za-z]*\.js$/.test(base)) return false
  if (CODE_IDIOMS.has(base)) return false
  return /^[\w@+-][\w@.+-]*$/.test(base)
}

export function parseFileReference(raw: string): FileReference | null {
  if (!raw) return null
  let text = stripWrapping(raw)
  if (!text) return null
  if (FILE_URI_RE.test(text)) {
    text = safeDecode(text.replace(FILE_URI_RE, ''))
    if (/^[A-Za-z]:/.test(text)) {
      text = text.replace(/\//g, '\\')
    } else if (!text.startsWith('/')) {
      text = `/${text}`
    }
  } else if (URL_SCHEME_RE.test(text)) {
    return null
  }
  text = stripWinLongPathPrefix(text)
  let path = text
  let line: number | undefined
  let column: number | undefined
  for (const pattern of SUFFIX_PATTERNS) {
    const m = pattern.re.exec(text)
    if (!m || !m[1]) continue
    const candidate = m[1]
    if (/^[A-Za-z]$/.test(candidate)) continue
    path = candidate
    line = toPositiveInt(m[pattern.line])
    column = pattern.column ? toPositiveInt(m[pattern.column]) : undefined
    break
  }
  path = path.trim()
  if (!looksLikeFilePath(path)) return null
  const ref: FileReference = { path }
  if (line !== undefined) ref.line = line
  if (column !== undefined) ref.column = column
  return ref
}

function isWordCode(code: number): boolean {
  return (
    (code >= 48 && code <= 57) ||
    (code >= 65 && code <= 90) ||
    (code >= 97 && code <= 122) ||
    code === 95
  )
}

function isReferenceStartCode(code: number): boolean {
  return isWordCode(code) || code === 64 || code === 43 || code === 45 || code === 46 || code === 47 || code === 92
}

function isReferenceGlueCode(code: number): boolean {
  return isWordCode(code) || code === 47 || code === 92 || code === 46 || code === 58 || code === 64 || code === 45
}

function skipReferenceToken(text: string, from: number): number {
  let i = from
  while (i < text.length) {
    const code = text.charCodeAt(i)
    if (!isReferenceGlueCode(code) && !isReferenceStartCode(code)) break
    i++
  }
  return i
}

export function findFileReferences(text: string): FileReferenceMatch[] {
  if (!text) return []
  const out: FileReferenceMatch[] = []
  const scanner = new RegExp(REFERENCE_SCAN_SOURCE, 'y')
  const length = text.length
  let i = 0
  while (i < length) {
    if (!isReferenceStartCode(text.charCodeAt(i))) {
      i++
      continue
    }
    if (i > 0 && isReferenceGlueCode(text.charCodeAt(i - 1))) {
      i = skipReferenceToken(text, i)
      continue
    }
    scanner.lastIndex = i
    const m = scanner.exec(text)
    const matched = m ? m[0] : ''
    const ref = matched ? parseFileReference(matched) : null
    if (!ref || (KNOWN_BARE_FILES.has(ref.path) && ref.line === undefined)) {
      i = skipReferenceToken(text, i + 1)
      continue
    }
    const end = i + matched.length
    if (ref.line === undefined) {
      const tail = PYTHON_LINE_TAIL_RE.exec(text.slice(end, end + 24))
      const line = tail ? toPositiveInt(tail[1]) : undefined
      if (line !== undefined) ref.line = line
    }
    out.push({ start: i, end, text: matched, ref })
    i = end
  }
  return out
}

function unbalancedClosers(text: string, open: string, close: string): boolean {
  let depth = 0
  for (let i = 0; i < text.length; i++) {
    const ch = text[i]
    if (ch === open) depth++
    else if (ch === close) depth--
  }
  return depth < 0
}

function trimUrlMatch(raw: string): string {
  let url = raw
  while (url.length > 0) {
    const last = url[url.length - 1]!
    if ('.,;:!?*'.includes(last)) {
      url = url.slice(0, -1)
      continue
    }
    if (
      (last === ')' && unbalancedClosers(url, '(', ')')) ||
      (last === ']' && unbalancedClosers(url, '[', ']')) ||
      (last === '}' && unbalancedClosers(url, '{', '}'))
    ) {
      url = url.slice(0, -1)
      continue
    }
    break
  }
  return url
}

export function findTextLinks(text: string): TextLinkMatch[] {
  if (!text) return []
  const out: TextLinkMatch[] = []
  if (text.includes('://')) {
    const scanner = new RegExp(URL_SCAN_RE.source, 'gi')
    let m: RegExpExecArray | null
    while ((m = scanner.exec(text)) !== null) {
      const url = trimUrlMatch(m[0])
      const start = m.index
      const end = start + url.length
      if (/^file:/i.test(url)) {
        const ref = parseFileReference(url)
        if (ref) out.push({ kind: 'file', start, end, text: url, ref })
        continue
      }
      if (url.length <= 'https://'.length) continue
      out.push({ kind: 'url', start, end, text: url, url })
    }
  }
  const taken = out.map((link) => [link.start, link.end] as const)
  for (const found of findFileReferences(text)) {
    if (taken.some(([s, e]) => found.start < e && found.end > s)) continue
    out.push({ kind: 'file', start: found.start, end: found.end, text: found.text, ref: found.ref })
  }
  out.sort((a, b) => a.start - b.start)
  return out
}

const LINE_LINK_MIN_CHARS = 4
const LINE_LINK_MAX_CHARS = 2_000
const LINE_LINK_CACHE_LIMIT = 6_000
const NO_LINE_LINKS: readonly TextLinkMatch[] = Object.freeze([])
const lineLinkCache = new Map<string, readonly TextLinkMatch[]>()

export function findLineLinks(line: string): readonly TextLinkMatch[] {
  if (line.length < LINE_LINK_MIN_CHARS || line.length > LINE_LINK_MAX_CHARS) return NO_LINE_LINKS
  const cached = lineLinkCache.get(line)
  if (cached) return cached
  const found = findTextLinks(line)
  const stored = found.length > 0 ? found : NO_LINE_LINKS
  if (lineLinkCache.size >= LINE_LINK_CACHE_LIMIT) {
    const oldest = lineLinkCache.keys().next()
    if (!oldest.done) lineLinkCache.delete(oldest.value)
  }
  lineLinkCache.set(line, stored)
  return stored
}

type PathParts = { prefix: string; segments: string[] }

type ResolvedRoot = { prefix: string; parts: string[]; foldCase: boolean }

function splitPathParts(raw: string): PathParts {
  const text = stripWinLongPathPrefix(raw.trim()).replace(/\\/g, '/')
  const drive = /^[A-Za-z]:/.exec(text)
  if (drive) return { prefix: `${drive[0].toUpperCase()}/`, segments: text.slice(2).split('/') }
  const unc = /^\/\/([^/]+)\/([^/]+)/.exec(text)
  if (unc) return { prefix: `//${unc[1]}/${unc[2]}/`, segments: text.slice(unc[0].length).split('/') }
  if (text.startsWith('/')) return { prefix: '/', segments: text.split('/') }
  return { prefix: '', segments: text.split('/') }
}

function applySegments(base: readonly string[], segments: readonly string[]): string[] | null {
  const out = [...base]
  for (const part of segments) {
    if (!part || part === '.') continue
    if (part === '..') {
      if (out.length === 0) return null
      out.pop()
      continue
    }
    out.push(part)
  }
  return out
}

function resolveRoot(root: string): ResolvedRoot | null {
  const split = splitPathParts(root)
  const parts = applySegments([], split.segments)
  if (!parts) return null
  const windowsLike = split.prefix !== '' && split.prefix !== '/'
  return { prefix: split.prefix, parts, foldCase: windowsLike || root.includes('\\') }
}

function relativeToRoot(root: ResolvedRoot, prefix: string, parts: readonly string[]): string | null {
  const samePrefix = root.foldCase
    ? prefix.toLowerCase() === root.prefix.toLowerCase()
    : prefix === root.prefix
  if (!samePrefix || parts.length <= root.parts.length) return null
  for (let i = 0; i < root.parts.length; i++) {
    const a = root.parts[i]!
    const b = parts[i]!
    if (root.foldCase ? a.toLowerCase() !== b.toLowerCase() : a !== b) return null
  }
  return parts.slice(root.parts.length).join('/')
}

function workspaceRelCandidates(path: string, root: string, baseDir?: string | null): string[] {
  const resolvedRoot = resolveRoot(root)
  if (!resolvedRoot) return []
  const target = splitPathParts(path)
  const out: string[] = []
  const add = (prefix: string, parts: string[] | null) => {
    if (!parts) return
    const rel = relativeToRoot(resolvedRoot, prefix, parts)
    if (rel && !out.includes(rel)) out.push(rel)
  }
  if (target.prefix) {
    add(target.prefix, applySegments([], target.segments))
    return out
  }
  const base = baseDir && baseDir.trim() ? splitPathParts(baseDir) : null
  if (base) {
    const baseParts = base.prefix
      ? applySegments([], base.segments)
      : applySegments(resolvedRoot.parts, base.segments)
    if (baseParts) {
      add(base.prefix || resolvedRoot.prefix, applySegments(baseParts, target.segments))
    }
  }
  add(resolvedRoot.prefix, applySegments(resolvedRoot.parts, target.segments))
  return out
}

export function workspaceRelPath(path: string, root: string, baseDir?: string | null): string | null {
  const target = path.trim()
  if (!target || !root) return null
  return workspaceRelCandidates(target, root, baseDir)[0] ?? null
}

function normalizeRoot(root: string | null | undefined): string {
  if (!root) return ''
  return stripWinLongPathPrefix(root).replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase()
}

function currentRoot(workDir?: string | null): string | null {
  return workDir || getActiveTabWorkDir() || useWorkspaceFilesStore.getState().root || null
}

export function resolveWorkspaceRelPath(
  ref: FileReference,
  workDir?: string | null,
  baseDir?: string | null,
): { root: string; relPath: string } | null {
  const root = currentRoot(workDir)
  if (!root) return null
  const relPath = workspaceRelCandidates(ref.path, root, baseDir)[0]
  return relPath ? { root, relPath } : null
}

type ProbeResult = 'found' | 'missing' | 'unknown'

async function probeWorkspaceFile(root: string, relPath: string): Promise<ProbeResult> {
  const slash = relPath.lastIndexOf('/')
  const dir = slash >= 0 ? relPath.slice(0, slash) : ''
  const name = slash >= 0 ? relPath.slice(slash + 1) : relPath
  const search = new URLSearchParams({ root, depth: '1', showHidden: 'true' })
  if (dir) search.set('path', dir)
  try {
    const listing = await api.get<FileTreeResponse>(`/api/workspace/tree?${search.toString()}`, {
      timeout: PROBE_TIMEOUT_MS,
    })
    const folded = name.toLowerCase()
    const hit = listing.entries.some(
      (entry) => !entry.isDir && (entry.name === name || entry.name.toLowerCase() === folded),
    )
    if (hit) return 'found'
    return listing.truncated ? 'unknown' : 'missing'
  } catch (err) {
    if (err instanceof ApiError && (err.status === 404 || err.status === 400)) return 'missing'
    return 'unknown'
  }
}

async function pickWorkspaceTarget(
  root: string,
  candidates: readonly string[],
  verify: boolean,
): Promise<string | null> {
  if (candidates.length === 0) return null
  if (candidates.length === 1 && !verify) return candidates[0]!
  let fallback: string | null = null
  for (const candidate of candidates) {
    const state = await probeWorkspaceFile(root, candidate)
    if (state === 'found') return candidate
    if (state === 'unknown' && fallback === null) fallback = candidate
  }
  if (fallback !== null) return fallback
  return verify ? null : candidates[0]!
}

export async function openFileReference(
  ref: FileReference,
  workDir?: string | null,
  options?: OpenFileOptions,
): Promise<boolean> {
  const ui = useUIStore.getState()
  const root = currentRoot(workDir)
  if (!root) {
    ui.addToast({ type: 'error', message: t('files.workspaceMissing'), duration: 4000 })
    return false
  }
  const candidates = workspaceRelCandidates(ref.path, root, options?.baseDir)
  if (candidates.length === 0) {
    ui.addToast({ type: 'error', message: t('files.outsideWorkspace'), duration: 4000 })
    return false
  }
  const relPath = await pickWorkspaceTarget(root, candidates, options?.verify === true)
  if (!relPath) {
    ui.addToast({
      type: 'error',
      message: t('files.linkNotFound', { path: ref.path }),
      duration: 4000,
    })
    return false
  }
  try {
    const files = useWorkspaceFilesStore.getState()
    if (normalizeRoot(files.root) !== normalizeRoot(root)) {
      files.setRoot(root)
    }
    ui.setRightSidebarOpen(true)
    const store = useWorkspaceFilesStore.getState()
    if (ref.line !== undefined && ref.line > 0) {
      await store.requestNavigation(
        relPath,
        ref.line - 1,
        Math.max(0, (ref.column ?? 1) - 1),
      )
    } else {
      await store.selectFile(relPath)
    }
    return true
  } catch (err) {
    ui.addToast({
      type: 'error',
      message: t('files.errorLoading', {
        message: err instanceof Error ? err.message : String(err),
      }),
      duration: 5000,
    })
    return false
  }
}

export async function openExternalUrl(url: string): Promise<void> {
  const target = url.trim()
  if (!isExternalUrl(target)) return
  try {
    const mod = await import('@tauri-apps/plugin-shell')
    await mod.open(target)
  } catch {
    window.open(target, '_blank', 'noopener,noreferrer')
  }
}

export async function openLinkTarget(
  href: string,
  workDir?: string | null,
  options?: OpenFileOptions,
): Promise<boolean> {
  const target = href.trim()
  if (!target || target.startsWith('#')) return false
  if (isExternalUrl(target)) {
    await openExternalUrl(target)
    return true
  }
  const ref = parseFileReference(safeDecode(target))
  if (!ref) return false
  return openFileReference(ref, workDir, options)
}
