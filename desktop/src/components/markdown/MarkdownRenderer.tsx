// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import {
  memo,
  useMemo,
  useCallback,
  useState,
  useEffect,
  useLayoutEffect,
  useRef,
  lazy,
  Suspense,
} from 'react'
import type { ReactNode } from 'react'
import { createPortal } from 'react-dom'
import DOMPurify from 'dompurify'
import { CodeViewer } from '../chat/CodeViewer'
import { copyTextToClipboard } from '../chat/clipboard'
import { isMermaidBlock, normalizeCodeLanguage } from '../../lib/mermaidDetect'
import type { CodeBlock, ParsedMarkdown } from '../../lib/markdownParse'
import {
  getCachedMarkdown,
  getMarkdownForImmediateRender,
  parseMarkdownAsync,
} from '../../lib/markdownWorkerClient'
import { formatFileReference, parseFileReference } from '../../lib/fileLinks'
import { useTranslation } from '../../i18n'
import {
  isScrollActive,
  isChatFollowing,
  runWhenScrollQuiet,
  getChatScrollerRootFor,
  onChatScrollerWidthChange,
} from '../../lib/scrollActivity'
import { StreamingMarkdownRenderer, type StreamingCodeBlock } from './StreamingMarkdownRenderer'
import {
  handleMarkdownKeyActivation,
  handleMarkdownPointerActivation,
} from './markdownLinkHandler'

const MermaidRenderer = lazy(() =>
  import('../chat/MermaidRenderer').then((m) => ({ default: m.MermaidRenderer })),
)

type Props = {
  content: string
  variant?: 'default' | 'document'
  className?: string

  scale?: 'default' | 'chat'

  streaming?: boolean

  workDir?: string | null
}

type ParsedState = { source: string; result: ParsedMarkdown }

type RenderedBlock = { html: string; nodes: Node[] }

const EMPTY_BLOCKS: string[] = []
const EMPTY_CODE_BLOCKS: CodeBlock[] = []

function shouldRenderAsMermaid(block: CodeBlock): boolean {
  return isMermaidBlock(block.language, block.code)
}

const ENHANCE_CACHE = new Map<string, string>()
const ENHANCE_CACHE_MAX_ENTRIES = 3000
const ENHANCE_CACHE_MAX_BYTES = 8 * 1024 * 1024
const ENHANCE_CACHE_MAX_ENTRY_BYTES = 1024 * 1024
let enhanceCacheBytes = 0

function enhanceCacheGet(key: string): string | undefined {
  const value = ENHANCE_CACHE.get(key)
  if (value !== undefined) {
    ENHANCE_CACHE.delete(key)
    ENHANCE_CACHE.set(key, value)
  }
  return value
}

function enhanceCachePut(key: string, value: string): void {
  const bytes = (key.length + value.length) * 2
  if (bytes > ENHANCE_CACHE_MAX_ENTRY_BYTES) return
  const existing = ENHANCE_CACHE.get(key)
  if (existing !== undefined) {
    enhanceCacheBytes -= (key.length + existing.length) * 2
    ENHANCE_CACHE.delete(key)
  }
  ENHANCE_CACHE.set(key, value)
  enhanceCacheBytes += bytes
  while (
    ENHANCE_CACHE.size > 0 &&
    (ENHANCE_CACHE.size > ENHANCE_CACHE_MAX_ENTRIES || enhanceCacheBytes > ENHANCE_CACHE_MAX_BYTES)
  ) {
    const oldestKey = ENHANCE_CACHE.keys().next().value
    if (oldestKey === undefined) break
    const oldest = ENHANCE_CACHE.get(oldestKey)
    if (oldest !== undefined) enhanceCacheBytes -= (oldestKey.length + oldest.length) * 2
    ENHANCE_CACHE.delete(oldestKey)
  }
}

const STREAM_SNAPSHOTS: ParsedState[] = []
const STREAM_SNAPSHOT_MAX = 6

function rememberStreamSnapshot(source: string, result: ParsedMarkdown): void {
  if (!source) return
  const existing = STREAM_SNAPSHOTS.findIndex((entry) => entry.source === source)
  if (existing >= 0) STREAM_SNAPSHOTS.splice(existing, 1)
  STREAM_SNAPSHOTS.unshift({ source, result })
  if (STREAM_SNAPSHOTS.length > STREAM_SNAPSHOT_MAX) STREAM_SNAPSHOTS.length = STREAM_SNAPSHOT_MAX
}

function findStreamSnapshot(content: string): ParsedState | null {
  let best: ParsedState | null = null
  for (const entry of STREAM_SNAPSHOTS) {
    if (entry.source.length > content.length) continue
    if (best && entry.source.length <= best.source.length) continue
    if (content.startsWith(entry.source)) best = entry
  }
  return best
}

const MEASURED_HEIGHT_CACHE = new Map<string, number>()
const MEASURED_HEIGHT_CACHE_MAX = 600

function contentHeightKey(content: string, variant: string, scale: string): string {
  let h1 = 5381
  let h2 = 52711
  for (let i = 0; i < content.length; i++) {
    const code = content.charCodeAt(i)
    h1 = Math.imul(h1, 33) ^ code
    h2 = Math.imul(h2, 31) ^ code
  }
  return `${variant}:${scale}:${(h1 >>> 0).toString(36)}-${(h2 >>> 0).toString(36)}-${content.length.toString(36)}`
}

function getMeasuredHeight(key: string): number | undefined {
  const value = MEASURED_HEIGHT_CACHE.get(key)
  if (value !== undefined) {
    MEASURED_HEIGHT_CACHE.delete(key)
    MEASURED_HEIGHT_CACHE.set(key, value)
  }
  return value
}

function setMeasuredHeight(key: string, height: number): void {
  const existing = MEASURED_HEIGHT_CACHE.get(key)
  if (existing === height) return
  if (existing === undefined && MEASURED_HEIGHT_CACHE.size >= MEASURED_HEIGHT_CACHE_MAX) {
    const oldest = MEASURED_HEIGHT_CACHE.keys().next().value
    if (oldest !== undefined) MEASURED_HEIGHT_CACHE.delete(oldest)
  }
  MEASURED_HEIGHT_CACHE.set(key, height)
  schedulePersistHeights()
}

const HEIGHT_STORE_KEY = 'sen.mdHeights.v2'
let persistHeightsTimer: number | null = null
let measureWidth = 0
let pendingPersisted: { w: number; e: Array<[string, number]> } | null = null

function persistHeightsNow(): void {
  if (measureWidth <= 0) return
  try {
    window.localStorage.setItem(
      HEIGHT_STORE_KEY,
      JSON.stringify({
        w: measureWidth,
        e: Array.from(MEASURED_HEIGHT_CACHE.entries()),
      }),
    )
  } catch {
    return
  }
}

function schedulePersistHeights(): void {
  if (typeof window === 'undefined') return
  if (persistHeightsTimer !== null) return
  persistHeightsTimer = window.setTimeout(() => {
    persistHeightsTimer = null
    persistHeightsNow()
  }, 1500)
}

if (typeof window !== 'undefined') {
  try {
    const raw = window.localStorage.getItem(HEIGHT_STORE_KEY)
    if (raw) {
      const data = JSON.parse(raw) as { w?: number; e?: Array<[string, number]> }
      if (typeof data.w === 'number' && data.w > 0 && Array.isArray(data.e)) {
        pendingPersisted = { w: data.w, e: data.e }
      }
    }
  } catch {
    pendingPersisted = null
  }
  onChatScrollerWidthChange((width) => {
    if (measureWidth > 0 && width !== measureWidth) {
      MEASURED_HEIGHT_CACHE.clear()
      if (persistHeightsTimer !== null) {
        window.clearTimeout(persistHeightsTimer)
        persistHeightsTimer = null
      }
      try {
        window.localStorage.removeItem(HEIGHT_STORE_KEY)
      } catch {
        return
      }
    }
    measureWidth = width
    if (pendingPersisted) {
      if (pendingPersisted.w === width) {
        for (const entry of pendingPersisted.e) {
          if (
            Array.isArray(entry) &&
            typeof entry[0] === 'string' &&
            typeof entry[1] === 'number'
          ) {
            MEASURED_HEIGHT_CACHE.set(entry[0], entry[1])
          }
        }
      }
      pendingPersisted = null
    }
  })
  window.addEventListener('pagehide', () => {
    if (persistHeightsTimer === null) return
    window.clearTimeout(persistHeightsTimer)
    persistHeightsTimer = null
    persistHeightsNow()
  })
}

const SANITIZE_CONFIG = {
  ADD_TAGS: ['use'],
  ADD_ATTR: ['xlink:href'],
}

const FILE_REF_MAX_CHARS = 320

function enhanceFragment(root: DocumentFragment): void {
  root.querySelectorAll('table').forEach((table) => {
    if (table.parentElement?.classList.contains('md-table-wrap')) return
    const wrapper = document.createElement('div')
    wrapper.className = 'md-table-wrap max-w-full min-w-0'
    wrapper.tabIndex = 0
    table.parentNode?.insertBefore(wrapper, table)
    wrapper.appendChild(table)
  })

  root.querySelectorAll('a[href]').forEach((link) => {
    link.setAttribute('target', '_blank')
    link.setAttribute('rel', 'noreferrer noopener')
    if (!link.hasAttribute('title')) {
      const href = link.getAttribute('href') ?? ''
      if (href && !href.startsWith('#')) link.setAttribute('title', href)
    }
  })

  root.querySelectorAll('code').forEach((code) => {
    if (code.closest('pre, a, .katex, .md-math-inline, .md-math-block')) return
    const text = code.textContent ?? ''
    if (!text || text.length > FILE_REF_MAX_CHARS) return
    const ref = parseFileReference(text)
    if (!ref) return
    code.classList.add('md-file-ref')
    code.setAttribute('data-file-ref', text)
    code.setAttribute('role', 'link')
    code.setAttribute('tabindex', '0')
    code.setAttribute('title', formatFileReference(ref))
  })
}

function enhanceBlockUncached(html: string): string {
  if (typeof document === 'undefined') {
    return DOMPurify.sanitize(html, SANITIZE_CONFIG)
  }
  const fragment = DOMPurify.sanitize(html, { ...SANITIZE_CONFIG, RETURN_DOM_FRAGMENT: true })
  enhanceFragment(fragment)
  const holder = document.createElement('div')
  holder.appendChild(fragment)
  return holder.innerHTML
}

function enhanceBlock(html: string, localMemo: Map<string, string> | null): string {
  if (localMemo) {
    const local = localMemo.get(html)
    if (local !== undefined) return local
  }
  const cached = enhanceCacheGet(html)
  if (cached !== undefined) {
    localMemo?.set(html, cached)
    return cached
  }
  const result = enhanceBlockUncached(html)
  if (localMemo) localMemo.set(html, result)
  else enhanceCachePut(html, result)
  return result
}

function reconcileBlocks(
  container: HTMLElement,
  previous: RenderedBlock[],
  next: string[],
): RenderedBlock[] {
  let shared = 0
  while (
    shared < previous.length &&
    shared < next.length &&
    previous[shared]!.html === next[shared]
  ) {
    shared++
  }
  if (shared === previous.length && shared === next.length) return previous
  for (let i = shared; i < previous.length; i++) {
    for (const node of previous[i]!.nodes) {
      if (node.parentNode === container) container.removeChild(node)
    }
  }
  const result = previous.slice(0, shared)
  for (let i = shared; i < next.length; i++) {
    const html = next[i]!
    const template = document.createElement('template')
    template.innerHTML = html
    const nodes = Array.from(template.content.childNodes)
    container.appendChild(template.content)
    result.push({ html, nodes })
  }
  return result
}

const BASE_PROSE_CLASSES = `markdown-prose prose prose-sm max-w-none min-w-0 [overflow-wrap:anywhere] text-[var(--color-text-primary)]
  prose-headings:text-[var(--color-text-primary)] prose-headings:font-semibold
  prose-p:my-2 prose-p:leading-relaxed
  prose-code:text-[13px] prose-code:text-[var(--color-code-fg)] prose-code:font-[var(--font-mono)] prose-code:bg-[var(--color-code-bg)] prose-code:border prose-code:border-[var(--color-border)] prose-code:px-1.5 prose-code:py-0.5 prose-code:rounded-md prose-code:before:hidden prose-code:after:hidden
  prose-pre:!bg-transparent prose-pre:!p-0 prose-pre:!shadow-none
  prose-a:text-[var(--color-text-accent)] prose-a:no-underline hover:prose-a:underline
  prose-strong:text-[var(--color-text-primary)]
  prose-ul:my-2 prose-ol:my-2
  prose-li:my-0.5
  prose-table:my-0 prose-table:w-full prose-table:table-auto prose-table:text-sm
  prose-th:bg-[var(--color-surface-info)] prose-th:px-3 prose-th:py-2 prose-th:text-left prose-th:whitespace-normal prose-th:align-top prose-th:border-b prose-th:border-[var(--color-border)]
  prose-td:px-3 prose-td:py-2 prose-td:border-b prose-td:border-[var(--color-border)] prose-td:whitespace-normal prose-td:align-top prose-td:bg-[var(--color-surface)]
  [&_.md-table-wrap]:my-5 [&_.md-table-wrap]:overflow-x-auto [&_.md-table-wrap]:rounded-xl [&_.md-table-wrap]:border [&_.md-table-wrap]:border-[var(--color-border)] [&_.md-table-wrap]:bg-[var(--color-surface-container-lowest)]`

const DOCUMENT_PROSE_CLASSES = `
  prose-p:text-[15px] prose-p:leading-7
  prose-headings:scroll-mt-6 prose-headings:tracking-[-0.01em]
  prose-h1:mb-4 prose-h1:text-2xl prose-h1:font-semibold prose-h1:leading-tight
  prose-h2:mt-8 prose-h2:mb-3 prose-h2:border-b prose-h2:border-[var(--color-border)] prose-h2:pb-2 prose-h2:text-xl prose-h2:font-semibold
  prose-h3:mt-6 prose-h3:mb-2 prose-h3:text-base prose-h3:font-semibold
  prose-h4:mt-5 prose-h4:mb-2 prose-h4:text-sm prose-h4:font-semibold
  prose-blockquote:my-4 prose-blockquote:rounded-r-lg prose-blockquote:border-l-4 prose-blockquote:border-[var(--color-outline-variant)] prose-blockquote:bg-[var(--color-surface-container-low)] prose-blockquote:px-4 prose-blockquote:py-2 prose-blockquote:italic
  prose-hr:my-6 prose-hr:border-[var(--color-border)]
  prose-img:rounded-lg prose-img:border prose-img:border-[var(--color-border)]
  prose-kbd:rounded prose-kbd:border prose-kbd:border-[var(--color-border)] prose-kbd:bg-[var(--color-surface-container-lowest)] prose-kbd:px-1.5 prose-kbd:py-0.5 prose-kbd:font-[var(--font-mono)] prose-kbd:text-[12px] prose-kbd:font-normal prose-kbd:text-[var(--color-text-secondary)] prose-kbd:shadow-none
  prose-ul:pl-5 prose-ul:[&>li]:marker:text-[var(--color-text-tertiary)]
  prose-ol:pl-5 prose-ol:[&>li]:marker:text-[var(--color-text-tertiary)]
  prose-li:my-1.5
  prose-table:my-0`

const CHAT_BODY_SCALE_CLASSES = `
  !text-[13px]
  prose-p:!text-[13px] prose-p:!leading-relaxed
  prose-li:!text-[13px]
  prose-code:!text-[12px]
  prose-table:!text-[12px]
  prose-th:!text-[12px] prose-td:!text-[12px]
`

const CHAT_HEADING_DEFAULT_CLASSES = `
  prose-h1:!text-base prose-h2:!text-[15px] prose-h3:!text-[14px] prose-h4:!text-[13px]
`

const CHAT_DOCUMENT_PROSE_CLASSES = `
  prose-p:!text-[13px] prose-p:!leading-[1.62]
  prose-headings:scroll-mt-6 prose-headings:tracking-[-0.01em]
  prose-h1:!mb-3 prose-h1:!text-xl prose-h1:!font-semibold prose-h1:!leading-tight
  prose-h2:!mt-6 prose-h2:!mb-2 prose-h2:border-b prose-h2:border-[var(--color-border)] prose-h2:!pb-2 prose-h2:!text-lg prose-h2:!font-semibold
  prose-h3:!mt-5 prose-h3:!mb-1.5 prose-h3:!text-[13px] prose-h3:!font-semibold
  prose-h4:!mt-4 prose-h4:!mb-1.5 prose-h4:!text-[13px] prose-h4:!font-semibold
  prose-blockquote:my-3 prose-blockquote:rounded-r-lg prose-blockquote:border-l-4 prose-blockquote:border-[var(--color-outline-variant)] prose-blockquote:bg-[var(--color-surface-container-low)] prose-blockquote:px-3 prose-blockquote:py-2 prose-blockquote:italic
  prose-hr:!my-5 prose-hr:border-[var(--color-border)]
  prose-img:rounded-lg prose-img:border prose-img:border-[var(--color-border)]
  prose-kbd:rounded prose-kbd:border prose-kbd:border-[var(--color-border)] prose-kbd:bg-[var(--color-surface-container-lowest)] prose-kbd:px-1.5 prose-kbd:py-0.5 prose-kbd:font-[var(--font-mono)] prose-kbd:!text-[12px] prose-kbd:font-normal prose-kbd:text-[var(--color-text-secondary)] prose-kbd:shadow-none
  prose-ul:pl-5 prose-ul:[&>li]:marker:text-[var(--color-text-tertiary)]
  prose-ol:pl-5 prose-ol:[&>li]:marker:text-[var(--color-text-tertiary)]
  prose-li:my-1
  prose-table:my-0`

function getProseClasses(
  variant: 'default' | 'document',
  className?: string,
  scale: 'default' | 'chat' = 'default',
) {
  const chunks: string[] = [BASE_PROSE_CLASSES]

  if (scale === 'chat') {
    chunks.push(CHAT_BODY_SCALE_CLASSES)
  }

  if (variant === 'document') {
    chunks.push(scale === 'chat' ? CHAT_DOCUMENT_PROSE_CLASSES : DOCUMENT_PROSE_CLASSES)
  } else if (scale === 'chat') {
    chunks.push(CHAT_HEADING_DEFAULT_CLASSES)
  }

  if (className) chunks.push(className)

  return chunks.filter(Boolean).join(' ')
}

const MARKDOWN_RENDER_CHAR_CAP = 20_000
const LIGHT_PREVIEW_MAX_CHARS = MARKDOWN_RENDER_CHAR_CAP

function boundPreviewText(text: string): string {
  if (text.length <= LIGHT_PREVIEW_MAX_CHARS) return text
  const cut = text.lastIndexOf('\n', LIGHT_PREVIEW_MAX_CHARS)
  return `${text.slice(0, cut > 0 ? cut : LIGHT_PREVIEW_MAX_CHARS)}\n\u2026`
}

function endsInsideFence(text: string): boolean {
  let open = false
  let index = text.indexOf('```')
  while (index !== -1) {
    open = !open
    index = text.indexOf('```', index + 3)
  }
  return open
}

function renderPreviewCodeBlock(block: StreamingCodeBlock): ReactNode {
  return (
    <div className="my-4 min-w-0">
      <CodeViewer
        code={block.code}
        language={normalizeCodeLanguage(block.language) || undefined}
        highlight={false}
      />
    </div>
  )
}

function CodeBlockView({ block }: { block: CodeBlock }) {
  if (shouldRenderAsMermaid(block)) {
    return (
      <Suspense
        fallback={
          <pre className="my-4 overflow-x-auto rounded bg-[var(--color-surface-container-low)] p-3 text-xs text-[var(--color-text-secondary)]">
            {block.code}
          </pre>
        }
      >
        <MermaidRenderer code={block.code} />
      </Suspense>
    )
  }
  return (
    <div className="my-4 min-w-0">
      <CodeViewer code={block.code} language={block.language} />
    </div>
  )
}

function computeInitialParse(source: string, streaming: boolean): ParsedState | null {
  const cached = getCachedMarkdown(source)
  if (cached) return { source, result: cached }
  if (!streaming && isChatFollowing()) {
    const eager = getMarkdownForImmediateRender(source, { cacheWrite: true })
    if (eager) return { source, result: eager }
  }
  return findStreamSnapshot(source)
}

function MarkdownRendererInner({
  content,
  variant = 'default',
  className,
  scale = 'default',
  streaming = false,
  workDir,
}: Props) {
  const t = useTranslation()
  const hostRef = useRef<HTMLDivElement>(null)
  const contentRef = useRef<HTMLDivElement>(null)
  const renderedBlocksRef = useRef<RenderedBlock[]>([])
  const renderedContainerRef = useRef<HTMLElement | null>(null)
  const codeHostsRef = useRef(new Map<string, HTMLDivElement>())
  const streamMemoRef = useRef<Map<string, string> | null>(null)
  const [expanded, setExpanded] = useState(false)
  const overCap = content.length > MARKDOWN_RENDER_CHAR_CAP
  const visibleContent = !expanded && overCap ? content.slice(0, MARKDOWN_RENDER_CHAR_CAP) : content

  const [initial] = useState(() => {
    const seeded = computeInitialParse(visibleContent, streaming)
    return {
      parsed: seeded,
      inView:
        streaming ||
        seeded !== null ||
        isChatFollowing() ||
        typeof IntersectionObserver === 'undefined',
    }
  })
  const [inView, setInView] = useState(initial.inView)
  const [parsed, setParsed] = useState<ParsedState | null>(initial.parsed)

  const heightKey = useMemo(
    () => contentHeightKey(visibleContent, variant, scale),
    [visibleContent, variant, scale],
  )

  useEffect(() => {
    if (streaming) {
      setInView(true)
      return
    }
    if (inView) return
    const el = hostRef.current
    if (!el) return
    let cancelQuiet: (() => void) | null = null
    const io = new IntersectionObserver(
      (entries) => {
        const hit = entries.find((entry) => entry.isIntersecting)
        if (!hit) return
        io.disconnect()
        const zeroShift =
          getCachedMarkdown(visibleContent) !== undefined &&
          MEASURED_HEIGHT_CACHE.has(heightKey)
        if (zeroShift || !isScrollActive()) {
          setInView(true)
          return
        }
        cancelQuiet = runWhenScrollQuiet(() => {
          cancelQuiet = null
          setInView(true)
        })
      },
      { root: getChatScrollerRootFor(el), rootMargin: '720px 0px' },
    )
    io.observe(el)
    return () => {
      io.disconnect()
      if (cancelQuiet) cancelQuiet()
    }
  }, [streaming, inView, visibleContent, heightKey])

  useLayoutEffect(() => {
    if (!inView) return
    const cached = getCachedMarkdown(visibleContent)
    if (cached) {
      setParsed((prev) =>
        prev && prev.source === visibleContent && prev.result === cached
          ? prev
          : { source: visibleContent, result: cached },
      )
      return
    }
    const eager = getMarkdownForImmediateRender(visibleContent, { cacheWrite: !streaming })
    if (eager) {
      setParsed({ source: visibleContent, result: eager })
      if (streaming) rememberStreamSnapshot(visibleContent, eager)
      return
    }
    let stale = false
    void parseMarkdownAsync(visibleContent, { cacheWrite: !streaming }).then((result) => {
      if (stale) return
      setParsed({ source: visibleContent, result })
      if (streaming) rememberStreamSnapshot(visibleContent, result)
    })
    return () => {
      stale = true
    }
  }, [inView, visibleContent, streaming])

  const active = parsed && parsed.source === visibleContent ? parsed.result : null
  const rendered = active ?? parsed?.result ?? null
  const pendingSuffix =
    !active && parsed && visibleContent.startsWith(parsed.source)
      ? visibleContent.slice(parsed.source.length)
      : ''
  const cachedHeight = streaming ? undefined : getMeasuredHeight(heightKey)
  const suffixPreview = useMemo(() => {
    if (!pendingSuffix) return ''
    const bounded = boundPreviewText(pendingSuffix)
    return parsed && endsInsideFence(parsed.source) ? `\`\`\`\n${bounded}` : bounded
  }, [pendingSuffix, parsed])

  const sourceBlocks = useMemo(() => {
    if (!rendered) return EMPTY_BLOCKS
    return Array.isArray(rendered.blocks) && rendered.blocks.length > 0
      ? rendered.blocks
      : rendered.html
        ? [rendered.html]
        : EMPTY_BLOCKS
  }, [rendered])

  const enhancedBlocks = useMemo(() => {
    if (sourceBlocks.length === 0) return EMPTY_BLOCKS
    if (!streaming) {
      streamMemoRef.current = null
      return sourceBlocks.map((block) => enhanceBlock(block, null))
    }
    const previous = streamMemoRef.current ?? new Map<string, string>()
    const next = new Map<string, string>()
    const out = sourceBlocks.map((block) => {
      const hit = previous.get(block)
      if (hit !== undefined) {
        next.set(block, hit)
        return hit
      }
      return enhanceBlock(block, next)
    })
    streamMemoRef.current = next
    return out
  }, [sourceBlocks, streaming])

  const codeBlocks = rendered?.codeBlocks ?? EMPTY_CODE_BLOCKS

  const getCodeHost = useCallback((id: string): HTMLDivElement => {
    const hosts = codeHostsRef.current
    let host = hosts.get(id)
    if (!host) {
      host = document.createElement('div')
      host.className = 'md-code-host min-w-0'
      hosts.set(id, host)
    }
    return host
  }, [])

  useLayoutEffect(() => {
    const container = contentRef.current
    if (!container) return
    if (renderedContainerRef.current !== container) {
      renderedContainerRef.current = container
      renderedBlocksRef.current = []
      container.textContent = ''
    }
    renderedBlocksRef.current = reconcileBlocks(container, renderedBlocksRef.current, enhancedBlocks)
    const liveIds = new Set<string>()
    container.querySelectorAll<HTMLElement>('[data-codeblock-id]').forEach((placeholder) => {
      const id = placeholder.getAttribute('data-codeblock-id')
      if (!id) return
      liveIds.add(id)
      const host = getCodeHost(id)
      if (host.parentNode !== placeholder) placeholder.appendChild(host)
    })
    const wanted = new Set(codeBlocks.map((block) => block.id))
    for (const [id, host] of codeHostsRef.current) {
      if (liveIds.has(id) || wanted.has(id)) continue
      host.remove()
      codeHostsRef.current.delete(id)
    }
  }, [enhancedBlocks, codeBlocks, getCodeHost])

  useEffect(() => {
    if (streaming || !inView) return
    if (!rendered || pendingSuffix) return
    if (!parsed || parsed.source !== visibleContent) return
    const el = hostRef.current
    if (!el) return
    if (parsed.result.codeBlocks.some(shouldRenderAsMermaid)) return
    const measured = el.offsetHeight
    if (measured > 0 && el.querySelector('img') === null) {
      setMeasuredHeight(heightKey, measured)
    }
  }, [streaming, inView, rendered, pendingSuffix, parsed, visibleContent, heightKey])

  const proseClasses = useMemo(
    () => getProseClasses(variant, className, scale),
    [variant, className, scale],
  )

  const handleClick = useCallback(
    (event: React.MouseEvent<HTMLDivElement>) => {
      const target = event.target instanceof Element ? event.target : null
      const button = target ? target.closest<HTMLElement>('[data-copy-code]') : null
      if (button) {
        const text = button.getAttribute('data-copy-code')
        if (!text) return
        event.preventDefault()
        const original = button.textContent
        void copyTextToClipboard(text).then((ok) => {
          if (!ok) return
          button.textContent = t('common.copied')
          window.setTimeout(() => {
            button.textContent = original
          }, 1500)
        })
        return
      }
      handleMarkdownPointerActivation(event, workDir)
    },
    [t, workDir],
  )

  const handleAuxClick = useCallback(
    (event: React.MouseEvent<HTMLDivElement>) => {
      if (event.button !== 1) return
      handleMarkdownPointerActivation(event, workDir)
    },
    [workDir],
  )

  const handleKeyDown = useCallback(
    (event: React.KeyboardEvent<HTMLDivElement>) => {
      handleMarkdownKeyActivation(event, workDir)
    },
    [workDir],
  )

  const expandControl = overCap ? (
    <button
      type="button"
      className="mt-2 text-[12px] text-[var(--color-text-secondary)]"
      onClick={() => setExpanded((prev) => !prev)}
    >
      {expanded ? t('common.collapse') : t('common.expand')}
    </button>
  ) : null

  if (!rendered) {
    if (streaming) {
      return (
        <div
          ref={hostRef}
          className={proseClasses}
          onClick={handleClick}
          onAuxClick={handleAuxClick}
        >
          <StreamingMarkdownRenderer
            content={visibleContent}
            workDir={workDir}
            renderCodeBlock={renderPreviewCodeBlock}
          />
          {expandControl}
        </div>
      )
    }
    return (
      <div
        ref={hostRef}
        className={proseClasses}
        style={
          cachedHeight !== undefined ? { height: cachedHeight, overflow: 'hidden' } : undefined
        }
        onClick={handleClick}
        onAuxClick={handleAuxClick}
      >
        <StreamingMarkdownRenderer
          content={visibleContent}
          workDir={workDir}
          renderCodeBlock={renderPreviewCodeBlock}
        />
      </div>
    )
  }

  return (
    <div
      ref={hostRef}
      className="min-w-0"
      onClick={handleClick}
      onAuxClick={handleAuxClick}
      onKeyDown={handleKeyDown}
    >
      <div ref={contentRef} className={proseClasses} />
      {codeBlocks.map((block) =>
        createPortal(<CodeBlockView block={block} />, getCodeHost(block.id), block.id),
      )}
      {pendingSuffix ? (
        <div className={proseClasses}>
          <StreamingMarkdownRenderer
            content={suffixPreview}
            workDir={workDir}
            renderCodeBlock={renderPreviewCodeBlock}
          />
        </div>
      ) : null}
      {expandControl}
    </div>
  )
}

export const MarkdownRenderer = memo(MarkdownRendererInner)
