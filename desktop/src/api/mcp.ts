// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api, getBaseUrl, withAuthToken } from './client'
import type {
  McpMarketInstallResponse,
  McpMarketItem,
  McpMarketListResponse,
  McpServerRecord,
  McpUpsertPayload,
} from '../types/mcp'

export function mcpMarketIconSrc(item: Pick<McpMarketItem, 'icon' | 'iconProxy'>) {
  if (item.iconProxy) return withAuthToken(`${getBaseUrl()}${item.iconProxy}`)
  return item.icon ?? null
}

export const mcpApi = {
  list: (cwd?: string) => {
    const query = cwd ? `?cwd=${encodeURIComponent(cwd)}` : ''
    return api.get<{ servers: McpServerRecord[]; configLocation?: string; mcpEnabled?: boolean }>(`/api/mcp${query}`)
  },

  status: (name: string, cwd?: string) => {
    const query = cwd ? `?cwd=${encodeURIComponent(cwd)}` : ''
    return api.get<{ server: McpServerRecord }>(`/api/mcp/${encodeURIComponent(name)}/status${query}`)
  },

  create: (name: string, payload: McpUpsertPayload, cwd?: string) => {
    return api.post<{ server: McpServerRecord }>('/api/mcp', {
      name,
      ...payload,
      ...(cwd ? { cwd } : {}),
    })
  },

  update: (name: string, payload: McpUpsertPayload, cwd?: string) => {
    return api.put<{ server: McpServerRecord }>(`/api/mcp/${encodeURIComponent(name)}`, {
      ...payload,
      ...(cwd ? { cwd } : {}),
    })
  },

  remove: (name: string, scope: string, cwd?: string) => {
    const query = new URLSearchParams({ scope })
    if (cwd) query.set('cwd', cwd)
    return api.delete<{ ok: true }>(`/api/mcp/${encodeURIComponent(name)}?${query.toString()}`)
  },

  toggle: (name: string, cwd?: string) => {
    return api.post<{ server: McpServerRecord }>(`/api/mcp/${encodeURIComponent(name)}/toggle`, cwd ? { cwd } : {})
  },

  reconnect: (name: string, cwd?: string) => {
    return api.post<{ server: McpServerRecord }>(`/api/mcp/${encodeURIComponent(name)}/reconnect`, cwd ? { cwd } : {})
  },

  market: (params: { q?: string; page?: number; pageSize?: number; category?: string }) => {
    const query = new URLSearchParams()
    if (params.q?.trim()) query.set('q', params.q.trim())
    if (params.page) query.set('page', String(params.page))
    if (params.pageSize) query.set('pageSize', String(params.pageSize))
    if (params.category?.trim()) query.set('category', params.category.trim())
    const suffix = query.toString() ? `?${query.toString()}` : ''
    return api.get<McpMarketListResponse>(`/api/mcp-market${suffix}`, { timeout: 45_000 })
  },

  marketDetail: (id: string) => {
    return api.get<{ detail: McpMarketItem }>(`/api/mcp-market/detail?id=${encodeURIComponent(id)}`, { timeout: 45_000 })
  },

  marketInstall: (id: string, name?: string) => {
    return api.post<McpMarketInstallResponse>('/api/mcp-market/install', {
      id,
      ...(name ? { name } : {}),
    }, { timeout: 60_000 })
  },
}
