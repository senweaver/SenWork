// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api, getBaseUrl, withAuthToken } from './client'

export type TemplateFileStatus = 'builtin' | 'user' | 'customized' | 'stale'
export type TemplateSource = 'builtin' | 'user'

export type TemplateKindId = 'prompt-template' | 'curator-template'

export type TemplateFile = {
  path: string
  file: string
  status: TemplateFileStatus
}

export type TemplateItem = {
  kind: TemplateKindId
  id: string
  name: string
  category: string
  description: string
  surface?: string
  tags?: string[]
  model?: string | null
  aspect?: string | null
  previewImageUrl?: string | null
  previewVideoUrl?: string | null
  source: TemplateSource
  customized: boolean
  stale: boolean
  files: TemplateFile[]
}

export type TemplateLibraryCatalog = {
  promptTemplates: TemplateItem[]
  curatorTemplates: TemplateItem[]
}

export type TemplateFileResponse = {
  ok: boolean
  path: string
  status?: TemplateFileStatus
  content: string
}

export type TemplateCreateBody = {
  kind: TemplateKindId
  id: string
  name?: string
  description?: string
  category?: string
  surface?: string
  base_kind?: string
}

export function absoluteTemplatePreviewUrl(raw: string): string {
  if (!raw) return raw
  if (/^(https?|data|blob):/i.test(raw)) return raw
  return withAuthToken(
    raw.startsWith('/') ? `${getBaseUrl()}${raw}` : `${getBaseUrl()}/${raw}`,
  )
}

export const templateLibraryApi = {
  catalog() {
    return api.get<TemplateLibraryCatalog>('/api/template-library/catalog')
  },
  previewUrl(surface: string, id: string, variant: 'image' | 'video' = 'image'): string {
    const query = new URLSearchParams({ surface, id, variant })
    return absoluteTemplatePreviewUrl(`/api/template-library/preview?${query.toString()}`)
  },
  file(path: string) {
    return api.get<TemplateFileResponse>(
      `/api/template-library/file?path=${encodeURIComponent(path)}`,
    )
  },
  builtinFile(path: string) {
    return api.get<TemplateFileResponse>(
      `/api/template-library/builtin-file?path=${encodeURIComponent(path)}`,
    )
  },
  save(path: string, content: string) {
    return api.put<{ ok: boolean; path: string; status: TemplateFileStatus }>(
      '/api/template-library/file',
      { path, content },
    )
  },
  reset(path: string) {
    return api.post<{ ok: boolean; path: string; status: TemplateFileStatus }>(
      '/api/template-library/reset',
      { path },
    )
  },
  create(body: TemplateCreateBody) {
    return api.post<{ ok: boolean; id: string; kind: string }>(
      '/api/template-library/create',
      body,
    )
  },
  remove(kind: TemplateKindId, id: string, surface?: string) {
    const surfaceQuery = surface ? `&surface=${encodeURIComponent(surface)}` : ''
    return api.delete<{ ok: boolean; id: string }>(
      `/api/template-library/entry?kind=${encodeURIComponent(kind)}&id=${encodeURIComponent(id)}${surfaceQuery}`,
    )
  },
}

export async function readPromptTemplate(item: TemplateItem): Promise<string> {
  const file = item.files[0]
  if (!file) return ''
  const res = await templateLibraryApi.file(file.path)
  try {
    const parsed = JSON.parse(res.content ?? '{}') as { prompt?: string }
    return typeof parsed.prompt === 'string' ? parsed.prompt : ''
  } catch {
    return ''
  }
}
