import { create } from 'zustand'
import * as React from 'react'
import * as tauriCore from '@tauri-apps/api/core'
import { invoke } from '@tauri-apps/api/core'
import * as tauriEvent from '@tauri-apps/api/event'
import * as tauriDialog from '@tauri-apps/plugin-dialog'
import type { NativePlugin } from '../types/plugin'
import { useUIStore } from './uiStore'
import { refreshPluginRoutes } from '../lib/pluginHttpBridge'

type Registration = { id: string; factory: (require: (id: string) => unknown) => unknown }
type PluginPanel = { id: string; order: number; label: string; icon?: React.ComponentType<{ size?: number }> }
type PluginRightTab = {
  id: string
  kind: string
  title: string
  body?: React.ComponentType<Record<string, unknown>>
  titleComponent?: React.ComponentType<Record<string, unknown>>
  inject?: (sessionId?: string) => Record<string, unknown>
  plugin: string
}
type PluginClientState = {
  panels: PluginPanel[]
  activePanel: string | null
  pages: Record<string, React.ComponentType<Record<string, unknown>>>
  rightTabs: Record<string, PluginRightTab>
  activeRightTab: string | null
  loaded: Set<string>
  loadEnabled: (plugins: NativePlugin[]) => Promise<void>
  selectPanel: (id: string | null) => void
  selectRightTab: (id: string | null) => void
}

const pluginDisposers = new Map<string, () => void>()
const primitives: Record<string, unknown> = {
  Button: ({ children, onClick, disabled, variant, size: _size, className, ...props }: Record<string, unknown>) => React.createElement('button', {
    ...props,
    className: `inline-flex h-8 items-center justify-center rounded-lg px-3 text-xs font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${variant === 'primary' ? 'bg-[var(--color-brand)] text-white hover:opacity-90' : 'border border-[var(--color-border)] bg-[var(--color-surface)] text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]'} ${typeof className === 'string' ? className : ''}`,
    disabled: !!disabled,
    onClick: onClick as (() => void) | undefined,
  }, children as React.ReactNode),
  Input: ({ value, onChange, className, ...props }: Record<string, unknown>) => React.createElement('input', {
    ...props,
    className: `h-8 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 text-xs text-[var(--color-text-primary)] outline-none focus:border-[var(--color-border-focus)] ${typeof className === 'string' ? className : ''}`,
    value,
    onChange,
  }),
  Checkbox: ({ checked, onChange, className, ...props }: Record<string, unknown>) => React.createElement('input', { ...props, className, type: 'checkbox', checked, onChange }),
  Pill: ({ children, tone: _tone, className, ...props }: Record<string, unknown>) => React.createElement('span', { ...props, className: `inline-flex items-center rounded-full border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)] ${typeof className === 'string' ? className : ''}` }, children as React.ReactNode),
  Tag: ({ children, tone: _tone, className, ...props }: Record<string, unknown>) => React.createElement('span', { ...props, className: `inline-flex items-center rounded-full border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)] ${typeof className === 'string' ? className : ''}` }, children as React.ReactNode),
  SegmentedTabs: ({ items, value, onChange, label }: Record<string, unknown>) => React.createElement('div', { role: 'tablist', 'aria-label': label, className: 'inline-flex gap-1 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] p-0.5' }, ...(Array.isArray(items) ? items : []).map((item) => {
    const entry = item as { value: string; label: React.ReactNode }
    const active = entry.value === value
    return React.createElement('button', {
      key: entry.value,
      type: 'button',
      role: 'tab',
      'aria-selected': active,
      className: `h-7 rounded-md px-2.5 text-xs transition-colors ${active ? 'bg-[var(--color-surface-selected)] font-medium text-[var(--color-text-primary)]' : 'text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'}`,
      onClick: () => (onChange as (value: string) => void)(entry.value),
    }, entry.label)
  })),
}

function createJsx(type: unknown, props: Record<string, unknown> | null, key?: string) {
  const { children, ...rest } = props ?? {}
  const config = key !== undefined ? { ...rest, key } : rest
  const args = Array.isArray(children) ? children : children !== undefined ? [children] : []
  return React.createElement(type as React.ElementType, config, ...args)
}

function moduleRequire(id: string): unknown {
  if (id === 'react') return React
  if (id === 'react/jsx-runtime' || id === 'react/jsx-dev-runtime') return { jsx: createJsx, jsxs: createJsx, jsxDEV: createJsx, Fragment: React.Fragment }
  if (id === '@deepseek-ai/dsh-client-ui-primitives/client') return primitives
  if (id === '@tauri-apps/api/core') return tauriCore
  if (id === '@tauri-apps/api/event') return tauriEvent
  if (id === '@tauri-apps/plugin-dialog') return tauriDialog
  throw new Error(`插件模块请求了未提供的宿主模块：${id}`)
}

function resolveLabel(value: unknown, fallback: string): string {
  if (typeof value === 'string' && value.trim()) return value
  if (typeof value === 'function') {
    try {
      const resolved = (value as () => unknown)()
      if (typeof resolved === 'string' && resolved.trim()) return resolved
    } catch {
    }
  }
  if (value && typeof value === 'object') {
    const record = value as Record<string, unknown>
    for (const key of ['zh', 'zh-CN', 'en', 'en-US']) {
      if (typeof record[key] === 'string' && (record[key] as string).trim()) return record[key] as string
    }
    for (const entry of Object.values(record)) {
      if (typeof entry === 'string' && entry.trim()) return entry
    }
  }
  return fallback
}

function startSessionPrompt(options: { prompt?: string; send?: boolean; sessionId?: string }) {
  window.dispatchEvent(new CustomEvent('sen-plugin-start-session', { detail: options }))
}

function effectContext(plugin: NativePlugin) {
  const local = new Set<() => void>()
  const register = (name: string, metadata: Record<string, unknown>, component: React.ComponentType<Record<string, unknown>>) => {
    const id = String(metadata.id ?? metadata.key ?? plugin.name)
    const key = String(metadata.key ?? metadata.id ?? plugin.name)
    let dispose = () => {}
    if (name === 'sidebar.panellist') {
      const label = resolveLabel(metadata.label, id)
      usePluginClientStore.setState((state) => ({
        panels: [...state.panels.filter((item) => item.id !== id), {
          id,
          label,
          order: Number(metadata.order ?? 0),
          icon: component as React.ComponentType<{ size?: number }>,
        }].sort((a, b) => a.order - b.order),
      }))
      dispose = () => usePluginClientStore.setState((state) => ({
        panels: state.panels.filter((item) => item.id !== id),
        activePanel: state.activePanel === id ? null : state.activePanel,
      }))
    } else if (name === 'main') {
      const Mounted = (props: Record<string, unknown>) => {
        const injected = typeof metadata.inject === 'function' ? (metadata.inject as () => Record<string, unknown>)() : {}
        return React.createElement(component, { ...injected, ...props })
      }
      usePluginClientStore.setState((state) => ({ pages: { ...state.pages, [id]: Mounted } }))
      dispose = () => usePluginClientStore.setState((state) => {
        const pages = { ...state.pages }
        delete pages[id]
        return { pages, activePanel: state.activePanel === id ? null : state.activePanel }
      })
    } else if (name === 'sidebar.right.pane.tab') {
      usePluginClientStore.setState((state) => ({
        rightTabs: {
          ...state.rightTabs,
          [key]: {
            id: key,
            kind: state.rightTabs[key]?.kind ?? key,
            title: state.rightTabs[key]?.title ?? key,
            plugin: plugin.name,
            body: component,
            inject: typeof metadata.inject === 'function' ? metadata.inject as (sessionId?: string) => Record<string, unknown> : undefined,
          },
        },
      }))
      dispose = () => usePluginClientStore.setState((state) => {
        const rightTabs = { ...state.rightTabs }
        delete rightTabs[key]
        return { rightTabs, activeRightTab: state.activeRightTab === key ? null : state.activeRightTab }
      })
    } else if (name === 'sidebar.right.pane.tab.title') {
      usePluginClientStore.setState((state) => ({
        rightTabs: {
          ...state.rightTabs,
          [key]: {
            id: key,
            kind: state.rightTabs[key]?.kind ?? key,
            title: state.rightTabs[key]?.title ?? key,
            plugin: plugin.name,
            ...state.rightTabs[key],
            titleComponent: component,
          },
        },
      }))
      dispose = () => usePluginClientStore.setState((state) => {
        const rightTabs = { ...state.rightTabs }
        const current = rightTabs[key]
        if (!current) return state
        rightTabs[key] = { ...current, titleComponent: undefined }
        return { rightTabs }
      })
    }
    local.add(dispose)
    return dispose
  }
  const slots = {
    inject: (_name: string, callback: () => () => void) => {
      try {
        const dispose = callback()
        if (typeof dispose === 'function') local.add(dispose)
        return () => { if (typeof dispose === 'function') dispose() }
      } catch (error) {
        console.error(`[plugin-client] ${plugin.name} slot`, error)
        return () => {}
      }
    },
    register: (metadata: Record<string, unknown>, component: React.ComponentType<Record<string, unknown>>) => register(String(metadata.name), metadata, component),
  }
  const api = {
    slots,
    sidebarRightTabs: {
      register: (definition: Record<string, unknown>) => {
        const id = String(definition.id ?? plugin.name)
        const kind = String(definition.kind ?? id)
        const title = resolveLabel(definition.title, id)
        usePluginClientStore.setState((state) => ({
          rightTabs: { ...state.rightTabs, [id]: { ...state.rightTabs[id], id, kind, title, plugin: plugin.name } },
        }))
        const dispose = () => usePluginClientStore.setState((state) => {
          const rightTabs = { ...state.rightTabs }
          delete rightTabs[id]
          return { rightTabs, activeRightTab: state.activeRightTab === id ? null : state.activeRightTab }
        })
        local.add(dispose)
        return dispose
      },
    },
    sidebarRight: {
      openTab: (kind: string) => {
        const kindValue = typeof kind === 'string' ? kind : String((kind as unknown as Record<string, unknown>)?.kind ?? '')
        const tab = Object.values(usePluginClientStore.getState().rightTabs).find((item) => item.kind === kindValue || item.id === kindValue)
        if (!tab) return
        usePluginClientStore.getState().selectRightTab(tab.id)
        useUIStore.getState().setRightSidebarOpen(true)
      },
      closeTab: () => usePluginClientStore.getState().selectRightTab(null),
      openResource: () => {},
    },
    layout: {
      selectPanel: (id: string) => usePluginClientStore.getState().selectPanel(id),
    },
    uiWorkspace: {
      startSession: async (_workspace: unknown, options: { prompt?: string } = {}) => {
        startSessionPrompt({ prompt: options?.prompt, send: false })
      },
    },
    sessions: {
      scope: (sessionId?: string) => ({
        get: (name: string) => name === 'conversation' ? { send: async (text: string) => startSessionPrompt({ prompt: text, send: true, sessionId }) } : undefined,
      }),
    },
    effect: (run: () => void | (() => void)) => {
      const dispose = run()
      if (typeof dispose === 'function') local.add(dispose)
    },
    inject: () => {},
    get: () => undefined,
    provide: () => {},
    on: () => () => {},
    configForms: {},
  }
  return { api, dispose: () => {
    for (const dispose of [...local].reverse()) {
      try { dispose() } catch (error) { console.error(`[plugin-client] ${plugin.name} dispose`, error) }
    }
  } }
}

export const usePluginClientStore = create<PluginClientState>((set, get) => ({
  panels: [],
  activePanel: null,
  pages: {},
  rightTabs: {},
  activeRightTab: null,
  loaded: new Set(),
  selectPanel: (id) => set({ activePanel: id }),
  selectRightTab: (id) => set({ activeRightTab: id }),
  loadEnabled: async (plugins) => {
    const clientPlugins = plugins.filter((item) => item.enabled && item.client_entry)
    if (clientPlugins.length > 0) await refreshPluginRoutes()
    const activeNames = new Set(clientPlugins.map((item) => item.name))
    for (const name of get().loaded) {
      if (activeNames.has(name)) continue
      pluginDisposers.get(name)?.()
      pluginDisposers.delete(name)
      const next = new Set(get().loaded)
      next.delete(name)
      set({ loaded: next })
    }
    for (const plugin of plugins.filter((item) => item.enabled && item.client_entry)) {
      if (get().loaded.has(plugin.name)) continue
      try {
        const response = await invoke<{ id: string; source: string }>('bundle_client_module', { plugin: plugin.name })
        let captured: Registration | null = null
        const host = window as unknown as Record<string, unknown>
        const previousLoader = host.__ModuleLoader__
        host.__ModuleLoader__ = { load: (registration: Registration) => { captured = registration } }
        const moduleUrl = URL.createObjectURL(new Blob([response.source], { type: 'text/javascript' }))
        try {
          await import(/* @vite-ignore */ moduleUrl)
        } finally {
          URL.revokeObjectURL(moduleUrl)
          if (previousLoader === undefined) delete host.__ModuleLoader__
          else host.__ModuleLoader__ = previousLoader
        }
        const registration = captured as Registration | null
        if (!registration || registration.id !== plugin.name) throw new Error('Client module factory 未注册或 ID 与插件名不一致')
        const raw = registration.factory(moduleRequire)
        const module = (raw && typeof raw === 'object' && 'apply' in (raw as object))
          ? raw as { apply?: (context: unknown) => void }
          : (raw as { default?: { apply?: (context: unknown) => void } })?.default
        if (!module || typeof module.apply !== 'function') throw new Error('Client module 缺少 apply(ctx)')
        const context = effectContext(plugin)
        module.apply(context.api as never)
        pluginDisposers.set(plugin.name, context.dispose)
        const next = new Set(get().loaded)
        next.add(plugin.name)
        set({ loaded: next })
      } catch (error) {
        console.error(`[plugin-client] ${plugin.name}`, error)
      }
    }
  },
}))
