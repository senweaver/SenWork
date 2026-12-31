import { invoke } from '@tauri-apps/api/core'

type PluginRoute = { kind: 'exact' | 'prefix'; path: string }
type BridgeResponse = { status: number; headers?: Record<string, string>; body?: string }

let routes: PluginRoute[] = []
let installed = false
let routeRefresh: Promise<void> | null = null

function routeMatches(pathname: string): boolean {
  if (routes.some((route) => route.kind === 'exact' && route.path === pathname)) return true
  return routes.some((route) => {
    if (route.kind !== 'prefix') return false
    const prefix = route.path.replace(/\/+$/, '')
    return pathname === prefix || pathname.startsWith(`${prefix}/`)
  })
}

function pathOf(input: RequestInfo | URL): URL | null {
  try {
    const raw = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url
    return new URL(raw, window.location.href)
  } catch {
    return null
  }
}

function sameOrigin(url: URL): boolean {
  return url.origin === window.location.origin
}

export async function refreshPluginRoutes(): Promise<void> {
  installBridge()
  if (routeRefresh) return routeRefresh
  routeRefresh = invoke<{ routes?: PluginRoute[] }>('bundle_http_routes')
    .then((result) => {
      routes = Array.isArray(result?.routes)
        ? result.routes.filter((route) => (route.kind === 'exact' || route.kind === 'prefix') && typeof route.path === 'string' && route.path.startsWith('/'))
        : []
    })
    .catch(() => {
      routes = []
    })
    .finally(() => {
      routeRefresh = null
    })
  return routeRefresh
}

function installBridge(): void {
  if (installed || typeof window === 'undefined') return
  installed = true
  const originalFetch = window.fetch.bind(window)
  window.fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const url = pathOf(input)
    if (!url || !sameOrigin(url) || !routeMatches(url.pathname)) return originalFetch(input, init)
    const method = (init?.method ?? (input instanceof Request ? input.method : 'GET')).toUpperCase()
    let body = ''
    if (typeof init?.body === 'string') body = init.body
    else if (init?.body instanceof URLSearchParams) body = init.body.toString()
    const result = await invoke<BridgeResponse>('bundle_http_request', {
      method,
      path: `${url.pathname}${url.search}`,
      body,
    })
    const headers = new Headers(result.headers ?? {})
    if (!headers.has('content-type')) headers.set('content-type', 'application/json')
    const status = Number.isInteger(result.status) ? result.status : 200
    return new Response(status === 204 || status === 304 ? null : (result.body ?? ''), { status, headers })
  }
  const NativeEventSource = window.EventSource
  class PluginEventSource {
    static CONNECTING = 0
    static OPEN = 1
    static CLOSED = 2
    readonly CONNECTING = 0
    readonly OPEN = 1
    readonly CLOSED = 2
    url: string
    withCredentials: boolean
    readyState = 0
    onopen: ((event: Event) => void) | null = null
    onmessage: ((event: MessageEvent) => void) | null = null
    onerror: ((event: Event) => void) | null = null
    private timer: number | null = null
    private closed = false
    private listeners = new Map<string, Set<(event: Event) => void>>()
    constructor(url: string | URL, options?: EventSourceInit) {
      this.url = String(url)
      this.withCredentials = !!options?.withCredentials
      const parsed = new URL(this.url, window.location.href)
      if (!sameOrigin(parsed) || !routeMatches(parsed.pathname)) {
        return new NativeEventSource(url, options) as unknown as PluginEventSource
      }
      this.withCredentials = false
      void this.poll(`${parsed.pathname}${parsed.search}`)
      this.timer = window.setInterval(() => void this.poll(`${parsed.pathname}${parsed.search}`), 1500)
    }
    private emit(type: string, event: Event): void {
      const handler = type === 'open' ? this.onopen : type === 'message' ? this.onmessage : type === 'error' ? this.onerror : null
      handler?.(event as never)
      for (const listener of this.listeners.get(type) ?? []) listener(event)
    }
    private async poll(path: string): Promise<void> {
      if (this.closed) return
      try {
        const result = await invoke<BridgeResponse>('bundle_http_request', { method: 'GET', path, body: '' })
        if (this.closed) return
        this.readyState = 1
        this.emit('open', new Event('open'))
        const payload = (result.body ?? '')
          .split(/\r?\n/)
          .filter((line) => line.startsWith('data:'))
          .map((line) => line.slice(5).trimStart())
          .join('\n')
        if (payload) this.emit('message', new MessageEvent('message', { data: payload }))
      } catch {
        if (this.closed) return
        this.readyState = 0
        this.emit('error', new Event('error'))
      }
    }
    addEventListener(type: string, listener: (event: Event) => void): void {
      const bucket = this.listeners.get(type) ?? new Set()
      bucket.add(listener)
      this.listeners.set(type, bucket)
    }
    removeEventListener(type: string, listener: (event: Event) => void): void {
      this.listeners.get(type)?.delete(listener)
    }
    dispatchEvent(event: Event): boolean {
      this.emit(event.type, event)
      return true
    }
    close(): void {
      this.closed = true
      this.readyState = 2
      if (this.timer !== null) {
        window.clearInterval(this.timer)
        this.timer = null
      }
      this.listeners.clear()
    }
  }
  window.EventSource = PluginEventSource as unknown as typeof EventSource
}
