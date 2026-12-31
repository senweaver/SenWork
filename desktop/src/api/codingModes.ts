// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api } from './client'
import type { CodingModeId, CodingModeInfo } from '../types/codingMode'

export type SessionCodingModeResponse = Partial<CodingModeInfo> & {
  mode?: CodingModeId
  auto?: boolean
  sessionMode?: string | null
}

export const codingModesApi = {

  list() {
    return api.get<{ modes: CodingModeInfo[] }>('/api/coding-modes')
  },

  getCurrent() {
    return api.get<CodingModeInfo & { mode: CodingModeId }>('/api/coding-mode')
  },

  getForSession(sessionId: string) {
    const query = new URLSearchParams({ sessionKey: `gw_${sessionId}` }).toString()
    return api.get<SessionCodingModeResponse>(`/api/coding-mode?${query}`)
  },

  setCurrent(mode: CodingModeId, confirmed = false) {
    return api.put<{ ok: true; mode: CodingModeId; permissionMode: string }>(
      '/api/coding-mode',
      { mode, confirmed },
    )
  },
}
