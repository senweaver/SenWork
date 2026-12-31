// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import {
  memo,
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from 'react'
import { parseAnsi, collapseCarriageReturns, type AnsiSegment, type AnsiStyle } from '../../../lib/ansi'
import {
  findLineLinks,
  formatFileReference,
  openExternalUrl,
  openFileReference,
  type TextLinkMatch,
} from '../../../lib/fileLinks'
import { useTranslation } from '../../../i18n'
import { useToolLinkScope } from './ToolLinkScope'

const DEFAULT_TAIL_LINES = 2_000
const HARD_LINE_CAP = 20_000
const STICKY_THRESHOLD_PX = 24

type LinkRange = { start: number; end: number; link: TextLinkMatch }

function segmentStyle(style: AnsiStyle | null): CSSProperties | undefined {
  if (!style) return undefined
  let fg = style.fg
  let bg = style.bg
  if (style.inverse) {
    const swappedFg = bg ?? 'var(--color-terminal-bg)'
    bg = fg ?? 'var(--color-terminal-fg)'
    fg = swappedFg
  }
  const css: CSSProperties = {}
  if (fg) css.color = fg
  if (bg) css.backgroundColor = bg
  if (style.bold) css.fontWeight = 600
  if (style.dim) css.opacity = 0.65
  if (style.italic) css.fontStyle = 'italic'
  if (style.underline) css.textDecoration = 'underline'
  return css
}

function collectLinkRanges(plain: string): LinkRange[] {
  const ranges: LinkRange[] = []
  let offset = 0
  while (offset <= plain.length) {
    const newline = plain.indexOf('\n', offset)
    const end = newline < 0 ? plain.length : newline
    if (end > offset) {
      const links = findLineLinks(plain.slice(offset, end))
      for (const link of links) {
        ranges.push({ start: offset + link.start, end: offset + link.end, link })
      }
    }
    if (newline < 0) break
    offset = newline + 1
  }
  return ranges
}

function selectionWithin(element: Element): boolean {
  const selection = typeof window !== 'undefined' ? window.getSelection() : null
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) return false
  if (selection.toString().length === 0) return false
  const anchor = selection.anchorNode
  return anchor !== null && element.contains(anchor)
}

function TerminalLink({
  link,
  cwd,
  children,
}: {
  link: TextLinkMatch
  cwd: string | null | undefined
  children: ReactNode
}) {
  const scope = useToolLinkScope()
  const activate = () => {
    if (link.kind === 'url') {
      void openExternalUrl(link.url)
      return
    }
    void openFileReference(link.ref, scope.workDir, {
      baseDir: cwd === undefined ? scope.cwd : cwd,
      verify: true,
    })
  }
  const onClick = (event: MouseEvent<HTMLSpanElement>) => {
    if (selectionWithin(event.currentTarget)) return
    event.preventDefault()
    event.stopPropagation()
    activate()
  }
  const onKeyDown = (event: KeyboardEvent<HTMLSpanElement>) => {
    if (event.key !== 'Enter' && event.key !== ' ') return
    event.preventDefault()
    event.stopPropagation()
    activate()
  }
  return (
    <span
      role="link"
      tabIndex={0}
      onClick={onClick}
      onKeyDown={onKeyDown}
      title={link.kind === 'url' ? link.url : formatFileReference(link.ref)}
      className="cursor-pointer underline decoration-[var(--color-terminal-muted)] decoration-dotted underline-offset-2 hover:decoration-[var(--color-terminal-link)] hover:decoration-solid focus-visible:outline focus-visible:outline-1 focus-visible:outline-[var(--color-terminal-link)]"
    >
      {children}
    </span>
  )
}

function renderSegments(segments: AnsiSegment[], linkify: boolean, cwd: string | null | undefined): ReactNode[] {
  const ranges = linkify && segments.length > 0 ? collectLinkRanges(segments.map((s) => s.text).join('')) : []
  if (ranges.length === 0) {
    return segments.map((segment, idx) =>
      segment.style ? (
        <span key={idx} style={segmentStyle(segment.style)}>
          {segment.text}
        </span>
      ) : (
        <span key={idx}>{segment.text}</span>
      ),
    )
  }
  const nodes: ReactNode[] = []
  let key = 0
  let position = 0
  let rangeIndex = 0
  let linkParts: ReactNode[] = []
  for (const segment of segments) {
    const style = segmentStyle(segment.style)
    const segStart = position
    const segEnd = position + segment.text.length
    let cursor = segStart
    while (cursor < segEnd) {
      const range = ranges[rangeIndex]
      if (!range || range.start >= segEnd) {
        nodes.push(
          <span key={key++} style={style}>
            {segment.text.slice(cursor - segStart)}
          </span>,
        )
        cursor = segEnd
        break
      }
      if (cursor < range.start) {
        nodes.push(
          <span key={key++} style={style}>
            {segment.text.slice(cursor - segStart, range.start - segStart)}
          </span>,
        )
        cursor = range.start
      }
      const stop = Math.min(segEnd, range.end)
      linkParts.push(
        <span key={key++} style={style}>
          {segment.text.slice(cursor - segStart, stop - segStart)}
        </span>,
      )
      cursor = stop
      if (cursor >= range.end) {
        nodes.push(
          <TerminalLink key={key++} link={range.link} cwd={cwd}>
            {linkParts}
          </TerminalLink>,
        )
        linkParts = []
        rangeIndex++
      }
    }
    position = segEnd
  }
  return nodes
}

export const AnsiText = memo(function AnsiText({
  text,
  links = true,
  cwd,
}: {
  text: string
  links?: boolean
  cwd?: string | null
}) {
  const nodes = useMemo(() => renderSegments(parseAnsi(text), links, cwd), [text, links, cwd])
  return <>{nodes}</>
})

type Props = {
  text: string
  tone?: 'default' | 'error'
  stderrPrefix?: string
  follow?: boolean
  tailLines?: number
  maxHeightClass?: string
  links?: boolean
  cwd?: string | null
}

function splitTail(text: string, limit: number): { lines: string[]; hidden: number } {
  const normalized = collapseCarriageReturns(text).replace(/\n+$/, '')
  if (!normalized) return { lines: [], hidden: 0 }
  const lines = normalized.split('\n')
  if (lines.length <= limit) return { lines, hidden: 0 }
  return { lines: lines.slice(lines.length - limit), hidden: lines.length - limit }
}

export function TerminalOutput({
  text,
  tone = 'default',
  stderrPrefix,
  follow = true,
  tailLines = DEFAULT_TAIL_LINES,
  maxHeightClass = 'max-h-[360px]',
  links = true,
  cwd,
}: Props) {
  const t = useTranslation()
  const [showAll, setShowAll] = useState(false)
  const [detached, setDetached] = useState(false)
  const containerRef = useRef<HTMLDivElement>(null)
  const stickRef = useRef(true)
  const limit = showAll ? HARD_LINE_CAP : tailLines
  const { lines, hidden } = useMemo(() => splitTail(text, limit), [text, limit])

  const rendered = useMemo(() => {
    if (stderrPrefix) {
      return lines.map((line, idx) => {
        const isErr = line.startsWith(stderrPrefix)
        const body = isErr ? line.slice(stderrPrefix.length).replace(/^\s/, '') : line
        return (
          <div
            key={idx}
            className={isErr ? 'bg-[var(--color-terminal-danger)]/10 text-[var(--color-terminal-danger)]' : undefined}
          >
            {body ? <AnsiText text={body} links={links} cwd={cwd} /> : '\u00a0'}
          </div>
        )
      })
    }
    return renderSegments(parseAnsi(lines.join('\n')), links, cwd)
  }, [lines, stderrPrefix, links, cwd])

  const onScroll = useCallback(() => {
    const el = containerRef.current
    if (!el) return
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < STICKY_THRESHOLD_PX
    stickRef.current = atBottom
    setDetached(!atBottom)
  }, [])

  useLayoutEffect(() => {
    if (!follow) return
    const el = containerRef.current
    if (!el || !stickRef.current) return
    el.scrollTop = el.scrollHeight
  }, [rendered, follow])

  const jumpToBottom = () => {
    const el = containerRef.current
    if (!el) return
    stickRef.current = true
    setDetached(false)
    el.scrollTop = el.scrollHeight
  }

  if (lines.length === 0) return null

  return (
    <div className="relative">
      {hidden > 0 && (
        <div className="flex items-center gap-2 border-b border-[var(--color-terminal-border)] bg-[var(--color-terminal-header)] px-3 py-1 text-[10.5px] text-[var(--color-terminal-muted)]">
          <span>{t('tool.output.hiddenEarlier', { count: hidden.toLocaleString() })}</span>
          {!showAll && (
            <button
              type="button"
              onClick={() => setShowAll(true)}
              className="font-medium text-[var(--color-terminal-link)] hover:underline"
            >
              {t('tool.output.showAll')}
            </button>
          )}
        </div>
      )}
      <div
        ref={containerRef}
        onScroll={onScroll}
        className={`${maxHeightClass} overflow-auto bg-[var(--color-terminal-bg)] px-3 py-2 font-[var(--font-mono)] text-[11px] leading-[1.5] whitespace-pre-wrap [overflow-wrap:anywhere] ${
          tone === 'error' ? 'text-[var(--color-terminal-danger)]' : 'text-[var(--color-terminal-fg)]'
        }`}
      >
        {rendered}
      </div>
      {follow && detached && (
        <button
          type="button"
          onClick={jumpToBottom}
          className="absolute bottom-2 right-3 inline-flex items-center gap-1 rounded-full border border-[var(--color-terminal-border)] bg-[var(--color-terminal-header)] px-2 py-0.5 text-[10px] text-[var(--color-terminal-fg)] shadow-sm hover:bg-[var(--color-terminal-bg)]"
        >
          <span className="material-symbols-outlined text-[12px]">south</span>
          {t('tool.exec.jumpToBottom')}
        </button>
      )}
    </div>
  )
}
