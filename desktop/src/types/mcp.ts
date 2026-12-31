// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

export type McpEditableConfig =
  | {
      type: 'stdio'
      command: string
      args: string[]
      env: Record<string, string>
    }
  | {
      type: 'http' | 'sse'
      url: string
      headers: Record<string, string>
      headersHelper?: string
      oauth?: {
        clientId?: string
        callbackPort?: number
      }
    }
  | {
      type: string
    }

export type McpServerRecord = {
  name: string
  scope: string
  transport: string
  enabled: boolean
  status: 'connected' | 'needs-auth' | 'failed' | 'disabled' | 'checking'
  statusLabel: string
  statusDetail?: string
  configLocation: string
  summary: string
  tools?: string[]
  canEdit: boolean
  canRemove: boolean
  canReconnect: boolean
  canToggle: boolean
  config: McpEditableConfig
  projectPath?: string
}

export type McpUpsertPayload = {
  scope: string
  enabled?: boolean
  config: McpEditableConfig
}

export type McpMarketCategory = {
  key: string
  name: string
  value: string
  total?: number | null
  group?: string
}

export type McpMarketItem = {
  id: string
  name: string
  displayName: string
  description: string
  author: string
  icon: string | null
  iconProxy?: string | null
  labels: string[]
  level: string
  stars: number
  updateTime: string
  serverUrl: string | null
  source: string
  hostable: boolean
  highQuality: boolean
  installName: string
  detailUrl: string
  readme?: string
  config?: McpEditableConfig
  missingFields?: string[]
  requiresConfiguration?: boolean
}

export type McpMarketListResponse = {
  items: McpMarketItem[]
  total: number
  page: number
  pageSize: number
  hasMore: boolean
  categories: McpMarketCategory[]
  source: string
  offline: boolean
}

export type McpMarketInstallResponse = {
  installed: boolean
  alreadyInstalled: boolean
  requiresConfiguration: boolean
  name?: string
  draft?: {
    name: string
    config: McpEditableConfig
  }
  missingFields: string[]
  server?: McpServerRecord
  detail?: McpMarketItem
  source: string
  marketId: string
  error?: string
}
