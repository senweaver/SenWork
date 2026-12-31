// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useState } from 'react'
import { absoluteLibraryUrl, libraryApi, type LibraryItem, type LibraryItemKind } from '../../api/library'

const urlCache = new Map<string, string>()
const inflight = new Map<string, Promise<string | null>>()

const KIND_ICONS: Record<LibraryItemKind, string> = {
  image: 'image',
  video: 'movie',
  audio: 'audiotrack',
  document: 'description',
  spreadsheet: 'table_chart',
  presentation: 'slideshow',
  pdf: 'picture_as_pdf',
  web: 'language',
  text: 'article',
  archive: 'folder_zip',
  other: 'insert_drive_file',
}

export function libraryKindIcon(kind: LibraryItemKind): string {
  return KIND_ICONS[kind] ?? 'insert_drive_file'
}

export function useLibraryFileUrl(itemId: string, enabled = true): string | null {
  const [url, setUrl] = useState<string | null>(() => urlCache.get(itemId) ?? null)

  useEffect(() => {
    if (!enabled || !itemId) {
      setUrl(null)
      return
    }
    const cached = urlCache.get(itemId)
    if (cached) {
      setUrl(cached)
      return
    }
    let cancelled = false
    let request = inflight.get(itemId)
    if (!request) {
      request = libraryApi
        .fileUrl(itemId)
        .then((res) => {
          const resolved = absoluteLibraryUrl(res.url)
          if (resolved) urlCache.set(itemId, resolved)
          return resolved
        })
        .catch(() => null)
        .finally(() => {
          inflight.delete(itemId)
        })
      inflight.set(itemId, request)
    }
    void request.then((resolved) => {
      if (!cancelled) setUrl(resolved)
    })
    return () => {
      cancelled = true
    }
  }, [itemId, enabled])

  return url
}

export function LibraryThumb({
  item,
  className = '',
  iconClass = 'text-[34px]',
}: {
  item: LibraryItem
  className?: string
  iconClass?: string
}) {
  const wantsImage = item.kind === 'image' && item.exists
  const url = useLibraryFileUrl(item.id, wantsImage)
  if (wantsImage && url) {
    return (
      <div className={`overflow-hidden bg-[var(--color-surface-container-high)] ${className}`}>
        <img src={url} alt={item.title} className="h-full w-full object-cover" draggable={false} />
      </div>
    )
  }
  return (
    <div
      className={`flex items-center justify-center bg-[var(--color-surface-container-high)] text-[var(--color-text-tertiary)] ${className}`}
    >
      <span className={`material-symbols-outlined ${iconClass}`}>{libraryKindIcon(item.kind)}</span>
    </div>
  )
}
