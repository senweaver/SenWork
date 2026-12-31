import { api } from './client'

export type PluginMarketEntry = {
  id: string
  name: string
  description?: string
  version: string
  author?: string
  categories?: string[]
  downloads?: number
  updatedAt?: string
  sha256?: string
}

export type PluginMarketVersion = {
  version: string
  sha256: string
  publishedAt?: string
}

export type PluginMarketDetail = PluginMarketEntry & {
  versions?: PluginMarketVersion[]
  readme?: string
}

export type PluginMarketPage = {
  items: PluginMarketEntry[]
  total?: number
  page: number
  pageSize: number
  hasMore?: boolean
  categories?: Array<{ id: string; name: string }>
}

export const pluginMarketApi = {
  config: () => api.get<{ baseUrl: string; tokenConfigured: boolean }>('/api/plugins/market/config'),
  saveConfig: (baseUrl: string, bearerToken?: string) =>
    api.put<{ baseUrl: string; tokenConfigured: boolean }>('/api/plugins/market/config', { baseUrl, bearerToken }),
  list: (params: { q?: string; category?: string; page?: number; pageSize?: number }) => {
    const query = new URLSearchParams()
    if (params.q?.trim()) query.set('q', params.q.trim())
    if (params.category) query.set('category', params.category)
    if (params.page) query.set('page', String(params.page))
    if (params.pageSize) query.set('pageSize', String(params.pageSize))
    return api.get<PluginMarketPage>(`/api/plugins/market${query.size ? `?${query}` : ''}`, { timeout: 60_000 })
  },
  detail: (id: string) => api.get<PluginMarketDetail>(`/api/plugins/market/detail?id=${encodeURIComponent(id)}`, { timeout: 60_000 }),
  versions: (id: string) => api.get<{ versions: PluginMarketVersion[] }>(`/api/plugins/market/versions?id=${encodeURIComponent(id)}`, { timeout: 60_000 }),
  download: (id: string, version: string) => api.getBlob(`/api/plugins/market/download?id=${encodeURIComponent(id)}&version=${encodeURIComponent(version)}`, { timeout: 300_000 }),
}
