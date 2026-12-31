// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { CodeViewer } from '../CodeViewer'
import { ToolResultBlock } from '../ToolResultBlock'
import {
  basename,
  extractImageSources,
  extractPath,
  extractRange,
  extractTextContent,
} from '../../../utils/toolFormatters'
import { normalizeEol } from '../../../lib/diffParse'
import { inferLanguageFromPath } from '../../../lib/extLanguage'
import { formatBytes } from '../../../lib/formatBytes'
import { ErrorBanner, FilePathLink, IconCopyButton, MetaRows, PathText, ToolChip, type MetaRow } from './ToolPrimitives'
import {
  ImageThumbGrid,
  absoluteImagePath,
  localImageUrl,
  metaImageThumbs,
  readMetaImages,
  type MetaImage,
  type ThumbImage,
} from './ImageThumbs'
import { useToolLinkScope, withToolLinkScope } from './ToolLinkScope'

const UNCHANGED_RESULT_RE = /^\s*(?:\[)?File unchanged since (?:the )?last read\.?(?:\])?\s*$/i
const FOOTER_RE = /^\[(?:Lines (\d+)-(\d+) of (\d+)|(\d+) lines total)([^\]]*)\]$/
const COMPACTED_RE =
  /^\[Compacted view \(([^)]+)\) - (?:(\d+) lines total|lines (\d+)-(\d+) of (\d+))([^\]]*)\]$/i
const NOTICE_RE = /^\[(?:Image file|Binary file|No lines in range)[^\]]*\]$/
const CLIPPED_RE = /output clipped at \d+ KB/i
const NUMBERED_RE = /^(\d+): ?(.*)$/
const IMAGE_LINE_RE = /^\[Image: (.+) \(([^()]*)\)\]$/
const IMAGE_LINE_SCAN_LIMIT = 16_000
const LEGACY_HEAD_LIMIT = 800
const IMAGE_TOOLS = new Set(['view_image', 'image_info', 'screenshot'])
const IMAGE_EXT_RE = /\.(png|jpe?g|gif|webp|bmp|svg|ico|avif)$/i

type ReadOutput = {
  code: string
  startLine: number
  numbered: boolean
  range?: { start: number; end: number; total: number }
  totalLines?: number
  compacted?: string
  clipped?: boolean
  notice?: string
}

type ImageEntry = {
  path: string
  mime?: string
  width?: number
  height?: number
  bytes?: number
  sizeLabel?: string
}

type LegacyImage = {
  path: string
  format: string
  width?: number
  height?: number
  sizeBytes?: number
  dataUri?: string
}

type ImageView = {
  entries: ImageEntry[]
  metaImages: MetaImage[]
  notes: string[]
  legacy: LegacyImage | null
}

function parseReadOutput(text: string): ReadOutput {
  const out: ReadOutput = { code: text, startLine: 1, numbered: false }
  if (!text) return out
  const trimmed = text.trim()
  if (NOTICE_RE.test(trimmed)) {
    out.notice = trimmed.slice(1, -1)
    out.code = ''
    return out
  }
  const lines = normalizeEol(text).split('\n')
  while (lines.length > 0 && !lines[lines.length - 1]!.trim()) lines.pop()
  const last = (lines[lines.length - 1] ?? '').trim()
  const footer = FOOTER_RE.exec(last)
  const compacted = footer ? null : COMPACTED_RE.exec(last)
  if (footer) {
    lines.pop()
    if (footer[1]) {
      out.range = { start: Number(footer[1]), end: Number(footer[2]), total: Number(footer[3]) }
      out.totalLines = Number(footer[3])
    } else {
      out.totalLines = Number(footer[4])
    }
    if (CLIPPED_RE.test(footer[5] ?? '')) out.clipped = true
  } else if (compacted) {
    lines.pop()
    out.compacted = compacted[1]
    if (compacted[2] !== undefined) {
      out.totalLines = Number(compacted[2])
    } else {
      out.range = { start: Number(compacted[3]), end: Number(compacted[4]), total: Number(compacted[5]) }
      out.totalLines = Number(compacted[5])
    }
  }
  while (lines.length > 0 && !lines[lines.length - 1]!.trim()) lines.pop()
  if (lines.length === 0) {
    out.code = ''
    return out
  }
  const first = NUMBERED_RE.exec(lines[0]!)
  if (first && !compacted) {
    let expected = Number(first[1])
    const startLine = expected
    const body: string[] = []
    let consecutive = true
    for (const line of lines) {
      const m = NUMBERED_RE.exec(line)
      if (!m || Number(m[1]) !== expected) {
        consecutive = false
        break
      }
      body.push(m[2] ?? '')
      expected++
    }
    if (consecutive) {
      out.code = body.join('\n')
      out.startLine = startLine
      out.numbered = true
      return out
    }
  }
  out.code = lines.join('\n')
  return out
}

function rangeLabel(input: unknown): string {
  const range = extractRange(input)
  if (range.offset === undefined && range.limit === undefined) return ''
  const start = Math.max(1, Math.floor(range.offset ?? 1))
  if (range.limit !== undefined && range.limit > 0) return `L${start}–${start + Math.floor(range.limit) - 1}`
  return `L${start}+`
}

function imageEntryFromLine(path: string, info: string): ImageEntry {
  const entry: ImageEntry = { path: path.trim() }
  for (const raw of info.split(',')) {
    const part = raw.trim()
    if (!part) continue
    const dims = /^(\d+)\s*[x×]\s*(\d+)$/.exec(part)
    if (dims) {
      entry.width = Number(dims[1])
      entry.height = Number(dims[2])
    } else if (!entry.mime && /^[\w.+-]+\/[\w.+-]+$/.test(part)) {
      entry.mime = part
    } else if (!entry.sizeLabel) {
      entry.sizeLabel = part
    }
  }
  return entry
}

function parseImageLines(text: string): { entries: ImageEntry[]; notes: string[] } | null {
  if (text.length > IMAGE_LINE_SCAN_LIMIT || !text.trimStart().startsWith('[Image: ')) return null
  const entries: ImageEntry[] = []
  const notes: string[] = []
  for (const raw of normalizeEol(text).split('\n')) {
    const line = raw.trim()
    if (!line) continue
    const m = IMAGE_LINE_RE.exec(line)
    if (m) entries.push(imageEntryFromLine(m[1]!, m[2] ?? ''))
    else notes.push(line)
  }
  return entries.length > 0 ? { entries, notes } : null
}

function parseImageJson(text: string, fallbackPath: string): LegacyImage | null {
  const trimmed = text.trim()
  if (!trimmed.startsWith('{')) return null
  try {
    const obj = JSON.parse(trimmed) as Record<string, unknown>
    const path = typeof obj.path === 'string' ? obj.path : typeof obj.saved_to === 'string' ? obj.saved_to : fallbackPath
    const mime = typeof obj.mime_type === 'string' ? obj.mime_type : typeof obj.mime === 'string' ? obj.mime : 'image/png'
    const base64 = typeof obj.base64 === 'string' && obj.base64.length > 32 ? obj.base64 : ''
    return {
      path,
      format: typeof obj.format === 'string' ? obj.format : mime.replace(/^image\//, ''),
      width: typeof obj.width === 'number' ? obj.width : undefined,
      height: typeof obj.height === 'number' ? obj.height : undefined,
      sizeBytes: typeof obj.size_bytes === 'number' ? obj.size_bytes : typeof obj.size === 'number' ? obj.size : undefined,
      dataUri: base64 ? `data:${mime};base64,${base64}` : undefined,
    }
  } catch {
    return null
  }
}

function parseLegacyImageText(text: string, fallbackPath: string): LegacyImage | null {
  const head = text.slice(0, LEGACY_HEAD_LIMIT)
  const saved = /^Screenshot saved to: (.+)$/m.exec(head)
  const file = saved ? null : /^File: (.+)$/m.exec(head)
  if (!saved && !file) return null
  const path = (saved?.[1] ?? file?.[1] ?? fallbackPath).trim()
  const size = /^Size: (\d+) bytes/m.exec(head)
  const dims = /^Dimensions: (\d+)x(\d+)/m.exec(head)
  const format = /^Format: (.+)$/m.exec(head)
  const dataMarker = text.startsWith('data:image/') ? 0 : text.indexOf('\ndata:image/')
  const dataUri = dataMarker >= 0 ? text.slice(dataMarker).trim() : undefined
  const extension = /\.([A-Za-z0-9]+)$/.exec(path)?.[1]?.toLowerCase() ?? ''
  return {
    path,
    format: (format?.[1] ?? extension).trim(),
    width: dims ? Number(dims[1]) : undefined,
    height: dims ? Number(dims[2]) : undefined,
    sizeBytes: size ? Number(size[1]) : undefined,
    dataUri: dataUri && dataUri.length > 64 ? dataUri : undefined,
  }
}

function buildImageView(toolName: string, path: string, text: string, meta: unknown): ImageView {
  const metaImages = readMetaImages(meta)
  const fromLines = parseImageLines(text)
  const entries: ImageEntry[] = []
  if (metaImages.length > 0) {
    metaImages.forEach((image, idx) => {
      const line = fromLines?.entries[idx]
      entries.push({
        path: image.path,
        mime: image.mime ?? line?.mime,
        width: image.width ?? line?.width,
        height: image.height ?? line?.height,
        bytes: image.bytes,
        sizeLabel: line?.sizeLabel,
      })
    })
  } else if (fromLines) {
    entries.push(...fromLines.entries)
  }
  const legacy =
    entries.length === 0 && IMAGE_TOOLS.has(toolName)
      ? parseImageJson(text, path) ?? parseLegacyImageText(text, path)
      : null
  return { entries, metaImages, notes: fromLines?.notes ?? [], legacy }
}

export function getReadVerb({ toolName }: ToolViewProps, t: Translator): string | null {
  return IMAGE_TOOLS.has(toolName) ? t('tool.verb.viewed') : null
}

function useReadState(toolName: string, input: unknown, result: ToolViewProps['result']) {
  const path = extractPath(input)
  const text = useMemo(() => (result ? extractTextContent(result.content) : ''), [result])
  const meta = result?.meta
  const images = useMemo<ImageView | null>(
    () => (result && !result.isError ? buildImageView(toolName, path, text, meta) : null),
    [toolName, result, text, path, meta],
  )
  const hasImages = !!images && (images.entries.length > 0 || images.legacy !== null)
  const output = useMemo(
    () => (!hasImages && result && !result.isError ? parseReadOutput(text) : null),
    [hasImages, result, text],
  )
  return { path, text, images, hasImages, output }
}

export function ReadHeader({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const { path, text, images, hasImages, output } = useReadState(toolName, input, result)
  const tail = basename(path) || path
  const span = output?.range ? `L${output.range.start}–${output.range.end}` : rangeLabel(input)
  const unchanged = !!result && !result.isError && UNCHANGED_RESULT_RE.test(text)
  const empty =
    !!result && !result.isError && !hasImages && !text.trim() && extractImageSources(result.content).length === 0
  const first = images?.entries[0]
  const width = first?.width ?? images?.legacy?.width
  const height = first?.height ?? images?.legacy?.height
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 text-[12px] text-[var(--color-text-secondary)]">
      <span className="flex min-w-0 flex-1 items-baseline gap-2">
        <span className="min-w-0 max-w-[60%] shrink-0 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={path || toolName}>
          {tail || toolName}
        </span>
        {span && <span className="shrink-0 font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]">{span}</span>}
        {path && tail !== path && (
          <span className="min-w-0 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-tertiary)]" title={path}>
            {path}
          </span>
        )}
      </span>
      {width && height ? (
        <ToolChip tone="neutral">
          {width}×{height}
        </ToolChip>
      ) : null}
      {images && images.entries.length > 1 && (
        <ToolChip tone="neutral">{t('tool.read.imageCount', { count: images.entries.length })}</ToolChip>
      )}
      {output?.totalLines !== undefined && !output.range && (
        <ToolChip tone="neutral">{t('tool.read.totalLines', { count: output.totalLines.toLocaleString() })}</ToolChip>
      )}
      {output?.compacted && (
        <ToolChip tone="info" title={output.compacted}>
          {t('tool.read.compacted')}
        </ToolChip>
      )}
      {unchanged && (
        <ToolChip tone="outline" title={t('tool.read.unchangedTitle')} mono={false}>
          {t('tool.read.unchanged')}
        </ToolChip>
      )}
      {empty && !unchanged && (
        <ToolChip tone="outline" mono={false}>
          {t('tool.read.empty')}
        </ToolChip>
      )}
    </span>
  )
}

function entrySize(entry: ImageEntry): string {
  if (entry.bytes !== undefined) return formatBytes(entry.bytes)
  return entry.sizeLabel ?? ''
}

function ImageCaption({ entry }: { entry: ImageEntry }) {
  const size = entrySize(entry)
  return (
    <figcaption className="flex min-w-0 flex-wrap items-center gap-1.5 text-[11px] text-[var(--color-text-tertiary)]">
      <span className="material-symbols-outlined shrink-0 text-[13px]">image</span>
      <FilePathLink path={entry.path} className="flex min-w-0 max-w-full">
        <PathText path={entry.path} className="text-[11px]" />
      </FilePathLink>
      {entry.mime && <ToolChip tone="outline">{entry.mime}</ToolChip>}
      {entry.width !== undefined && entry.height !== undefined && (
        <ToolChip tone="neutral">
          {entry.width}×{entry.height}
        </ToolChip>
      )}
      {size && <ToolChip tone="neutral">{size}</ToolChip>}
    </figcaption>
  )
}

function ImageResult({ view, path, content }: { view: ImageView; path: string; content: unknown }) {
  const t = useTranslation()
  const scope = useToolLinkScope()
  const blocks = useMemo(() => extractImageSources(content), [content])
  const thumbs = useMemo<ThumbImage[]>(() => {
    if (view.metaImages.length > 0) {
      return metaImageThumbs(
        view.metaImages,
        scope.workDir,
        blocks.map((b) => b.src),
      )
    }
    if (blocks.length > 0) return blocks.map((b) => ({ src: b.src, alt: b.alt }))
    if (view.entries.length > 0) {
      return view.entries.map((entry) => ({
        src: localImageUrl(absoluteImagePath(entry.path, scope.workDir)),
        alt: basename(entry.path) || entry.path,
        caption: basename(entry.path) || entry.path,
      }))
    }
    const target = view.legacy?.path || path
    const alt = basename(target) || t('tool.read.imageAlt')
    const local = target && IMAGE_EXT_RE.test(target) ? localImageUrl(absoluteImagePath(target, scope.workDir)) : undefined
    if (view.legacy?.dataUri) return [{ src: view.legacy.dataUri, alt, fallback: local, caption: basename(target) || undefined }]
    if (local) return [{ src: local, alt, caption: basename(target) || undefined }]
    return []
  }, [view, blocks, path, scope.workDir, t])
  const rows: MetaRow[] = []
  const legacy = view.legacy
  if (legacy?.format) rows.push({ label: t('tool.read.format'), value: legacy.format })
  if (legacy?.width && legacy.height) rows.push({ label: t('tool.read.dimensions'), value: `${legacy.width} × ${legacy.height}` })
  if (legacy?.sizeBytes !== undefined) rows.push({ label: t('tool.read.size'), value: formatBytes(legacy.sizeBytes) })
  return (
    <figure className="m-0 min-w-0 space-y-2">
      {thumbs.length > 0 && <ImageThumbGrid images={thumbs} />}
      {view.entries.map((entry, idx) => (
        <ImageCaption key={`${entry.path}-${idx}`} entry={entry} />
      ))}
      {view.notes.length > 0 && (
        <div className="space-y-0.5 text-[10.5px] text-[var(--color-text-tertiary)]">
          {view.notes.map((note, idx) => (
            <div key={idx} className="[overflow-wrap:anywhere]">
              {note}
            </div>
          ))}
        </div>
      )}
      <MetaRows rows={rows} />
    </figure>
  )
}

function ReadDetailView({ toolName, input, result }: ToolViewProps) {
  const t = useTranslation()
  const { path, text, images, hasImages, output } = useReadState(toolName, input, result)
  const language = useMemo(() => inferLanguageFromPath(path), [path])
  const unchanged = !!result && !result.isError && UNCHANGED_RESULT_RE.test(text)
  const startLine = output?.numbered ? output.startLine : output?.range?.start ?? 1
  const contentImages = useMemo(
    () => (result && !result.isError ? extractImageSources(result.content).length : 0),
    [result],
  )
  const showImages = !!images && (hasImages || (IMAGE_TOOLS.has(toolName) && contentImages > 0))
  const hasCaptions = showImages && !!images && images.entries.length > 0

  return (
    <div className="min-w-0 space-y-2">
      {path && !hasCaptions && (
        <div className="flex min-w-0 items-center gap-2 rounded-md border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-1.5">
          <FilePathLink
            path={path}
            line={output?.numbered ? output.startLine : output?.range?.start}
            className="flex min-w-0 flex-1"
          >
            <PathText path={path} className="text-[11px]" />
          </FilePathLink>
          {output?.range && (
            <ToolChip tone="neutral">
              {t('tool.read.ofTotal', {
                range: `${output.range.start}–${output.range.end}`,
                total: output.range.total.toLocaleString(),
              })}
            </ToolChip>
          )}
          {output?.compacted && (
            <ToolChip tone="info" title={output.compacted}>
              {t('tool.read.compacted')}
            </ToolChip>
          )}
          {output?.clipped && <ToolChip tone="warning">{t('tool.read.clipped')}</ToolChip>}
          <IconCopyButton text={path} label={t('diff.copyPath')} />
        </div>
      )}
      {!result ? null : result.isError ? (
        <ErrorBanner text={text || t('tool.status.failed')} />
      ) : showImages && images ? (
        <ImageResult view={images} path={path} content={result.content} />
      ) : unchanged ? (
        <div className="text-[11px] text-[var(--color-text-tertiary)]">{t('tool.read.unchangedTitle')}</div>
      ) : output?.notice ? (
        <div className="rounded-md border border-[var(--color-border)]/60 bg-[var(--color-surface-container-low)] px-3 py-1.5 text-[11px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">
          {output.notice}
        </div>
      ) : output && output.code ? (
        <CodeViewer
          code={output.code}
          language={path ? language : 'text'}
          maxLines={24}
          showLineNumbers={output.numbered}
          startLine={startLine}
        />
      ) : text.trim() || contentImages > 0 ? (
        <ToolResultBlock content={result.content} isError={false} standalone={false} />
      ) : (
        <div className="text-[11px] text-[var(--color-text-tertiary)]">{t('tool.read.empty')}</div>
      )}
    </div>
  )
}

export const ReadDetail = withToolLinkScope(ReadDetailView, { metaImages: false })
