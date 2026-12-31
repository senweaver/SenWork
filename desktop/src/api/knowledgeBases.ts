// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api } from './client'

export type KnowledgeBaseSummary = {
  id: string
  name: string
  description: string
  vectorSearch: boolean
  embeddingFingerprint: string | null
  chunkTokens: number
  createdAt: number
  updatedAt: number
  documentCount: number
  chunkCount: number
  pendingCount: number
  failedCount: number
  totalBytes: number
  vectorReady: boolean
  needsReindex: boolean
}

export type KnowledgeDocumentStatus = 'pending' | 'indexing' | 'ready' | 'failed'

export type KnowledgeDocument = {
  id: string
  name: string
  sourcePath: string | null
  sourceUrl: string | null
  storedPath: string
  size: number
  sha256: string
  status: KnowledgeDocumentStatus
  error: string | null
  chunkCount: number
  embedded: boolean
  createdAt: number
  updatedAt: number
}

export type EmbeddingStatus = {
  enabled: boolean
  provider: string
  providerId: string | null
  model: string
  dimensions: number
  fingerprint: string | null
  source: 'auto' | 'provider' | 'legacy' | 'none' | 'error'
  auto: boolean
  error: string | null
}

export type EmbeddingOption = {
  providerId: string
  providerName: string
  model: string
  dimensions: number
}

export type EmbeddingPreference = {
  providerId: string | null
  model: string | null
  dimensions: number | null
}

export type KnowledgeSearchHit = {
  knowledgeBaseId: string
  knowledgeBaseName: string
  documentId: string
  documentName: string
  chunkIndex: number
  heading: string | null
  text: string
  score: number
  keywordRank: number | null
  vectorRank: number | null
}

export type KnowledgeBaseDetail = {
  knowledgeBase: KnowledgeBaseSummary
  documents: KnowledgeDocument[]
}

export type KnowledgeChunk = {
  index: number
  heading: string | null
  text: string
}

export type PathImportError = { path: string; error: string }
export type LinkImportError = { url: string; error: string }

export type EmbeddingSettings = {
  provider: string
  providerId: string | null
  model: string
  dimensions: number
  auto: boolean
  source: EmbeddingStatus['source']
  preference: EmbeddingPreference
  status: EmbeddingStatus
  options: EmbeddingOption[]
}

export type EmbeddingTestResult = {
  ok: boolean
  provider?: string
  model?: string
  dimensions?: number
  latencyMs?: number
  error?: string
  status: EmbeddingStatus
}

function path(id: string): string {
  return `/api/knowledge-bases/${encodeURIComponent(id)}`
}

export const knowledgeBasesApi = {
  list: () =>
    api.get<{ knowledgeBases: KnowledgeBaseSummary[]; embedding: EmbeddingStatus }>(
      '/api/knowledge-bases',
    ),
  create: (name: string, description: string) =>
    api.post<KnowledgeBaseDetail>('/api/knowledge-bases', { name, description }),
  get: (id: string) => api.get<KnowledgeBaseDetail>(path(id)),
  update: (
    id: string,
    patch: { name?: string; description?: string; vectorSearch?: boolean },
  ) => api.patch<KnowledgeBaseDetail>(path(id), patch),
  remove: (id: string) => api.delete<{ ok: boolean }>(path(id)),
  addPaths: (id: string, paths: string[]) =>
    api.post<{ documents: KnowledgeDocument[]; errors: PathImportError[] }>(
      `${path(id)}/documents`,
      { paths },
      { timeout: 600_000 },
    ),
  upload: (id: string, file: File) =>
    api.upload<{ document: KnowledgeDocument }>(
      'POST',
      `${path(id)}/upload?name=${encodeURIComponent(file.name)}`,
      file,
    ),
  addLinks: (id: string, urls: string[]) =>
    api.post<{ documents: KnowledgeDocument[]; errors: LinkImportError[] }>(
      `${path(id)}/links`,
      { urls },
      { timeout: 600_000 },
    ),
  removeDocument: (id: string, documentId: string) =>
    api.delete<{ ok: boolean }>(`${path(id)}/documents/${encodeURIComponent(documentId)}`),
  reindexDocument: (id: string, documentId: string) =>
    api.post<{ ok: boolean }>(`${path(id)}/documents/${encodeURIComponent(documentId)}/reindex`),
  documentChunks: (id: string, documentId: string, limit = 50) =>
    api.get<{ chunks: KnowledgeChunk[] }>(
      `${path(id)}/documents/${encodeURIComponent(documentId)}/chunks?limit=${limit}`,
    ),
  reindex: (id: string) => api.post<{ ok: boolean; queued: number }>(`${path(id)}/reindex`),
  search: (query: string, ids: string[], limit = 8) =>
    api.post<{ hits: KnowledgeSearchHit[]; elapsedMs: number }>(
      '/api/knowledge-bases/search',
      { query, ids, limit },
      { timeout: 60_000 },
    ),
  embeddingSettings: () => api.get<EmbeddingSettings>('/api/knowledge-bases/embedding'),
  updateEmbeddingSettings: (patch: {
    providerId: string | null
    model: string | null
    dimensions: number | null
  }) => api.put<EmbeddingSettings>('/api/knowledge-bases/embedding', patch),
  testEmbedding: (patch: {
    providerId: string | null
    model: string | null
    dimensions: number | null
  }) =>
    api.post<EmbeddingTestResult>(
      '/api/knowledge-bases/embedding/test',
      patch,
      { timeout: 120_000 },
    ),
}
