// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api, getBaseUrl } from './client'

export type LibraryItemKind =
  | 'image'
  | 'video'
  | 'audio'
  | 'document'
  | 'spreadsheet'
  | 'presentation'
  | 'pdf'
  | 'web'
  | 'text'
  | 'archive'
  | 'other'

export const LIBRARY_KINDS: LibraryItemKind[] = [
  'image',
  'video',
  'audio',
  'document',
  'spreadsheet',
  'presentation',
  'pdf',
  'web',
  'text',
  'archive',
  'other',
]

export type LibraryItem = {
  id: string
  kind: LibraryItemKind
  title: string
  fileName: string
  path: string
  origin: 'upload' | 'generated'
  tool: string | null
  sessionId: string | null
  projectId: string | null
  mime: string
  size: number
  deckDir: string | null
  prompt: string | null
  favorite: boolean
  tags: string[]
  collectionIds: string[]
  exists: boolean
  createdAt: number
  updatedAt: number
}

export type LibraryCollection = {
  id: string
  name: string
  description: string
  itemCount: number
  createdAt: number
  updatedAt: number
}

export type LibraryOverview = {
  kinds: Array<{ kind: LibraryItemKind; count: number }>
  tags: Array<{ tag: string; count: number }>
  collections: LibraryCollection[]
}

export type LibraryQuery = {
  kind?: LibraryItemKind
  collectionId?: string
  query?: string
  favorite?: boolean
  tag?: string
  sessionId?: string
  projectId?: string
  origin?: 'upload' | 'generated'
  sort?: 'recent' | 'oldest' | 'name' | 'size'
  limit?: number
  offset?: number
}

export type SlideRun = {
  text: string
  size: number
  bold: boolean
  italic: boolean
  color: string | null
}

export type SlideParagraph = {
  runs: SlideRun[]
  align: string | null
  level: number
  bullet: boolean
}

export type SlideElement =
  | {
      kind: 'text'
      frame: [number, number, number, number] | null
      fill: string | null
      placeholder: string | null
      paragraphs: SlideParagraph[]
    }
  | { kind: 'image'; frame: [number, number, number, number] | null; src: string | null }
  | { kind: 'shape'; frame: [number, number, number, number]; fill: string }

export type SlidePreview = {
  index: number
  background: string | null
  elements: SlideElement[]
}

export type SheetPreview = {
  name: string
  startRow: number
  startCol: number
  rows: string[][]
  totalRows: number
  totalCols: number
  truncated: boolean
}

export type LibraryPreview =
  | { type: 'deck'; render: unknown }
  | { type: 'slides'; width: number; height: number; slides: SlidePreview[] }
  | { type: 'html'; html: string }
  | { type: 'sheets'; sheets: SheetPreview[] }
  | { type: 'text'; text: string; language: string; truncated: boolean }
  | { type: 'media'; kind: string }
  | { type: 'web'; url: string | null; html: string | null }
  | { type: 'unsupported'; reason: string }

export type LibraryPreviewResponse = {
  item: LibraryItem
  preview: LibraryPreview
  url: string | null
  assetBase: string | null
}

export type ImportFailure = { path: string; error: string }

function itemPath(id: string): string {
  return `/api/library/items/${encodeURIComponent(id)}`
}

function toQuery(query: LibraryQuery): string {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(query)) {
    if (value === undefined || value === null || value === '') continue
    params.set(key, String(value))
  }
  const qs = params.toString()
  return qs ? `?${qs}` : ''
}

export function absoluteLibraryUrl(relative: string | null | undefined): string | null {
  if (!relative) return null
  if (/^(https?|data|blob):/i.test(relative)) return relative
  return `${getBaseUrl()}${relative}`
}

export const libraryApi = {
  items: (query: LibraryQuery = {}) =>
    api.get<{ items: LibraryItem[]; total: number }>(`/api/library/items${toQuery(query)}`),
  overview: () => api.get<LibraryOverview>('/api/library/overview'),
  get: (id: string) => api.get<{ item: LibraryItem }>(itemPath(id)),
  update: (
    id: string,
    patch: {
      title?: string
      tags?: string[]
      favorite?: boolean
      projectId?: string
      clearProject?: boolean
    },
  ) => api.patch<{ item: LibraryItem }>(itemPath(id), patch),
  remove: (id: string, removeFile = false) =>
    api.delete<{ ok: boolean }>(`${itemPath(id)}${removeFile ? '?removeFile=true' : ''}`),
  preview: (id: string) =>
    api.get<LibraryPreviewResponse>(`${itemPath(id)}/preview`, { timeout: 120_000 }),
  fileUrl: (id: string) => api.get<{ url: string }>(`${itemPath(id)}/url`),
  open: (id: string, reveal = false) => api.post<{ ok: boolean }>(`${itemPath(id)}/open`, { reveal }),
  importPaths: (
    paths: string[],
    options: { collectionId?: string; projectId?: string; tags?: string[] } = {},
  ) =>
    api.post<{ items: LibraryItem[]; errors: ImportFailure[] }>(
      '/api/library/import',
      { paths, ...options },
      { timeout: 600_000 },
    ),
  upload: (file: File, options: { collectionId?: string; projectId?: string } = {}) => {
    const params = new URLSearchParams({ name: file.name })
    if (options.collectionId) params.set('collectionId', options.collectionId)
    if (options.projectId) params.set('projectId', options.projectId)
    return api.upload<{ item: LibraryItem }>('POST', `/api/library/upload?${params.toString()}`, file)
  },
  collections: () => api.get<{ collections: LibraryCollection[] }>('/api/library/collections'),
  createCollection: (name: string, description = '') =>
    api.post<{ collection: LibraryCollection }>('/api/library/collections', { name, description }),
  updateCollection: (id: string, patch: { name?: string; description?: string }) =>
    api.patch<{ collection: LibraryCollection }>(
      `/api/library/collections/${encodeURIComponent(id)}`,
      patch,
    ),
  removeCollection: (id: string) =>
    api.delete<{ ok: boolean }>(`/api/library/collections/${encodeURIComponent(id)}`),
  setCollectionItems: (id: string, itemIds: string[], remove = false) =>
    api.post<{ ok: boolean }>(`/api/library/collections/${encodeURIComponent(id)}/items`, {
      itemIds,
      remove,
    }),
}
