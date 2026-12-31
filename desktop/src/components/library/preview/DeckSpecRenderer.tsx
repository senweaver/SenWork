// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from '../../../i18n'
import {
  hexWithAlpha,
  type DeckArrowHead,
  type DeckRenderBlock,
  type DeckRenderLine,
  type DeckRenderModel,
  type DeckRenderSlide,
  type DeckRenderStroke,
  type DeckRenderTextBlock,
} from './deckRenderModel'

type AssetUrl = (src: string) => string | null

type Props = {
  model: DeckRenderModel
  assetUrl: AssetUrl
}

const CONTROLS_H = 30
const THUMBS_H = 76
const PRESENTER_IDLE_MS = 2500

const CONTROL_BTN =
  'flex h-5 w-5 items-center justify-center rounded text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)] disabled:opacity-30'
const CONTROL_BTN_ACTIVE =
  'flex h-5 w-5 items-center justify-center rounded bg-[var(--color-accent)] text-[var(--color-on-accent)]'
const PRESENTER_BTN =
  'flex h-9 w-9 items-center justify-center rounded-full bg-white/12 text-white transition-colors hover:bg-white/25 disabled:opacity-30'

function fileNameOf(src: string): string {
  return src.split(/[\\/]/).pop() || src
}

function backgroundStyle(slide: DeckRenderSlide, assetUrl: AssetUrl): React.CSSProperties {
  const bg = slide.background
  if (bg.kind === 'gradient') {
    return { background: `linear-gradient(${bg.angle}deg, ${bg.from}, ${bg.to})` }
  }
  if (bg.kind === 'image') {
    const url = assetUrl(bg.src)
    return url
      ? {
          backgroundColor: '#111111',
          backgroundImage: `url("${url}")`,
          backgroundSize: 'cover',
          backgroundPosition: 'center',
        }
      : { backgroundColor: '#111111' }
  }
  return { backgroundColor: bg.color }
}

function TextBlockView({ block, model }: { block: DeckRenderTextBlock; model: DeckRenderModel }) {
  const justify =
    block.valign === 'middle' ? 'center' : block.valign === 'bottom' ? 'flex-end' : 'flex-start'
  return (
    <div
      style={{
        width: '100%',
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        justifyContent: justify,
        overflow: 'hidden',
      }}
    >
      {block.paragraphs.map((para, pi) => {
        const runs = para.runs.map((run, ri) => (
          <span
            key={ri}
            style={{
              fontFamily: run.font === 'heading' ? model.fonts.headingCss : model.fonts.bodyCss,
              fontSize: `${run.size}px`,
              fontWeight: run.bold ? 700 : 400,
              fontStyle: run.italic ? 'italic' : 'normal',
              color: run.color,
              whiteSpace: 'pre-wrap',
              overflowWrap: 'anywhere',
            }}
          >
            {run.text}
          </span>
        ))
        const firstSize = para.runs[0]?.size ?? 24
        if (para.bullet) {
          return (
            <div
              key={pi}
              style={{
                display: 'flex',
                alignItems: 'baseline',
                gap: `${Math.round(firstSize * 0.45)}px`,
                marginTop: `${para.spaceBefore}px`,
                paddingLeft: `${para.level * firstSize * 1.4}px`,
                textAlign: block.align as React.CSSProperties['textAlign'],
                lineHeight: block.lineSpacing,
              }}
            >
              <span
                style={{
                  color: model.accent,
                  fontSize: `${Math.round(firstSize * 0.85)}px`,
                  fontFamily: model.fonts.bodyCss,
                  flexShrink: 0,
                }}
              >
                {para.bulletChar ?? '•'}
              </span>
              <span style={{ flex: 1, minWidth: 0 }}>{runs}</span>
            </div>
          )
        }
        return (
          <div
            key={pi}
            style={{
              marginTop: `${para.spaceBefore}px`,
              textAlign: block.align as React.CSSProperties['textAlign'],
              lineHeight: block.lineSpacing,
            }}
          >
            {runs}
          </div>
        )
      })}
    </div>
  )
}

function DeckImage({
  src,
  url,
  fit,
  radius,
}: {
  src: string
  url: string | null
  fit: string
  radius: number
}) {
  const [failedUrl, setFailedUrl] = useState<string | null>(null)
  if (!url || failedUrl === url) {
    return (
      <div
        title={src}
        style={{
          width: '100%',
          height: '100%',
          borderRadius: `${radius}px`,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'center',
          gap: 12,
          background:
            'repeating-linear-gradient(45deg, rgba(128,128,128,.14) 0 16px, rgba(128,128,128,.24) 16px 32px)',
          color: 'rgba(110,110,110,.95)',
          fontFamily: 'ui-monospace, Consolas, monospace',
          fontSize: 22,
          overflow: 'hidden',
          padding: 16,
          boxSizing: 'border-box',
        }}
      >
        <span className="material-symbols-outlined" style={{ fontSize: 40 }}>
          broken_image
        </span>
        <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
          {fileNameOf(src)}
        </span>
      </div>
    )
  }
  return (
    <img
      src={url}
      alt=""
      draggable={false}
      loading="lazy"
      onError={() => setFailedUrl(url)}
      style={{
        width: '100%',
        height: '100%',
        objectFit: fit === 'contain' ? 'contain' : 'cover',
        borderRadius: `${radius}px`,
        display: 'block',
      }}
    />
  )
}

function ArrowMarker({
  id,
  kind,
  size,
  color,
}: {
  id: string
  kind: DeckArrowHead
  size: number
  color: string
}) {
  const body =
    kind === 'diamond' ? (
      <path d="M0,5 L5,0 L10,5 L5,10 z" fill={color} />
    ) : kind === 'oval' ? (
      <circle cx="5" cy="5" r="5" fill={color} />
    ) : kind === 'stealth' ? (
      <path d="M0,0 L10,5 L0,10 L3,5 z" fill={color} />
    ) : (
      <path d="M0,0 L10,5 L0,10 z" fill={color} />
    )
  return (
    <marker
      id={id}
      viewBox="0 0 10 10"
      refX={kind === 'diamond' || kind === 'oval' ? 5 : 9}
      refY="5"
      markerUnits="userSpaceOnUse"
      markerWidth={size}
      markerHeight={size}
      orient="auto-start-reverse"
    >
      {body}
    </marker>
  )
}

function LineView({
  blockId,
  x,
  y,
  line,
  stroke,
  model,
}: {
  blockId: string
  x: number
  y: number
  line: DeckRenderLine
  stroke: DeckRenderStroke
  model: DeckRenderModel
}) {
  const color = hexWithAlpha(stroke.color, stroke.alpha)
  const size = line.arrowSize > 0 ? line.arrowSize : stroke.width * 3
  const startId = `deck-arrow-${blockId}-start`
  const endId = `deck-arrow-${blockId}-end`
  const hasStart = !!line.startArrow && line.startArrow !== 'none'
  const hasEnd = !!line.endArrow && line.endArrow !== 'none'
  const dashArray =
    line.dashArray && line.dashArray.length > 0
      ? line.dashArray.map((v) => v * stroke.width).join(' ')
      : undefined
  return (
    <svg
      width={model.stageW}
      height={model.stageH}
      viewBox={`0 0 ${model.stageW} ${model.stageH}`}
      style={{ position: 'absolute', left: -x, top: -y, overflow: 'visible', pointerEvents: 'none' }}
    >
      {(hasStart || hasEnd) && (
        <defs>
          {hasStart && <ArrowMarker id={startId} kind={line.startArrow} size={size} color={color} />}
          {hasEnd && <ArrowMarker id={endId} kind={line.endArrow} size={size} color={color} />}
        </defs>
      )}
      <line
        x1={line.x1}
        y1={line.y1}
        x2={line.x2}
        y2={line.y2}
        stroke={color}
        strokeWidth={stroke.width}
        strokeDasharray={dashArray}
        strokeLinecap="butt"
        markerStart={hasStart ? `url(#${startId})` : undefined}
        markerEnd={hasEnd ? `url(#${endId})` : undefined}
      />
    </svg>
  )
}

function BlockView({
  block,
  model,
  assetUrl,
}: {
  block: DeckRenderBlock
  model: DeckRenderModel
  assetUrl: AssetUrl
}) {
  if (block.kind === 'text') {
    return <TextBlockView block={block} model={model} />
  }
  if (block.kind === 'image') {
    return <DeckImage src={block.src} url={assetUrl(block.src)} fit={block.fit} radius={block.radius} />
  }
  if (block.kind === 'shape') {
    if (block.shape === 'line') {
      const stroke = block.stroke
      if (!stroke) return null
      if (block.line) {
        return (
          <LineView blockId={block.id} x={block.x} y={block.y} line={block.line} stroke={stroke} model={model} />
        )
      }
      const horizontal = block.w >= block.h
      return (
        <div
          style={{
            position: 'absolute',
            left: 0,
            top: horizontal ? `calc(50% - ${stroke.width / 2}px)` : 0,
            width: horizontal ? '100%' : `${stroke.width}px`,
            height: horizontal ? `${stroke.width}px` : '100%',
            backgroundColor: hexWithAlpha(stroke.color, stroke.alpha),
          }}
        />
      )
    }
    const radius =
      block.shape === 'ellipse'
        ? '50%'
        : block.shape === 'roundRect' || block.radius > 0
          ? `${block.radius}px`
          : '0'
    return (
      <div
        style={{
          width: '100%',
          height: '100%',
          backgroundColor: block.fill ? hexWithAlpha(block.fill.color, block.fill.alpha) : 'transparent',
          border: block.stroke
            ? `${block.stroke.width}px solid ${hexWithAlpha(block.stroke.color, block.stroke.alpha)}`
            : 'none',
          borderRadius: radius,
          boxSizing: 'border-box',
        }}
      />
    )
  }
  if (block.kind === 'table') {
    const total = block.colFracs.reduce((a, b) => a + b, 0) || 1
    return (
      <table
        style={{
          width: '100%',
          height: '100%',
          borderCollapse: 'collapse',
          tableLayout: 'fixed',
          fontFamily: block.fontCss || model.fonts.bodyCss,
          fontSize: `${block.size}px`,
        }}
      >
        <colgroup>
          {block.colFracs.map((f, i) => (
            <col key={i} style={{ width: `${((f / total) * 100).toFixed(2)}%` }} />
          ))}
        </colgroup>
        <tbody>
          {block.rows.map((row, ri) => {
            const isHeader = block.headerRow && ri === 0
            return (
              <tr key={ri}>
                {row.map((cell, ci) => (
                  <td
                    key={ci}
                    style={{
                      padding: `${Math.round(block.size * 0.35)}px ${Math.round(block.size * 0.5)}px`,
                      backgroundColor: isHeader ? block.headerFill : hexWithAlpha(block.rowFill, 0.6),
                      color: isHeader ? block.headerText : block.textColor,
                      fontWeight: isHeader ? 700 : 400,
                      borderBottom: `1px solid ${hexWithAlpha(block.hairline, 0.7)}`,
                      verticalAlign: 'middle',
                      overflowWrap: 'anywhere',
                    }}
                  >
                    {cell}
                  </td>
                ))}
              </tr>
            )
          })}
        </tbody>
      </table>
    )
  }
  return null
}

const SlideView = memo(function SlideView({
  slide,
  model,
  scale,
  assetUrl,
}: {
  slide: DeckRenderSlide
  model: DeckRenderModel
  scale: number
  assetUrl: AssetUrl
}) {
  return (
    <div
      style={{
        width: model.stageW * scale,
        height: model.stageH * scale,
        position: 'relative',
        overflow: 'hidden',
        flexShrink: 0,
      }}
    >
      <div
        style={{
          width: model.stageW,
          height: model.stageH,
          transform: `scale(${scale})`,
          transformOrigin: 'top left',
          position: 'absolute',
          left: 0,
          top: 0,
          ...backgroundStyle(slide, assetUrl),
        }}
      >
        {slide.blocks.map((block) => (
          <div
            key={block.id}
            style={{
              position: 'absolute',
              left: block.x,
              top: block.y,
              width: block.w,
              height: block.h,
            }}
          >
            <BlockView block={block} model={model} assetUrl={assetUrl} />
          </div>
        ))}
      </div>
    </div>
  )
})

export function DeckSpecRenderer({ model, assetUrl }: Props) {
  const t = useTranslation()
  const [index, setIndex] = useState(0)
  const [showThumbs, setShowThumbs] = useState(false)
  const [showNotes, setShowNotes] = useState(false)
  const [isFullscreen, setIsFullscreen] = useState(false)
  const [controlsVisible, setControlsVisible] = useState(true)
  const [box, setBox] = useState<{ w: number; h: number }>({ w: 0, h: 0 })
  const [viewport, setViewport] = useState<{ w: number; h: number }>({ w: 0, h: 0 })
  const containerRef = useRef<HTMLDivElement | null>(null)
  const presentButtonRef = useRef<HTMLButtonElement | null>(null)
  const idleTimerRef = useRef<number | null>(null)
  const slideCount = model.slides.length

  useEffect(() => {
    const el = containerRef.current
    if (!el) return
    const update = () => {
      const rect = el.getBoundingClientRect()
      setBox({ w: Math.floor(rect.width), h: Math.floor(rect.height) })
    }
    update()
    const observer = new ResizeObserver(update)
    observer.observe(el)
    return () => observer.disconnect()
  }, [])

  const clearIdleTimer = useCallback(() => {
    if (idleTimerRef.current !== null) {
      window.clearTimeout(idleTimerRef.current)
      idleTimerRef.current = null
    }
  }, [])

  const revealControls = useCallback(() => {
    setControlsVisible(true)
    clearIdleTimer()
    idleTimerRef.current = window.setTimeout(() => setControlsVisible(false), PRESENTER_IDLE_MS)
  }, [clearIdleTimer])

  useEffect(() => clearIdleTimer, [clearIdleTimer])

  useEffect(() => {
    let wasActive = false
    const sync = () => {
      const active = !!document.fullscreenElement && document.fullscreenElement === containerRef.current
      setIsFullscreen(active)
      if (active) {
        setViewport({ w: window.innerWidth, h: window.innerHeight })
        containerRef.current?.focus()
        revealControls()
      } else if (wasActive) {
        clearIdleTimer()
        setControlsVisible(true)
        window.setTimeout(() => presentButtonRef.current?.focus(), 0)
      }
      wasActive = active
    }
    const onResize = () => {
      if (document.fullscreenElement === containerRef.current) {
        setViewport({ w: window.innerWidth, h: window.innerHeight })
      }
    }
    document.addEventListener('fullscreenchange', sync)
    window.addEventListener('resize', onResize)
    return () => {
      document.removeEventListener('fullscreenchange', sync)
      window.removeEventListener('resize', onResize)
    }
  }, [clearIdleTimer, revealControls])

  useEffect(() => {
    setIndex((prev) => Math.min(prev, Math.max(0, slideCount - 1)))
  }, [slideCount])

  const exitPresent = useCallback(() => {
    if (document.fullscreenElement === containerRef.current) {
      void document.exitFullscreen().catch(() => {})
    }
  }, [])

  const togglePresent = useCallback(() => {
    if (document.fullscreenElement === containerRef.current) {
      void document.exitFullscreen().catch(() => {})
    } else {
      void containerRef.current?.requestFullscreen().catch(() => {})
    }
  }, [])

  const goTo = useCallback(
    (next: number) => {
      setIndex(Math.max(0, Math.min(next, Math.max(0, slideCount - 1))))
    },
    [slideCount],
  )

  const onKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      let handled = true
      if (e.key === 'ArrowLeft' || e.key === 'PageUp') goTo(index - 1)
      else if (e.key === 'ArrowRight' || e.key === 'PageDown' || e.key === ' ') goTo(index + 1)
      else if (e.key === 'Home') goTo(0)
      else if (e.key === 'End') goTo(slideCount - 1)
      else if (e.key === 'Escape' && isFullscreen) exitPresent()
      else handled = false
      if (handled) {
        e.preventDefault()
        if (isFullscreen) revealControls()
      }
    },
    [goTo, index, slideCount, isFullscreen, exitPresent, revealControls],
  )

  const hasNotes = useMemo(
    () => model.slides.some((s) => (s.notes ?? '').trim().length > 0),
    [model],
  )

  if (slideCount === 0) {
    return (
      <div className="flex h-full w-full items-center justify-center text-xs text-[var(--color-text-tertiary)]">
        {t('library.deck.empty')}
      </div>
    )
  }

  const thumbsVisible = !isFullscreen && showThumbs && slideCount > 1
  const effW = isFullscreen && viewport.w > 0 ? viewport.w : box.w
  const effH = isFullscreen && viewport.h > 0 ? viewport.h : box.h
  const stageAreaH = Math.max(1, effH - (isFullscreen ? 0 : CONTROLS_H) - (thumbsVisible ? THUMBS_H : 0))
  const scale = Math.max(0.01, Math.min(effW / model.stageW, stageAreaH / model.stageH))
  const slide = model.slides[Math.min(index, slideCount - 1)] ?? model.slides[0]!
  const thumbScale = (THUMBS_H - 20) / model.stageH
  const currentNotes = (slide.notes ?? '').trim()

  return (
    <div
      ref={containerRef}
      className={`flex h-full w-full flex-col outline-none ${isFullscreen ? 'bg-black' : 'bg-[var(--color-surface-secondary)]'} ${
        isFullscreen && !controlsVisible ? 'cursor-none' : ''
      }`}
      tabIndex={0}
      onKeyDown={onKeyDown}
      onPointerMove={isFullscreen ? revealControls : undefined}
    >
      <div
        className="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden"
        style={{ height: stageAreaH }}
        onClick={isFullscreen ? () => goTo(index + 1) : undefined}
      >
        {box.w > 0 && <SlideView slide={slide} model={model} scale={scale} assetUrl={assetUrl} />}
        {showNotes && currentNotes && !isFullscreen && (
          <div className="absolute bottom-1 left-1 right-1 max-h-[45%] overflow-auto rounded-md border border-[var(--color-border)] bg-[var(--color-surface)]/95 p-2 text-[11px] leading-relaxed text-[var(--color-text-primary)] shadow-md">
            {currentNotes}
          </div>
        )}
        {isFullscreen && (
          <div
            className={`absolute inset-x-0 bottom-0 flex items-center justify-center gap-3 bg-gradient-to-t from-black/70 to-transparent pb-5 pt-10 transition-opacity duration-200 ${
              controlsVisible ? 'opacity-100' : 'pointer-events-none opacity-0'
            }`}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              type="button"
              disabled={index <= 0}
              onClick={() => {
                goTo(index - 1)
                revealControls()
              }}
              aria-label={t('library.deck.prev')}
              title={t('library.deck.prev')}
              className={PRESENTER_BTN}
            >
              <span className="material-symbols-outlined text-[20px]">chevron_left</span>
            </button>
            <span className="min-w-[64px] text-center text-[13px] tabular-nums text-white/90" aria-live="polite">
              {index + 1} / {slideCount}
            </span>
            <button
              type="button"
              disabled={index >= slideCount - 1}
              onClick={() => {
                goTo(index + 1)
                revealControls()
              }}
              aria-label={t('library.deck.next')}
              title={t('library.deck.next')}
              className={PRESENTER_BTN}
            >
              <span className="material-symbols-outlined text-[20px]">chevron_right</span>
            </button>
            <button
              type="button"
              onClick={exitPresent}
              aria-label={t('library.deck.exitPresent')}
              title={t('library.deck.exitPresent')}
              className={`${PRESENTER_BTN} ml-4`}
            >
              <span className="material-symbols-outlined text-[20px]">close_fullscreen</span>
            </button>
          </div>
        )}
      </div>

      {thumbsVisible && (
        <div
          className="flex flex-shrink-0 items-center gap-1.5 overflow-x-auto border-t border-[var(--color-border)] bg-[var(--color-surface)] px-1.5"
          style={{ height: THUMBS_H }}
        >
          {model.slides.map((s, i) => (
            <button
              key={s.id}
              type="button"
              onClick={() => goTo(i)}
              title={`${i + 1}`}
              className={`relative flex-shrink-0 overflow-hidden rounded border ${
                i === index
                  ? 'border-[var(--color-accent)] ring-1 ring-[var(--color-accent)]/50'
                  : 'border-[var(--color-border)] opacity-75 hover:opacity-100'
              }`}
            >
              <SlideView slide={s} model={model} scale={thumbScale} assetUrl={assetUrl} />
              <span className="absolute bottom-0 right-0 rounded-tl bg-black/55 px-1 text-[9px] leading-3 text-white">
                {i + 1}
              </span>
            </button>
          ))}
        </div>
      )}

      {!isFullscreen && (
        <div
          className="flex flex-shrink-0 items-center justify-between border-t border-[var(--color-border)] bg-[var(--color-surface)] px-1.5"
          style={{ height: CONTROLS_H }}
        >
          <div className="flex items-center gap-0.5">
            <button
              type="button"
              disabled={index <= 0}
              onClick={() => goTo(index - 1)}
              title={t('library.deck.prev')}
              aria-label={t('library.deck.prev')}
              className={CONTROL_BTN}
            >
              <span className="material-symbols-outlined text-[14px]">chevron_left</span>
            </button>
            <span className="min-w-[44px] text-center text-[10px] tabular-nums text-[var(--color-text-secondary)]">
              {index + 1} / {slideCount}
            </span>
            <button
              type="button"
              disabled={index >= slideCount - 1}
              onClick={() => goTo(index + 1)}
              title={t('library.deck.next')}
              aria-label={t('library.deck.next')}
              className={CONTROL_BTN}
            >
              <span className="material-symbols-outlined text-[14px]">chevron_right</span>
            </button>
          </div>
          <div className="flex items-center gap-0.5">
            {hasNotes && (
              <button
                type="button"
                onClick={() => setShowNotes((v) => !v)}
                title={t('library.deck.notes')}
                aria-label={t('library.deck.notes')}
                aria-pressed={showNotes}
                className={showNotes ? CONTROL_BTN_ACTIVE : CONTROL_BTN}
              >
                <span className="material-symbols-outlined text-[13px]">sticky_note_2</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => setShowThumbs((v) => !v)}
              title={t('library.deck.thumbnails')}
              aria-label={t('library.deck.thumbnails')}
              aria-pressed={thumbsVisible}
              className={thumbsVisible ? CONTROL_BTN_ACTIVE : CONTROL_BTN}
            >
              <span className="material-symbols-outlined text-[13px]">grid_view</span>
            </button>
            <button
              ref={presentButtonRef}
              type="button"
              onClick={togglePresent}
              title={t('library.deck.present')}
              aria-label={t('library.deck.present')}
              className={CONTROL_BTN}
            >
              <span className="material-symbols-outlined text-[13px]">slideshow</span>
            </button>
          </div>
        </div>
      )}
    </div>
  )
}
