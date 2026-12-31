// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

const ENV_BASE_URL =
  typeof import.meta !== 'undefined' &&
  typeof import.meta.env?.VITE_DESKTOP_SERVER_URL === 'string' &&
  import.meta.env.VITE_DESKTOP_SERVER_URL.length > 0
    ? import.meta.env.VITE_DESKTOP_SERVER_URL
    : undefined

const DEFAULT_BASE_URL = ENV_BASE_URL || 'http://127.0.0.1:42617'

const ENV_AUTH_TOKEN =
  typeof import.meta !== 'undefined' &&
  typeof import.meta.env?.VITE_DESKTOP_SERVER_TOKEN === 'string' &&
  import.meta.env.VITE_DESKTOP_SERVER_TOKEN.length > 0
    ? import.meta.env.VITE_DESKTOP_SERVER_TOKEN
    : undefined

let baseUrl = DEFAULT_BASE_URL
let authToken: string | undefined = ENV_AUTH_TOKEN

function getErrorMessage(status: number, body: unknown) {
  if (body && typeof body === 'object') {
    const obj = body as Record<string, unknown>
    const code =
      typeof obj.error === 'string' && obj.error.length > 0 ? obj.error : null
    const detail =
      typeof obj.detail === 'string' && obj.detail.length > 0
        ? obj.detail
        : null
    if (code && detail) {
      return `${code}: ${detail}`
    }
    if (typeof obj.message === 'string' && obj.message.length > 0) {
      return obj.message
    }
    if (code) {
      return code
    }
    if (detail) {
      return detail
    }
  }

  if (typeof body === 'string' && body.trim().length > 0) {
    return body
  }

  return `API error ${status}`
}

export function setBaseUrl(url: string) {
  baseUrl = url.replace(/\/$/, '')
}

export function getBaseUrl() {
  return baseUrl
}

export function getDefaultBaseUrl() {
  return DEFAULT_BASE_URL
}

export function setAuthToken(token: string | null | undefined) {
  authToken = token && token.length > 0 ? token : undefined
}

export function getAuthToken() {
  return authToken
}

export function withAuthToken(url: string) {
  if (!authToken) return url
  const sep = url.includes('?') ? '&' : '?'
  return `${url}${sep}token=${encodeURIComponent(authToken)}`
}

export class ApiError extends Error {
  constructor(
    public status: number,
    public body: unknown,
  ) {
    super(getErrorMessage(status, body))
    this.name = 'ApiError'
  }
}

export type RequestOptions = { timeout?: number; signal?: AbortSignal }

async function request<T>(
  method: string,
  path: string,
  body?: unknown,
  options?: RequestOptions,
): Promise<T> {
  const url = `${baseUrl}${path}`
  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
  }
  if (authToken) {
    headers['X-Sen-Gateway-Token'] = authToken
  }

  const controller = new AbortController()
  const timeoutMs = options?.timeout ?? 30_000
  const timeout = setTimeout(() => controller.abort(), timeoutMs)
  const userSignal = options?.signal
  const onUserAbort = () => controller.abort()
  if (userSignal) {
    if (userSignal.aborted) {
      controller.abort()
    } else {
      userSignal.addEventListener('abort', onUserAbort, { once: true })
    }
  }
  try {
    const res = await fetch(url, {
      method,
      headers,
      body: body !== undefined ? JSON.stringify(body) : undefined,
      signal: controller.signal,
    })
    clearTimeout(timeout)

    if (!res.ok) {
      const errorBody = await res.json().catch(() => res.text())
      throw new ApiError(res.status, errorBody)
    }

    if (res.status === 204) return undefined as T
    return res.json() as Promise<T>
  } catch (err) {
    clearTimeout(timeout)
    if (userSignal?.aborted) {
      const aborted = new Error('Request aborted')
      ;(aborted as Error & { name: string }).name = 'AbortError'
      throw aborted
    }
    if (controller.signal.aborted) {
      throw new Error(`Request timed out after ${Math.round(timeoutMs / 1000)}s`)
    }
    throw err
  } finally {
    if (userSignal) {
      userSignal.removeEventListener('abort', onUserAbort)
    }
  }
}

async function rawRequest(
  method: string,
  path: string,
  init: { body?: BodyInit; contentType?: string },
  options?: RequestOptions,
): Promise<Response> {
  const headers: Record<string, string> = {}
  if (init.contentType) headers['Content-Type'] = init.contentType
  if (authToken) headers['X-Sen-Gateway-Token'] = authToken
  const controller = new AbortController()
  const timeoutMs = options?.timeout ?? 300_000
  const timeout = setTimeout(() => controller.abort(), timeoutMs)
  const userSignal = options?.signal
  const onUserAbort = () => controller.abort()
  if (userSignal) {
    if (userSignal.aborted) controller.abort()
    else userSignal.addEventListener('abort', onUserAbort, { once: true })
  }
  try {
    const res = await fetch(`${baseUrl}${path}`, {
      method,
      headers,
      body: init.body,
      signal: controller.signal,
    })
    if (!res.ok) {
      const errorBody = await res.json().catch(() => res.text())
      throw new ApiError(res.status, errorBody)
    }
    return res
  } catch (err) {
    if (userSignal?.aborted) {
      const aborted = new Error('Request aborted')
      ;(aborted as Error & { name: string }).name = 'AbortError'
      throw aborted
    }
    if (controller.signal.aborted) {
      throw new Error(`Request timed out after ${Math.round(timeoutMs / 1000)}s`)
    }
    throw err
  } finally {
    clearTimeout(timeout)
    if (userSignal) userSignal.removeEventListener('abort', onUserAbort)
  }
}

export const api = {
  get: <T>(path: string, options?: RequestOptions) => request<T>('GET', path, undefined, options),
  post: <T>(path: string, body?: unknown, options?: RequestOptions) => request<T>('POST', path, body, options),
  put: <T>(path: string, body?: unknown, options?: RequestOptions) => request<T>('PUT', path, body, options),
  patch: <T>(path: string, body?: unknown, options?: RequestOptions) => request<T>('PATCH', path, body, options),
  delete: <T>(path: string, options?: RequestOptions) => request<T>('DELETE', path, undefined, options),
  upload: async <T>(
    method: 'POST' | 'PUT',
    path: string,
    body: Blob,
    options?: RequestOptions,
  ): Promise<T> => {
    const res = await rawRequest(
      method,
      path,
      { body, contentType: body.type || 'application/octet-stream' },
      options,
    )
    return res.json() as Promise<T>
  },
  getBlob: async (path: string, options?: RequestOptions): Promise<Blob> => {
    const res = await rawRequest('GET', path, {}, options)
    return res.blob()
  },
  postForBlob: async (
    path: string,
    body: unknown,
    options?: RequestOptions,
  ): Promise<{ blob: Blob; fileName: string | null }> => {
    const res = await rawRequest(
      'POST',
      path,
      { body: JSON.stringify(body), contentType: 'application/json' },
      options,
    )
    const disposition = res.headers.get('Content-Disposition') ?? ''
    const encoded = /filename\*=UTF-8''([^;]+)/i.exec(disposition)?.[1]
    const fileName = encoded ? decodeURIComponent(encoded) : null
    return { blob: await res.blob(), fileName }
  },
}
