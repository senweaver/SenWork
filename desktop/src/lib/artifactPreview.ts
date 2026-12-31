// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useState, useSyncExternalStore } from 'react'
import { getBaseUrl } from '../api/client'
import { workspaceFilesApi } from '../api/workspaceFiles'

export type PreviewHandle = {
  root: string
  scope: string
  previewBase: string
}

export type PreviewHandleStatus = 'loading' | 'ready' | 'failed'

export type PreviewHandleState = {
  handle: PreviewHandle | null
  status: PreviewHandleStatus
}

function normalizeRel(relPath: string): string {
  return relPath.replace(/\\/g, '/').replace(/^\/+/, '')
}

export function artifactScope(relPath: string): string {
  const rel = normalizeRel(relPath)
  const idx = rel.lastIndexOf('/')
  return idx === -1 ? '' : rel.slice(0, idx)
}

const handleCache = new Map<string, Promise<PreviewHandle | null>>()
const epochListeners = new Set<() => void>()
let handleEpoch = 0

function subscribeEpoch(listener: () => void): () => void {
  epochListeners.add(listener)
  return () => {
    epochListeners.delete(listener)
  }
}

function readEpoch(): number {
  return handleEpoch
}

export function resolvePreviewHandle(root: string, scope: string): Promise<PreviewHandle | null> {
  if (!root) return Promise.resolve(null)
  const key = `${root}\n${scope}`
  let pending = handleCache.get(key)
  if (!pending) {
    pending = workspaceFilesApi
      .previewHandle({ root, scope })
      .then((res): PreviewHandle | null =>
        res.previewBase ? { root, scope: res.scope ?? scope, previewBase: res.previewBase } : null,
      )
      .catch(() => null)
      .then((handle) => {
        if (!handle && handleCache.get(key) === pending) handleCache.delete(key)
        return handle
      })
    handleCache.set(key, pending)
  }
  return pending
}

export function invalidatePreviewHandles(): void {
  handleCache.clear()
  handleEpoch += 1
  for (const listener of Array.from(epochListeners)) listener()
}

export function previewUrlFor(
  handle: PreviewHandle,
  relPath: string,
  version?: number,
): string | null {
  const rel = normalizeRel(relPath)
  let inner: string
  if (!handle.scope) {
    inner = rel
  } else if (rel === handle.scope) {
    inner = ''
  } else if (rel.startsWith(`${handle.scope}/`)) {
    inner = rel.slice(handle.scope.length + 1)
  } else {
    return null
  }
  const encoded = inner
    .split('/')
    .filter(Boolean)
    .map((segment) => encodeURIComponent(segment))
    .join('/')
  const trail = encoded && rel.endsWith('/') ? '/' : ''
  const url = `${getBaseUrl()}${handle.previewBase}${encoded}${trail}`
  return version ? `${url}?v=${version}` : url
}

type KeyedHandleState = PreviewHandleState & { key: string }

const LOADING_STATE: PreviewHandleState = { handle: null, status: 'loading' }

export function usePreviewHandleState(root: string, scope: string): PreviewHandleState {
  const epoch = useSyncExternalStore(subscribeEpoch, readEpoch, readEpoch)
  const key = `${root}\n${scope}`
  const [state, setState] = useState<KeyedHandleState>({ key, handle: null, status: 'loading' })
  useEffect(() => {
    if (!root) {
      setState({ key, handle: null, status: 'failed' })
      return
    }
    let cancelled = false
    void resolvePreviewHandle(root, scope).then((next) => {
      if (cancelled) return
      setState((prev) => {
        if (!next) return { key, handle: null, status: 'failed' }
        const unchanged =
          prev.key === key &&
          prev.status === 'ready' &&
          prev.handle !== null &&
          prev.handle.previewBase === next.previewBase &&
          prev.handle.scope === next.scope
        return unchanged ? prev : { key, handle: next, status: 'ready' }
      })
    })
    return () => {
      cancelled = true
    }
  }, [root, scope, key, epoch])
  return state.key === key ? state : LOADING_STATE
}

export function usePreviewHandle(root: string, scope: string): PreviewHandle | null {
  return usePreviewHandleState(root, scope).handle
}

export async function downloadPreviewFile(url: string, fileName: string): Promise<void> {
  const response = await fetch(url)
  if (!response.ok) throw new Error(`Download failed (${response.status})`)
  const blob = await response.blob()
  const objectUrl = URL.createObjectURL(blob)
  const anchor = document.createElement('a')
  anchor.href = objectUrl
  anchor.download = fileName
  document.body.appendChild(anchor)
  anchor.click()
  anchor.remove()
  window.setTimeout(() => URL.revokeObjectURL(objectUrl), 60_000)
}
