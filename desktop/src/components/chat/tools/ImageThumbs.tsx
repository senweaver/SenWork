// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useState } from 'react'
import { ImageGalleryModal } from '../ImageGalleryModal'
import { getBaseUrl, withAuthToken } from '../../../api/client'
import { useTranslation } from '../../../i18n'
import { formatBytes } from '../../../lib/formatBytes'
import { stripWinLongPathPrefix } from '../../../lib/workspacePath'
import { basename } from '../../../utils/toolFormatters'

export type ThumbImage = {
  src: string
  alt: string
  fallback?: string
  caption?: string
}

export type MetaImage = {
  path: string
  mime?: string
  width?: number
  height?: number
  bytes?: number
}

const ABSOLUTE_PATH_RE = /^(?:[A-Za-z]:[\\/]|[\\/])/

export function localImageUrl(path: string): string {
  return withAuthToken(`${getBaseUrl()}/api/filesystem/file?path=${encodeURIComponent(path)}`)
}

export function absoluteImagePath(path: string, workDir: string | null | undefined): string {
  const clean = stripWinLongPathPrefix(path)
  if (!clean || ABSOLUTE_PATH_RE.test(clean) || !workDir) return clean
  const root = stripWinLongPathPrefix(workDir)
  const separator = root.includes('\\') && !root.includes('/') ? '\\' : '/'
  const base = root.replace(/[\\/]+$/, '')
  const rel = clean.replace(/^\.[\\/]/, '')
  return `${base}${separator}${separator === '\\' ? rel.replace(/\//g, '\\') : rel}`
}

function positiveNumber(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : undefined
}

export function readMetaImages(meta: unknown): MetaImage[] {
  if (!meta || typeof meta !== 'object') return []
  const raw = (meta as { images?: unknown }).images
  if (!Array.isArray(raw)) return []
  const out: MetaImage[] = []
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue
    const obj = item as Record<string, unknown>
    const path = typeof obj.path === 'string' ? obj.path.trim() : ''
    if (!path) continue
    out.push({
      path,
      mime: typeof obj.mime === 'string' && obj.mime ? obj.mime : undefined,
      width: positiveNumber(obj.width),
      height: positiveNumber(obj.height),
      bytes: positiveNumber(obj.bytes),
    })
  }
  return out
}

export function describeMetaImage(image: MetaImage): string {
  const parts = [basename(image.path) || image.path]
  if (image.width !== undefined && image.height !== undefined) parts.push(`${image.width}×${image.height}`)
  if (image.bytes !== undefined) parts.push(formatBytes(image.bytes))
  return parts.join(' · ')
}

export function metaImageThumbs(
  images: readonly MetaImage[],
  workDir: string | null | undefined,
  fallbacks?: readonly string[],
): ThumbImage[] {
  return images.map((image, idx) => ({
    src: localImageUrl(absoluteImagePath(image.path, workDir)),
    alt: basename(image.path) || image.path,
    caption: describeMetaImage(image),
    fallback: fallbacks?.[idx],
  }))
}

function Thumb({
  image,
  onOpen,
  single,
}: {
  image: ThumbImage
  onOpen: (effectiveSrc: string) => void
  single: boolean
}) {
  const t = useTranslation()
  const [src, setSrc] = useState(image.src)
  const [broken, setBroken] = useState(false)
  useEffect(() => {
    setSrc(image.src)
    setBroken(false)
  }, [image.src])
  if (broken) {
    return (
      <div
        role="img"
        aria-label={t('tool.image.unavailable')}
        title={image.caption ?? image.alt}
        className="flex min-w-0 items-center gap-2 rounded-lg border border-dashed border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2 text-[11px] text-[var(--color-text-tertiary)]"
      >
        <span className="material-symbols-outlined shrink-0 text-[18px]">broken_image</span>
        <span className="min-w-0">
          <span className="block">{t('tool.image.unavailable')}</span>
          <span className="block truncate font-[var(--font-mono)] text-[10px]">{image.caption ?? image.alt}</span>
        </span>
      </div>
    )
  }
  return (
    <button
      type="button"
      onClick={(e) => {
        e.stopPropagation()
        onOpen(src)
      }}
      title={image.caption ?? image.alt}
      aria-label={t('tool.output.openImage')}
      className={`group relative flex min-w-0 items-center justify-center overflow-hidden rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)] transition-colors hover:border-[var(--color-primary)]/40 ${
        single ? 'max-w-full' : ''
      }`}
      style={{ height: single ? 220 : 140 }}
    >
      <img
        src={src}
        alt={image.alt}
        loading="lazy"
        decoding="async"
        className="max-h-full max-w-full object-contain"
        onError={() => {
          if (image.fallback && src !== image.fallback) setSrc(image.fallback)
          else setBroken(true)
        }}
      />
      {image.caption && (
        <span className="absolute inset-x-0 bottom-0 truncate bg-gradient-to-t from-black/60 to-transparent px-2 pb-1 pt-4 text-left text-[10px] text-white/90">
          {image.caption}
        </span>
      )}
    </button>
  )
}

export function ImageThumbGrid({ images }: { images: ThumbImage[] }) {
  const [active, setActive] = useState<{ index: number; src: string } | null>(null)
  if (images.length === 0) return null
  const gallery = images.map((img, idx) => ({
    src: active && active.index === idx ? active.src : img.src,
    name: img.caption ?? img.alt,
  }))
  const single = images.length === 1
  return (
    <>
      <div className={`grid gap-2 ${single ? 'grid-cols-1' : 'grid-cols-2 sm:grid-cols-3'}`}>
        {images.map((img, idx) => (
          <Thumb
            key={idx}
            image={img}
            single={single}
            onOpen={(src) => setActive({ index: idx, src })}
          />
        ))}
      </div>
      {active && (
        <ImageGalleryModal
          open
          images={gallery}
          activeIndex={Math.min(active.index, gallery.length - 1)}
          onClose={() => setActive(null)}
          onSelect={(index) => {
            const target = images[index]
            if (target) setActive({ index, src: target.src })
          }}
        />
      )}
    </>
  )
}

export function ToolMetaImages({
  images,
  workDir,
  fallbacks,
}: {
  images: readonly MetaImage[]
  workDir: string | null | undefined
  fallbacks?: readonly string[]
}) {
  const thumbs = useMemo(() => metaImageThumbs(images, workDir, fallbacks), [images, workDir, fallbacks])
  if (thumbs.length === 0) return null
  return <ImageThumbGrid images={thumbs} />
}
