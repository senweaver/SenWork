// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from '../../i18n'
import {
  absoluteLibraryUrl,
  type LibraryPreviewResponse,
  type SheetPreview,
  type SlideElement,
  type SlidePreview,
} from '../../api/library'
import { MarkdownRenderer } from '../markdown/MarkdownRenderer'
import { DeckSpecRenderer } from './preview/DeckSpecRenderer'
import { asDeckRenderModel } from './preview/deckRenderModel'

const DOCX_STYLE = `
body{margin:0;padding:24px;font-family:'Segoe UI',system-ui,-apple-system,sans-serif;font-size:14px;line-height:1.65;color:#1f2937;background:#fff}
h1,h2,h3,h4,h5,h6{margin:1.1em 0 .5em;line-height:1.3;color:#111827}
h1{font-size:1.9em}h2{font-size:1.55em}h3{font-size:1.3em}h4{font-size:1.1em}
p{margin:.55em 0}
ul,ol{margin:.5em 0;padding-left:1.8em}
table{border-collapse:collapse;margin:1em 0;width:100%}
td,th{border:1px solid #d1d5db;padding:6px 9px;vertical-align:top}
img{max-width:100%;height:auto}
a{color:#2563eb}
hr.page-break{border:none;border-top:2px dashed #d1d5db;margin:1.5em 0}
li{margin:.2em 0}
`

function hexColor(value: string | null | undefined): string | undefined {
  if (!value) return undefined
  const trimmed = value.trim()
  if (!trimmed) return undefined
  return /^#/.test(trimmed) || /^rgb/i.test(trimmed) ? trimmed : `#${trimmed}`
}

function normalizeSrc(src: string | null | undefined, assetBase: string | null): string | null {
  if (!src) return null
  if (/^(https?:|data:|blob:)/i.test(src)) return src
  if (!assetBase) return null
  const cleaned = src.replace(/\\/g, '/').replace(/^\.?\//, '')
  const encoded = cleaned.split('/').map((segment) => encodeURIComponent(segment)).join('/')
  return absoluteLibraryUrl(`${assetBase}${encoded}`)
}

function useContainerWidth<T extends HTMLElement>() {
  const ref = useRef<T | null>(null)
  const [width, setWidth] = useState(0)
  useEffect(() => {
    const node = ref.current
    if (!node) return
    const update = () => setWidth(node.clientWidth)
    update()
    if (typeof ResizeObserver === 'undefined') {
      window.addEventListener('resize', update)
      return () => window.removeEventListener('resize', update)
    }
    const observer = new ResizeObserver(() => update())
    observer.observe(node)
    return () => observer.disconnect()
  }, [])
  return [ref, width] as const
}

export function LibraryPreviewBody({ data }: { data: LibraryPreviewResponse }) {
  const { preview } = data
  switch (preview.type) {
    case 'deck':
      return <DeckPreview data={data} />
    case 'slides':
      return <SlidesPreview data={data} />
    case 'html':
      return <HtmlPreview html={preview.html} />
    case 'sheets':
      return <SheetsPreview sheets={preview.sheets} />
    case 'text':
      return <TextPreview text={preview.text} language={preview.language} truncated={preview.truncated} />
    case 'media':
      return <MediaPreview kind={preview.kind} url={data.url} />
    case 'web':
      return <WebPreview url={preview.url} html={preview.html} />
    case 'unsupported':
      return <UnsupportedPreview reason={preview.reason} />
  }
}

function DeckPreview({ data }: { data: LibraryPreviewResponse }) {
  const { preview, assetBase } = data
  if (preview.type !== 'deck') return null
  const model = asDeckRenderModel(preview.render)
  if (!model) return <UnsupportedPreview reason="invalid-deck" />
  const assetUrl = (src: string) => normalizeSrc(src, assetBase)
  return (
    <div className="h-[520px] w-full min-w-0">
      <DeckSpecRenderer model={model} assetUrl={assetUrl} />
    </div>
  )
}

function SlidesPreview({ data }: { data: LibraryPreviewResponse }) {
  const t = useTranslation()
  const { preview } = data
  const [index, setIndex] = useState(0)
  const [containerRef, width] = useContainerWidth<HTMLDivElement>()
  if (preview.type !== 'slides') return null
  const slides = preview.slides
  if (slides.length === 0) return <UnsupportedPreview reason="empty-presentation" />
  const current = slides[Math.min(index, slides.length - 1)]!
  const widthPt = preview.width / 12700
  const heightPt = preview.height / 12700
  const scale = width > 0 ? width / widthPt : 0
  return (
    <div className="flex flex-col gap-2" ref={containerRef}>
      {scale > 0 ? (
        <div
          className="relative overflow-hidden rounded-lg border border-[var(--color-border)] shadow-sm"
          style={{ width: '100%', height: `${Math.round(heightPt * scale)}px` }}
        >
          <SlideStage slide={current} widthPt={widthPt} heightPt={heightPt} scale={scale} />
        </div>
      ) : (
        <div className="h-[240px] w-full" />
      )}
      {slides.length > 1 && (
        <div className="flex items-center justify-center gap-3">
          <button
            type="button"
            disabled={index <= 0}
            onClick={() => setIndex((value) => Math.max(0, value - 1))}
            aria-label={t('library.deck.prev')}
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-30"
          >
            <span className="material-symbols-outlined text-[18px]">chevron_left</span>
          </button>
          <span className="min-w-[52px] text-center text-xs tabular-nums text-[var(--color-text-secondary)]">
            {index + 1} / {slides.length}
          </span>
          <button
            type="button"
            disabled={index >= slides.length - 1}
            onClick={() => setIndex((value) => Math.min(slides.length - 1, value + 1))}
            aria-label={t('library.deck.next')}
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-30"
          >
            <span className="material-symbols-outlined text-[18px]">chevron_right</span>
          </button>
        </div>
      )}
    </div>
  )
}

function SlideStage({
  slide,
  widthPt,
  heightPt,
  scale,
}: {
  slide: SlidePreview
  widthPt: number
  heightPt: number
  scale: number
}) {
  const toPx = (emu: number) => (emu / 12700) * scale
  return (
    <div
      className="absolute left-0 top-0 overflow-hidden"
      style={{
        width: `${widthPt * scale}px`,
        height: `${heightPt * scale}px`,
        backgroundColor: hexColor(slide.background) ?? '#ffffff',
      }}
    >
      {slide.elements.map((element, elementIndex) => (
        <SlideElementView
          key={elementIndex}
          element={element}
          toPx={toPx}
          scale={scale}
          widthPt={widthPt}
          heightPt={heightPt}
        />
      ))}
    </div>
  )
}

function SlideElementView({
  element,
  toPx,
  scale,
  widthPt,
  heightPt,
}: {
  element: SlideElement
  toPx: (emu: number) => number
  scale: number
  widthPt: number
  heightPt: number
}) {
  if (element.kind === 'shape') {
    const [x, y, cx, cy] = element.frame
    return (
      <div
        className="absolute"
        style={{
          left: `${toPx(x)}px`,
          top: `${toPx(y)}px`,
          width: `${toPx(cx)}px`,
          height: `${toPx(cy)}px`,
          backgroundColor: hexColor(element.fill) ?? '#e5e7eb',
        }}
      />
    )
  }
  if (element.kind === 'image') {
    if (!element.src) return null
    const frame = element.frame
    const style: React.CSSProperties = frame
      ? {
          position: 'absolute',
          left: `${toPx(frame[0])}px`,
          top: `${toPx(frame[1])}px`,
          width: `${toPx(frame[2])}px`,
          height: `${toPx(frame[3])}px`,
          objectFit: 'contain',
        }
      : { position: 'absolute', left: '5%', top: '5%', width: '90%', height: '90%', objectFit: 'contain' }
    return <img src={element.src} alt="" style={style} draggable={false} />
  }
  const frame = element.frame
  const boxStyle: React.CSSProperties = frame
    ? {
        position: 'absolute',
        left: `${toPx(frame[0])}px`,
        top: `${toPx(frame[1])}px`,
        width: `${toPx(frame[2])}px`,
        height: `${toPx(frame[3])}px`,
        backgroundColor: hexColor(element.fill),
        overflow: 'hidden',
      }
    : {
        position: 'absolute',
        left: `${widthPt * 0.06 * scale}px`,
        top: `${heightPt * 0.1 * scale}px`,
        width: `${widthPt * 0.88 * scale}px`,
        height: `${heightPt * 0.8 * scale}px`,
        overflow: 'hidden',
      }
  return (
    <div style={boxStyle}>
      {element.paragraphs.map((paragraph, paragraphIndex) => {
        const firstSize = paragraph.runs[0]?.size ?? 18
        const align = paragraph.align === 'center' ? 'center' : paragraph.align === 'right' ? 'right' : paragraph.align === 'justify' ? 'justify' : 'left'
        return (
          <div
            key={paragraphIndex}
            style={{
              display: 'flex',
              alignItems: 'baseline',
              gap: `${Math.round(firstSize * 0.4 * scale)}px`,
              paddingLeft: `${paragraph.level * firstSize * 1.4 * scale}px`,
              textAlign: align,
              lineHeight: 1.3,
              whiteSpace: 'pre-wrap',
            }}
          >
            {paragraph.bullet && (
              <span style={{ fontSize: `${Math.round(firstSize * 0.85 * scale)}px`, flexShrink: 0 }}>•</span>
            )}
            <span style={{ flex: 1, minWidth: 0 }}>
              {paragraph.runs.map((run, runIndex) => (
                <span
                  key={runIndex}
                  style={{
                    fontSize: `${Math.max(4, run.size * scale)}px`,
                    fontWeight: run.bold ? 700 : 400,
                    fontStyle: run.italic ? 'italic' : 'normal',
                    color: hexColor(run.color),
                    whiteSpace: 'pre-wrap',
                    overflowWrap: 'anywhere',
                  }}
                >
                  {run.text}
                </span>
              ))}
            </span>
          </div>
        )
      })}
    </div>
  )
}

function HtmlPreview({ html }: { html: string }) {
  const srcDoc = useMemo(
    () => `<!doctype html><html><head><meta charset="utf-8"><style>${DOCX_STYLE}</style></head><body>${html}</body></html>`,
    [html],
  )
  return (
    <iframe
      title="html-preview"
      sandbox=""
      srcDoc={srcDoc}
      className="h-[520px] w-full rounded-lg border border-[var(--color-border)] bg-white"
    />
  )
}

function SheetsPreview({ sheets }: { sheets: SheetPreview[] }) {
  const t = useTranslation()
  const [active, setActive] = useState(0)
  if (sheets.length === 0) return <UnsupportedPreview reason="empty-spreadsheet" />
  const sheet = sheets[Math.min(active, sheets.length - 1)]!
  return (
    <div className="flex flex-col gap-2">
      {sheets.length > 1 && (
        <div className="flex flex-wrap gap-1">
          {sheets.map((entry, index) => (
            <button
              key={`${entry.name}-${index}`}
              type="button"
              onClick={() => setActive(index)}
              className={`min-h-8 rounded-md px-2.5 py-1 text-xs transition-colors ${
                index === active
                  ? 'bg-[var(--color-primary-fixed)] font-medium text-[var(--color-brand)]'
                  : 'text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
              }`}
            >
              {entry.name}
            </button>
          ))}
        </div>
      )}
      <div className="max-h-[480px] overflow-auto rounded-lg border border-[var(--color-border)]">
        <table className="border-collapse text-xs">
          <tbody>
            {sheet.rows.map((row, rowIndex) => (
              <tr key={rowIndex}>
                <td className="sticky left-0 border-b border-r border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-2 py-1 text-right text-[10px] text-[var(--color-text-tertiary)]">
                  {sheet.startRow + rowIndex + 1}
                </td>
                {row.map((cell, cellIndex) => (
                  <td
                    key={cellIndex}
                    className="max-w-[280px] truncate border-b border-r border-[var(--color-border)] px-2 py-1 text-[var(--color-text-primary)]"
                    title={cell}
                  >
                    {cell}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="flex items-center gap-3 text-[11px] text-[var(--color-text-tertiary)]">
        <span>{t('library.preview.sheetSize', { rows: sheet.totalRows, cols: sheet.totalCols })}</span>
        {sheet.truncated && <span className="text-[var(--color-warning)]">{t('library.preview.truncated')}</span>}
      </div>
    </div>
  )
}

function TextPreview({
  text,
  language,
  truncated,
}: {
  text: string
  language: string
  truncated: boolean
}) {
  const t = useTranslation()
  return (
    <div className="space-y-2">
      <div className="max-h-[480px] overflow-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)]">
        {language === 'markdown' ? (
          <div className="px-5 py-4">
            <MarkdownRenderer content={text} variant="document" />
          </div>
        ) : (
          <pre className="whitespace-pre-wrap break-words p-4 font-[var(--font-mono)] text-[11px] leading-relaxed text-[var(--color-text-primary)]">
            {text}
          </pre>
        )}
      </div>
      {truncated && <p className="text-[11px] text-[var(--color-warning)]">{t('library.preview.truncated')}</p>}
    </div>
  )
}

function MediaPreview({ kind, url }: { kind: string; url: string | null }) {
  const resolved = absoluteLibraryUrl(url)
  if (!resolved) return <UnsupportedPreview reason="file-missing" />
  if (kind === 'image') {
    return <img src={resolved} alt="" className="max-h-[520px] w-full rounded-lg object-contain" draggable={false} />
  }
  if (kind === 'video') {
    return <video src={resolved} controls className="max-h-[520px] w-full rounded-lg bg-black" />
  }
  if (kind === 'audio') {
    return <audio src={resolved} controls className="w-full" />
  }
  if (kind === 'pdf') {
    return (
      <iframe
        title="pdf-preview"
        src={resolved}
        className="h-[560px] w-full rounded-lg border border-[var(--color-border)]"
      />
    )
  }
  return <UnsupportedPreview reason={kind} />
}

function WebPreview({ url, html }: { url: string | null; html: string | null }) {
  if (url) {
    return (
      <iframe
        title="web-preview"
        src={absoluteLibraryUrl(url) ?? undefined}
        sandbox="allow-scripts allow-forms allow-modals allow-popups"
        className="h-[560px] w-full rounded-lg border border-[var(--color-border)] bg-white"
      />
    )
  }
  if (html) {
    return (
      <iframe
        title="web-preview"
        srcDoc={html}
        sandbox="allow-scripts allow-forms allow-modals"
        className="h-[560px] w-full rounded-lg border border-[var(--color-border)] bg-white"
      />
    )
  }
  return <UnsupportedPreview reason="web-empty" />
}

function UnsupportedPreview({ reason }: { reason: string }) {
  const t = useTranslation()
  return (
    <div className="flex flex-col items-center justify-center gap-2 rounded-lg border border-dashed border-[var(--color-border)] px-6 py-12 text-center">
      <span className="material-symbols-outlined text-[32px] text-[var(--color-text-tertiary)]">visibility_off</span>
      <p className="text-xs font-medium text-[var(--color-text-secondary)]">{t('library.preview.unsupported')}</p>
      <p className="text-[11px] text-[var(--color-text-tertiary)] break-words">{reason}</p>
    </div>
  )
}
