// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useMemo, useState } from 'react'
import { ImageGalleryModal } from './ImageGalleryModal'
import { getBaseUrl, withAuthToken } from '../../api/client'
import { useTranslation } from '../../i18n'

const QUICK_SCAN_LIMIT_CHARS = 4000

type MediaKind = 'image' | 'video' | 'audio'

const MEDIA_EXTENSIONS: Record<MediaKind, string> = {
  image: 'png|jpe?g|gif|webp|svg|bmp|avif|ico',
  video: 'mp4|webm|mov|m4v|mkv',
  audio: 'mp3|wav|ogg|m4a|flac|aac',
}

function looksLikelyToContainMediaPath(text: string): boolean {
  if (!text) return false
  const len = text.length
  const sample = len > QUICK_SCAN_LIMIT_CHARS ? text.slice(0, QUICK_SCAN_LIMIT_CHARS) : text
  return /\.(png|jpe?g|gif|webp|svg|bmp|avif|ico|mp4|webm|mov|m4v|mkv|mp3|wav|ogg|m4a|flac|aac)/i.test(sample)
}

const IMAGE_EXTENSIONS = /\.(png|jpe?g|gif|webp|svg|bmp|avif|ico)$/i
const VIDEO_EXTENSIONS = /\.(mp4|webm|mov|m4v|mkv)$/i
const AUDIO_EXTENSIONS = /\.(mp3|wav|ogg|m4a|flac|aac)$/i
const FENCED_CODE_RE = /(^|\n)[ \t]*(`{3,}|~{3,})[^\n]*\n[\s\S]*?(?:\n[ \t]*\2[ \t]*(?=\n|$)|$)/g
const INLINE_CODE_RE = /(`+)[^`\n]*?\1/g

function stripCode(text: string): string {
  return text.replace(FENCED_CODE_RE, '$1').replace(INLINE_CODE_RE, ' ')
}

function mediaKind(path: string): MediaKind | null {
  if (IMAGE_EXTENSIONS.test(path)) return 'image'
  if (VIDEO_EXTENSIONS.test(path)) return 'video'
  if (AUDIO_EXTENSIONS.test(path)) return 'audio'
  return null
}

export function extractImagePaths(text: string): string[] {
  const prose = stripCode(text)
  const pattern = `(?:^|[\\s"'(])(\\/?(?:[A-Za-z]:[\\\\/]|\\/)[^\\s\`"')<>]+\\.(?:${MEDIA_EXTENSIONS.image}))`
  const regex = new RegExp(pattern, 'gim')
  const paths: string[] = []
  const seen = new Set<string>()

  let match: RegExpExecArray | null
  while ((match = regex.exec(prose)) !== null) {
    const p = match[1]!.trim()
    if (!seen.has(p) && IMAGE_EXTENSIONS.test(p)) {
      seen.add(p)
      paths.push(p)
    }
  }

  return paths
}

export function extractMediaPaths(text: string): Array<{ path: string; kind: MediaKind }> {
  const prose = stripCode(text)
  const pattern = `(?:^|[\\s"'(])(\\/?(?:[A-Za-z]:[\\\\/]|\\/)[^\\s\`"')<>]+\\.(?:${MEDIA_EXTENSIONS.image}|${MEDIA_EXTENSIONS.video}|${MEDIA_EXTENSIONS.audio}))`
  const regex = new RegExp(pattern, 'gim')
  const out: Array<{ path: string; kind: MediaKind }> = []
  const seen = new Set<string>()
  let match: RegExpExecArray | null
  while ((match = regex.exec(prose)) !== null) {
    const p = match[1]!.trim()
    const kind = mediaKind(p)
    if (kind && !seen.has(p)) {
      seen.add(p)
      out.push({ path: p, kind })
    }
  }
  return out
}

function fileUrl(filePath: string): string {
  return withAuthToken(`${getBaseUrl()}/api/filesystem/file?path=${encodeURIComponent(filePath)}`)
}

function fileName(filePath: string): string {
  return filePath.split(/[\\/]/).pop() || filePath
}

type Props = {
  text: string
}

export function InlineImageGallery({ text }: Props) {
  const t = useTranslation()
  const [activeIndex, setActiveIndex] = useState<number | null>(null)
  const [failed, setFailed] = useState<ReadonlySet<string>>(() => new Set())
  const mayContainMedia = useMemo(() => looksLikelyToContainMediaPath(text), [text])

  const mediaItems = useMemo(
    () => (mayContainMedia ? extractMediaPaths(text) : []),
    [mayContainMedia, text],
  )

  const items = useMemo(
    () =>
      mediaItems
        .map((entry) => {
          const src = fileUrl(entry.path)
          return { ...entry, src, name: fileName(entry.path) }
        })
        .filter((item) => !failed.has(item.src)),
    [mediaItems, failed],
  )

  const images = useMemo(
    () => items.filter((item) => item.kind === 'image'),
    [items],
  )

  const markFailed = useCallback((src: string) => {
    setFailed((prev) => {
      if (prev.has(src)) return prev
      const next = new Set(prev)
      next.add(src)
      return next
    })
    setActiveIndex(null)
  }, [])

  if (items.length === 0) return null

  const galleryImages = images.map((img) => ({ src: img.src, name: img.name }))

  return (
    <>
      <div className="mt-3 min-w-0 space-y-2">
        <div className="flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider text-[var(--color-outline)]">
          <span className="material-symbols-outlined text-[12px]">image</span>
          {items.length === 1
            ? t('chat.inlineMedia.one')
            : t('chat.inlineMedia.many', { count: items.length })}
        </div>
        <div className="grid grid-cols-2 gap-2">
          {items.map((item) => {
            if (item.kind === 'video') {
              return (
                <div
                  key={item.src}
                  className="min-w-0 overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)]"
                >
                  <video
                    src={item.src}
                    controls
                    playsInline
                    preload="metadata"
                    onError={() => markFailed(item.src)}
                    className="w-full bg-black"
                    style={{ maxHeight: 300 }}
                  />
                  <span className="block truncate px-2.5 py-1.5 text-[10px] font-medium text-[var(--color-text-tertiary)]">
                    {item.name}
                  </span>
                </div>
              )
            }
            if (item.kind === 'audio') {
              return (
                <div
                  key={item.src}
                  className="col-span-2 flex min-w-0 flex-col gap-1 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-2.5 py-2"
                >
                  <audio
                    src={item.src}
                    controls
                    preload="metadata"
                    onError={() => markFailed(item.src)}
                    className="w-full"
                  />
                  <span className="truncate text-[10px] font-medium text-[var(--color-text-tertiary)]">
                    {item.name}
                  </span>
                </div>
              )
            }
            const imageIndex = images.findIndex((img) => img.src === item.src)
            return (
              <button
                key={item.src}
                type="button"
                onClick={() => setActiveIndex(imageIndex >= 0 ? imageIndex : null)}
                title={item.name}
                className="group relative min-w-0 overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] text-left shadow-sm transition-all hover:border-[var(--color-brand)]/40 hover:shadow-md"
                style={{ height: images.length === 1 && items.length === 1 ? 400 : 240 }}
              >
                <img
                  src={item.src}
                  alt={item.name}
                  loading="lazy"
                  className="h-full w-full object-contain"
                  onError={() => markFailed(item.src)}
                />
                <div className="absolute inset-0 flex items-center justify-center bg-black/0 opacity-0 transition-all group-hover:bg-black/20 group-hover:opacity-100">
                  <span className="material-symbols-outlined rounded-full bg-[var(--color-surface-container-lowest)]/90 p-2 text-[20px] text-[var(--color-text-primary)] shadow-lg">
                    fullscreen
                  </span>
                </div>
                <div className="absolute bottom-0 left-0 right-0 bg-gradient-to-t from-black/60 to-transparent px-2.5 pb-2 pt-6">
                  <span className="block truncate text-[10px] font-medium text-white/90 drop-shadow-sm">
                    {item.name}
                  </span>
                </div>
              </button>
            )
          })}
        </div>
      </div>

      {activeIndex !== null && activeIndex >= 0 && activeIndex < galleryImages.length && (
        <ImageGalleryModal
          open={activeIndex !== null}
          images={galleryImages}
          activeIndex={activeIndex}
          onClose={() => setActiveIndex(null)}
          onSelect={setActiveIndex}
        />
      )}
    </>
  )
}
