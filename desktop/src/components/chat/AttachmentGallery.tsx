// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useState } from 'react'
import { ImageGalleryModal } from './ImageGalleryModal'
import { workspaceFilesApi } from '../../api/workspaceFiles'
import { useTranslation } from '../../i18n'

export type AttachmentPreview = {
  id?: string
  type: 'image' | 'file'
  name: string
  data?: string
  previewUrl?: string
  path?: string
}

type Props = {
  attachments: AttachmentPreview[]
  variant?: 'composer' | 'message'
  onRemove?: (id: string) => void
}

const pathImageSrcCache = new Map<string, Promise<string | null>>()
const rawIdByRootCache = new Map<string, Promise<string | null>>()
const MAX_ROOT_PROBE_LEVELS = 8

function rawIdForRoot(root: string): Promise<string | null> {
  let promise = rawIdByRootCache.get(root)
  if (!promise) {
    promise = workspaceFilesApi
      .rawHandle({ root })
      .then((r) => r.rawId)
      .catch(() => null)
    rawIdByRootCache.set(root, promise)
  }
  return promise
}

function resolvePathImageSrc(path: string): Promise<string | null> {
  let promise = pathImageSrcCache.get(path)
  if (!promise) {
    promise = (async () => {
      const parts = path.replace(/\\/g, '/').split('/').filter(Boolean)
      if (parts.length < 2) return null
      const maxCut = parts.length - 1
      const minCut = Math.max(1, maxCut - MAX_ROOT_PROBE_LEVELS)
      for (let cut = maxCut; cut >= minCut; cut--) {
        const root = parts.slice(0, cut).join('/')
        const rel = parts.slice(cut).join('/')
        if (!root || !rel) continue
        const rawId = await rawIdForRoot(root)
        if (rawId) return workspaceFilesApi.rawUrl(rawId, rel)
      }
      return null
    })().catch(() => null)
    pathImageSrcCache.set(path, promise)
  }
  return promise
}

function attachmentKey(attachment: AttachmentPreview, index: number): string {
  return attachment.id || `${attachment.name}-${index}`
}

function UnavailableImage({
  name,
  label,
  compact,
}: {
  name: string
  label: string
  compact: boolean
}) {
  if (compact) {
    return (
      <div
        role="img"
        aria-label={`${label}: ${name}`}
        title={`${label}: ${name}`}
        className="flex h-16 w-16 flex-col items-center justify-center gap-0.5 overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-1"
      >
        <span className="material-symbols-outlined text-[18px] text-[var(--color-text-tertiary)]">
          broken_image
        </span>
        <span className="max-w-full truncate text-[9px] leading-tight text-[var(--color-text-tertiary)]">
          {name}
        </span>
      </div>
    )
  }
  return (
    <div
      role="img"
      aria-label={`${label}: ${name}`}
      className="flex w-full max-w-[360px] flex-col items-center justify-center gap-1.5 overflow-hidden rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-4 text-center"
      style={{ height: 240 }}
    >
      <span className="material-symbols-outlined text-[28px] text-[var(--color-text-tertiary)]">
        broken_image
      </span>
      <span className="text-xs font-medium text-[var(--color-text-secondary)]">{label}</span>
      <span
        className="max-w-full truncate text-[11px] text-[var(--color-text-tertiary)]"
        title={name}
      >
        {name}
      </span>
    </div>
  )
}

export function AttachmentGallery({ attachments, variant = 'message', onRemove }: Props) {
  const t = useTranslation()
  const [activeImageIndex, setActiveImageIndex] = useState<number | null>(null)
  const [resolvedByPath, setResolvedByPath] = useState<Record<string, string>>({})
  const [failedSrcByKey, setFailedSrcByKey] = useState<Record<string, string>>({})

  useEffect(() => {
    let cancelled = false
    for (const attachment of attachments) {
      if (attachment.type !== 'image' || attachment.previewUrl || attachment.data) continue
      const path = attachment.path
      if (!path || resolvedByPath[path] !== undefined) continue
      void resolvePathImageSrc(path).then((src) => {
        if (cancelled) return
        setResolvedByPath((cur) =>
          cur[path] !== undefined ? cur : { ...cur, [path]: src ?? '' },
        )
      })
    }
    return () => {
      cancelled = true
    }
  }, [attachments, resolvedByPath])

  const srcFor = (attachment: AttachmentPreview): string =>
    attachment.previewUrl ||
    attachment.data ||
    (attachment.path ? resolvedByPath[attachment.path] || '' : '')

  const images = useMemo(() => {
    const out: Array<{ src: string; name: string }> = []
    attachments.forEach((attachment, index) => {
      if (attachment.type !== 'image') return
      const src =
        attachment.previewUrl ||
        attachment.data ||
        (attachment.path ? resolvedByPath[attachment.path] || '' : '')
      if (!src) return
      if (failedSrcByKey[attachmentKey(attachment, index)] === src) return
      out.push({ src, name: attachment.name })
    })
    return out
  }, [attachments, resolvedByPath, failedSrcByKey])

  if (attachments.length === 0) return null

  const isComposer = variant === 'composer'
  const unavailableLabel = t('chat.attachment.loadFailed')

  return (
    <>
      <div className={isComposer ? 'flex flex-wrap items-center gap-2' : 'grid grid-cols-1 gap-2 sm:grid-cols-2'}>
        {attachments.map((attachment, index) => {
          const key = attachmentKey(attachment, index)
          const src = attachment.type === 'image' ? srcFor(attachment) : ''
          const removeButton =
            onRemove && attachment.id ? (
              <button
                type="button"
                onClick={() => onRemove(attachment.id!)}
                className="absolute -right-1 -top-1 flex h-5 w-5 items-center justify-center rounded-full bg-[var(--color-error)] text-[10px] text-[var(--color-on-error)] opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100"
                aria-label={t('chat.attachment.remove', { name: attachment.name })}
                title={t('chat.attachment.remove', { name: attachment.name })}
              >
                ×
              </button>
            ) : null
          if (
            attachment.type === 'image' &&
            !isComposer &&
            !src &&
            attachment.path &&
            resolvedByPath[attachment.path] === undefined
          ) {
            return (
              <div
                key={key}
                className="w-full max-w-[360px] animate-pulse overflow-hidden rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)]"
                style={{ height: 240 }}
              />
            )
          }
          if (attachment.type === 'image' && !isComposer && !src && attachment.path) {
            return (
              <UnavailableImage
                key={key}
                name={attachment.name}
                label={unavailableLabel}
                compact={false}
              />
            )
          }
          if (attachment.type === 'image' && src && failedSrcByKey[key] === src) {
            return (
              <div key={key} className={isComposer ? 'group relative' : ''}>
                <UnavailableImage
                  name={attachment.name}
                  label={unavailableLabel}
                  compact={isComposer}
                />
                {removeButton}
              </div>
            )
          }
          if (attachment.type === 'image' && src) {
            return (
              <div key={key} className={isComposer ? 'group relative' : ''}>
                <button
                  type="button"
                  onClick={() => setActiveImageIndex(images.findIndex((image) => image.src === src))}
                  className={
                    isComposer
                      ? 'overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)]'
                      : 'w-full max-w-[360px] overflow-hidden rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] text-left shadow-sm transition-transform hover:scale-[1.01]'
                  }
                  style={isComposer ? undefined : { height: 240 }}
                >
                  <img
                    src={src}
                    alt={attachment.name}
                    onError={() =>
                      setFailedSrcByKey((cur) =>
                        cur[key] === src ? cur : { ...cur, [key]: src },
                      )
                    }
                    className={
                      isComposer
                        ? 'h-16 w-16 object-cover'
                        : 'h-full w-full object-cover'
                    }
                  />
                </button>
                {removeButton}
              </div>
            )
          }

          return (
            <div
              key={key}
              className="flex items-center gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2 text-xs text-[var(--color-text-secondary)]"
            >
              <span className="material-symbols-outlined text-[14px]">attach_file</span>
              <span className="max-w-[220px] truncate">{attachment.name}</span>
              {onRemove && attachment.id && (
                <button
                  type="button"
                  onClick={() => onRemove(attachment.id!)}
                  className="ml-1 text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-error)]"
                  aria-label={t('chat.attachment.remove', { name: attachment.name })}
                  title={t('chat.attachment.remove', { name: attachment.name })}
                >
                  <span className="material-symbols-outlined text-[14px]">close</span>
                </button>
              )}
            </div>
          )
        })}
      </div>

      {activeImageIndex !== null && activeImageIndex >= 0 && (
        <ImageGalleryModal
          open={activeImageIndex !== null}
          images={images}
          activeIndex={activeImageIndex}
          onClose={() => setActiveImageIndex(null)}
          onSelect={setActiveImageIndex}
        />
      )}
    </>
  )
}
