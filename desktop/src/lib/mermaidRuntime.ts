// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import DOMPurify from 'dompurify'
import { t } from '../i18n'

export type MermaidTheme = 'default' | 'dark'

export type MermaidRenderOptions = {
  theme: MermaidTheme
  fitWidth?: boolean
  fontFamily?: string
  idPrefix?: string
}

type MermaidApi = typeof import('mermaid')['default']

type MermaidProfile = {
  key: string
  theme: MermaidTheme
  fitWidth: boolean
  fontFamily: string
}

const DEFAULT_FONT_FAMILY = 'var(--font-sans)'
const RENDER_TIMEOUT_MS = 45_000
const SANITIZED_CACHE_MAX_ENTRIES = 120
const SANITIZED_CACHE_MAX_CHARS = 16_000_000

const SANITIZE_EXTRA_TAGS = [
  'foreignObject',
  'div',
  'span',
  'p',
  'br',
  'em',
  'strong',
  'i',
  'b',
  'code',
  'sub',
  'sup',
]

const SANITIZE_EXTRA_ATTRS = [
  'xmlns',
  'xmlns:xhtml',
  'class',
  'style',
  'requiredFeatures',
  'requiredExtensions',
]

const SANITIZE_HTML_INTEGRATION_POINTS: Record<string, boolean> = {
  'annotation-xml': true,
  foreignobject: true,
}

let modulePromise: Promise<MermaidApi> | null = null
let activeProfile: string | null = null
let renderCounter = 0
let renderQueue: Promise<unknown> = Promise.resolve()

const sanitizedCache = new Map<string, string>()
const sanitizedInFlight = new Map<string, Promise<string>>()
let sanitizedCacheChars = 0

function loadMermaid(): Promise<MermaidApi> {
  if (!modulePromise) {
    modulePromise = import('mermaid')
      .then((mod) => mod.default)
      .catch((err: unknown) => {
        modulePromise = null
        throw err
      })
  }
  return modulePromise
}

function resolveProfile(options: MermaidRenderOptions): MermaidProfile {
  const fitWidth = options.fitWidth ?? true
  const fontFamily = options.fontFamily?.trim() || DEFAULT_FONT_FAMILY
  return {
    key: `${options.theme}|${fitWidth ? 'fit' : 'natural'}|${fontFamily}`,
    theme: options.theme,
    fitWidth,
    fontFamily,
  }
}

function applyProfile(mermaid: MermaidApi, profile: MermaidProfile): void {
  if (activeProfile === profile.key) return
  mermaid.initialize({
    startOnLoad: false,
    theme: profile.theme,
    securityLevel: 'strict',
    suppressErrorRendering: true,
    fontFamily: profile.fontFamily,
    htmlLabels: false,
    flowchart: { useMaxWidth: profile.fitWidth, curve: 'basis' },
    class: { useMaxWidth: profile.fitWidth },
    sequence: { useMaxWidth: profile.fitWidth },
    state: { useMaxWidth: profile.fitWidth },
  })
  activeProfile = profile.key
}

function enqueue<T>(task: () => Promise<T>): Promise<T> {
  const next = renderQueue.then(task, task)
  renderQueue = next.catch(() => undefined)
  return next
}

function withRenderTimeout<T>(work: Promise<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => {
      reject(new Error(t('mermaid.renderTimeout')))
    }, RENDER_TIMEOUT_MS)
    work.then(
      (value) => {
        clearTimeout(timer)
        resolve(value)
      },
      (err: unknown) => {
        clearTimeout(timer)
        reject(err)
      },
    )
  })
}

function removeRenderArtifacts(id: string): void {
  if (typeof document === 'undefined') return
  document.getElementById(id)?.remove()
  document.getElementById(`d${id}`)?.remove()
  document.getElementById(`i${id}`)?.remove()
}

export function renderMermaidSvg(code: string, options: MermaidRenderOptions): Promise<string> {
  const profile = resolveProfile(options)
  return enqueue(async () => {
    const mermaid = await loadMermaid()
    applyProfile(mermaid, profile)
    const id = `${options.idPrefix ?? 'mermaid'}-${++renderCounter}`
    try {
      const { svg } = await withRenderTimeout(mermaid.render(id, code))
      return svg
    } finally {
      removeRenderArtifacts(id)
    }
  })
}

function sanitizeMermaidSvg(svg: string): string {
  return DOMPurify.sanitize(svg, {
    USE_PROFILES: { svg: true, svgFilters: true },
    ADD_TAGS: SANITIZE_EXTRA_TAGS,
    ADD_ATTR: SANITIZE_EXTRA_ATTRS,
    HTML_INTEGRATION_POINTS: SANITIZE_HTML_INTEGRATION_POINTS,
  })
}

function sanitizedCacheKey(code: string, options: MermaidRenderOptions): string {
  return `${resolveProfile(options).key}\n${code}`
}

function readSanitizedCache(key: string): string | undefined {
  const value = sanitizedCache.get(key)
  if (value !== undefined) {
    sanitizedCache.delete(key)
    sanitizedCache.set(key, value)
  }
  return value
}

function writeSanitizedCache(key: string, svg: string): void {
  const previous = sanitizedCache.get(key)
  if (previous !== undefined) {
    sanitizedCacheChars -= previous.length
    sanitizedCache.delete(key)
  }
  if (svg.length > SANITIZED_CACHE_MAX_CHARS) return
  sanitizedCache.set(key, svg)
  sanitizedCacheChars += svg.length
  while (
    sanitizedCache.size > SANITIZED_CACHE_MAX_ENTRIES ||
    sanitizedCacheChars > SANITIZED_CACHE_MAX_CHARS
  ) {
    const oldest = sanitizedCache.keys().next().value
    if (oldest === undefined) break
    sanitizedCacheChars -= sanitizedCache.get(oldest)?.length ?? 0
    sanitizedCache.delete(oldest)
  }
}

export function peekSanitizedMermaidSvg(
  code: string,
  options: MermaidRenderOptions,
): string | undefined {
  return readSanitizedCache(sanitizedCacheKey(code, options))
}

export function renderSanitizedMermaidSvg(
  code: string,
  options: MermaidRenderOptions,
): Promise<string> {
  const key = sanitizedCacheKey(code, options)
  const cached = readSanitizedCache(key)
  if (cached !== undefined) return Promise.resolve(cached)
  const pending = sanitizedInFlight.get(key)
  if (pending) return pending
  const work = renderMermaidSvg(code, options)
    .then((svg) => {
      const sanitized = sanitizeMermaidSvg(svg)
      writeSanitizedCache(key, sanitized)
      return sanitized
    })
    .finally(() => {
      sanitizedInFlight.delete(key)
    })
  sanitizedInFlight.set(key, work)
  return work
}

export function mermaidErrorMessage(err: unknown): string {
  if (err instanceof Error && err.message) return err.message
  if (typeof err === 'string' && err) return err
  if (err && typeof err === 'object') {
    const record = err as { message?: unknown; str?: unknown }
    if (typeof record.message === 'string' && record.message) return record.message
    if (typeof record.str === 'string' && record.str) return record.str
  }
  return String(err)
}
