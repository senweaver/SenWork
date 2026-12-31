import { useEffect, useState } from 'react'
import * as React from 'react'
import { invoke } from '@tauri-apps/api/core'
import { useNativePluginStore } from '../../stores/nativePluginStore'
export function PluginPageView({ identity }: { identity: { plugin: string; page: string } }) {
  const pages = useNativePluginStore((state) => state.pages)
  const descriptor = pages.find((entry) => entry.plugin === identity.plugin && entry.id === identity.page)
  const [Component, setComponent] = useState<React.ComponentType | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [loading, setLoading] = useState(true)

  useEffect(() => {
    let current = true
    let url: string | null = null
    setLoading(true)
    setError(null)
    setComponent(null)
    if (!descriptor) {
      setError('插件页面不可用，请确认插件仍处于启用状态。')
      setLoading(false)
      return
    }
    void invoke<string>('bundle_page_source', { plugin: identity.plugin, page: identity.page })
      .then(async (source) => {
        const blob = new Blob([source], { type: 'text/javascript' })
        url = URL.createObjectURL(blob)
        const module = await import(/* @vite-ignore */ url) as { default?: React.ComponentType }
        if (!module.default) throw new Error('插件页面入口必须默认导出 React 组件。')
        if (current) setComponent(() => module.default!)
      })
      .catch((reason: unknown) => {
        if (current) setError(reason instanceof Error ? reason.message : String(reason))
      })
      .finally(() => {
        if (current) setLoading(false)
      })
    return () => {
      current = false
      if (url) URL.revokeObjectURL(url)
    }
  }, [descriptor, identity.plugin, identity.page])

  if (loading) return <div className="flex flex-1 items-center justify-center text-sm text-[var(--color-text-secondary)]">正在加载插件页面…</div>
  if (error || !Component) return <div role="alert" className="m-6 rounded-xl border border-[var(--color-error)]/30 p-4 text-sm text-[var(--color-error)]">{error ?? '插件页面加载失败。'}</div>
  return <div className="min-h-0 flex-1 overflow-auto"><Component /></div>
}
