// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api } from './client'

export type PackageKind = 'expert' | 'skill' | 'knowledge-base' | 'collection'

export type ConflictMode = 'abort' | 'overwrite' | 'rename'

export type SkillAudit = {
  name: string
  description: string
  relativePath: string
  clean: boolean
  filesScanned: number
  findings: string[]
  exists: boolean
}

export type PackageReport = {
  stagingId: string
  kind: PackageKind
  id: string
  name: string
  version: string
  author: string
  description: string
  appVersion: string
  createdAt: string
  fileCount: number
  totalSize: number
  integrityOk: boolean
  issues: string[]
  audits: SkillAudit[]
  installable: boolean
  conflict: boolean
  existingName: string | null
}

export type PackageInstallOutcome = {
  kind: PackageKind
  id: string
  name: string
  status: string
}

export type Share = {
  id: string
  kind: Extract<PackageKind, 'knowledge-base' | 'collection'>
  direction: 'published' | 'received'
  name: string
  createdAt: number
  digest: string
  localId: string | null
}

const sharePath = (id: string) => `/api/packages/shares/${encodeURIComponent(id)}`
const packageTimeout = { timeout: 600_000 }

export const packagesApi = {
  shares: () => api.get<{ shares: Share[] }>('/api/packages/shares'),
  publish: (kind: Share['kind'], id: string) =>
    api.post<Share>('/api/packages/shares/publish', { kind, id }, packageTimeout),
  receive: (stagingId: string) =>
    api.post<Share>('/api/packages/shares/receive', { stagingId }, packageTimeout),
  inspectShare: (id: string) =>
    api.post<{ report: PackageReport }>(`${sharePath(id)}/inspect`, {}, packageTimeout),
  downloadShare: (id: string) => api.getBlob(`${sharePath(id)}/download`, packageTimeout),
  removeShare: (id: string) => api.delete<unknown>(sharePath(id)),
  exportToPath: (kind: PackageKind, id: string, path: string) =>
    api.post<{ ok: boolean; fileName: string; path: string; size: number }>(
      '/api/packages/export',
      { kind, id, path },
      { timeout: 600_000 },
    ),
  exportDownload: (kind: PackageKind, id: string) =>
    api.postForBlob('/api/packages/export', { kind, id }, { timeout: 600_000 }),
  inspect: (file: Blob) =>
    api.upload<{ report: PackageReport }>('POST', '/api/packages/inspect', file, {
      timeout: 600_000,
    }),
  inspectFile: (path: string) =>
    api.post<{ report: PackageReport }>('/api/packages/inspect-file', { path }, { timeout: 600_000 }),
  install: (stagingId: string, conflict: ConflictMode) =>
    api.post<{ outcome: PackageInstallOutcome }>(
      '/api/packages/install',
      { stagingId, conflict },
      { timeout: 600_000 },
    ),
  discard: (stagingId: string) =>
    api.delete<{ ok: boolean }>(`/api/packages/staging/${encodeURIComponent(stagingId)}`),
}
