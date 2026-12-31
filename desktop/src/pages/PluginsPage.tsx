import { useCallback, useEffect, useMemo, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { confirm as ask } from '@tauri-apps/plugin-dialog'
import { Button } from '../components/shared/Button'
import { Input } from '../components/shared/Input'
import { ErrorBanner, EmptyState, PageHeader, SearchInput } from '../components/shared/PageChrome'
import { Modal } from '../components/shared/Modal'
import { pickFiles, pickFolder, pickSavePath } from '../lib/nativeDialogs'
import { useNativePluginStore } from '../stores/nativePluginStore'
import { useSessionContextStore } from '../stores/sessionContextStore'
import { useTabStore } from '../stores/tabStore'
import { fillComposer } from '../lib/composerBus'
import type { NativePlugin, NativePluginCatalog } from '../types/plugin'
import { pluginMarketApi, type PluginMarketEntry } from '../api/pluginMarket'

const archiveFilter = [{ name: 'Plugin package', extensions: ['tgz', 'gz', 'zip'] }]

type BusyState = {
  key: string
  label: string
  detail?: string
}

async function saveDownloadedPluginArchive(blob: Blob, fileName: string): Promise<string | null> {
  const path = await pickSavePath('保存已校验的插件归档', fileName, archiveFilter)
  if (!path) return null
  const { invoke } = await import('@tauri-apps/api/core')
  const bytes = Array.from(new Uint8Array(await blob.arrayBuffer()))
  return invoke<string>('save_plugin_market_archive', { path, bytes })
}

export function PluginsPage() {
  const catalog = useNativePluginStore((state) => state.catalog)
  const loading = useNativePluginStore((state) => state.loading)
  const error = useNativePluginStore((state) => state.error)
  const refresh = useNativePluginStore((state) => state.refresh)
  const [view, setView] = useState<'installed' | 'market' | 'published'>('installed')
  const [query, setQuery] = useState('')
  const [busyState, setBusyState] = useState<BusyState | null>(null)
  const [busyElapsed, setBusyElapsed] = useState(0)
  const busy = busyState !== null
  const [localError, setLocalError] = useState<string | null>(null)
  const [editing, setEditing] = useState<NativePlugin | null>(null)
  const [config, setConfig] = useState('{}')
  const [marketItems, setMarketItems] = useState<PluginMarketEntry[]>([])
  const [marketLoading, setMarketLoading] = useState(false)
  const [marketConfig, setMarketConfig] = useState({ baseUrl: '', tokenConfigured: false })
  const [marketUrlDraft, setMarketUrlDraft] = useState('')
  const [marketTokenDraft, setMarketTokenDraft] = useState('')
  const [marketReady, setMarketReady] = useState(false)

  useEffect(() => { void refresh() }, [refresh])

  useEffect(() => {
    if (!busy) {
      setBusyElapsed(0)
      return
    }
    const started = Date.now()
    setBusyElapsed(0)
    const timer = window.setInterval(() => {
      setBusyElapsed(Math.floor((Date.now() - started) / 1000))
    }, 1000)
    return () => window.clearInterval(timer)
  }, [busy])

  const loadMarket = useCallback(async () => {
    setMarketLoading(true)
    try {
      const config = await pluginMarketApi.config()
      setMarketConfig(config)
      setMarketUrlDraft(config.baseUrl)
      setMarketReady(config.tokenConfigured && !!config.baseUrl)
      if (config.tokenConfigured && config.baseUrl) {
        const page = await pluginMarketApi.list({ q: query, page: 1, pageSize: 30 })
        setMarketItems(page.items ?? [])
      } else {
        setMarketItems([])
      }
    } catch (reason) {
      setLocalError(reason instanceof Error ? reason.message : String(reason))
    } finally {
      setMarketLoading(false)
    }
  }, [query])

  useEffect(() => {
    if (view === 'market') void loadMarket()
  }, [view, loadMarket])

  const saveMarketConfig = async () => {
    setMarketLoading(true)
    setLocalError(null)
    try {
      const saved = await pluginMarketApi.saveConfig(marketUrlDraft, marketTokenDraft || undefined)
      setMarketConfig(saved)
      setMarketTokenDraft('')
      setMarketReady(saved.tokenConfigured && !!saved.baseUrl)
      if (saved.tokenConfigured && saved.baseUrl) {
        const page = await pluginMarketApi.list({ q: query, page: 1, pageSize: 30 })
        setMarketItems(page.items ?? [])
      }
    } catch (reason) {
      setLocalError(reason instanceof Error ? reason.message : String(reason))
    } finally {
      setMarketLoading(false)
    }
  }

  const confirmAndEnable = async (result: NativePluginCatalog, before: Set<string>, statusKey: string) => {
    const target = result.installed.find((item) => !before.has(`${item.name}@${item.integrity}`))
      ?? result.installed[result.installed.length - 1]
    if (!target) return null
    if (target.enabled) return result
    const accepted = await ask(`插件 ${target.name}@${target.version} 已安装。启用后其原生代码将在应用进程中运行，并可能注册工具与界面。是否授权启用？SHA-256：${target.integrity}`, { title: '授权运行原生插件', kind: 'warning' })
    if (!accepted) return result
    setBusyState({ key: statusKey, label: `正在启用 ${target.name}@${target.version}…`, detail: '加载插件运行时并刷新界面入口' })
    const enabled = await invoke<NativePluginCatalog>('bundle_manage', {
      action: 'enable',
      params: { name: target.name, version: target.version, integrity: target.integrity, authorized: true },
    })
    return enabled
  }

  const installMarketPlugin = async (entry: PluginMarketEntry, version = entry.version) => {
    const key = `market:${entry.id}`
    setBusyState({ key, label: `正在从市场下载 ${entry.name}@${version}…`, detail: '由 Rust Gateway 代理请求并校验 SHA-256' })
    setLocalError(null)
    try {
      const archive = await pluginMarketApi.download(entry.id, version)
      const accepted = await ask(`已由 Gateway 校验 SHA-256。继续安装并授权运行 ${entry.name}@${version}？`, { title: '安装在线插件', kind: 'warning' })
      if (!accepted) return
      setBusyState({ key, label: `正在保存已校验的 ${entry.name}@${version} 归档…`, detail: '准备进入本地插件安装流程' })
      const path = await saveDownloadedPluginArchive(archive, `${entry.id}-${version}.tgz`)
      if (!path) return
      const before = new Set((catalog?.installed ?? []).map((item) => `${item.name}@${item.integrity}`))
      setBusyState({ key, label: `正在安装 ${entry.name}@${version}…`, detail: '解包、校验完整性并安装运行依赖，可能需要联网下载' })
      const installed = await invoke<NativePluginCatalog>('bundle_manage', { action: 'install', params: { path } })
      const enabled = await confirmAndEnable(installed, before, key)
      if (enabled) {
        useNativePluginStore.setState({ catalog: enabled, pages: enabled.pages ?? [] })
      }
      setBusyState({ key, label: '正在刷新插件目录…', detail: entry.name })
      await refresh()
      setLocalError(enabled?.installed.some((item) => item.enabled && item.name === entry.id)
        ? '在线插件已安装并启用。'
        : '在线插件已安装；启用未授权，可在“已安装”页授权启用。')
    } catch (reason) {
      setLocalError(reason instanceof Error ? reason.message : String(reason))
    } finally {
      setBusyState(null)
    }
  }

  const run = useCallback(async (action: string, plugin?: NativePlugin, archive = false) => {
    const key = `${action}${archive ? ':archive' : ''}${plugin ? `:${plugin.name}` : ''}`
    const labels: Record<string, string> = {
      install: archive ? '正在解包并校验插件归档…' : '正在读取并校验插件目录…',
      publish: '正在校验并发布插件…',
      export: '正在导出插件包…',
      enable: '正在启用插件…',
      disable: '正在停用插件…',
      uninstall: '正在卸载插件…',
      rollback: '正在回滚插件…',
      configure: '正在保存插件配置…',
      installPublished: '正在从本地市场安装插件…',
    }
    setLocalError(null)
    try {
      const params: Record<string, unknown> = { name: plugin?.name, version: plugin?.version, integrity: plugin?.integrity }
      if (['install', 'publish', 'export'].includes(action)) {
        if (action === 'export') params.path = await pickFolder('选择插件包导出目录')
        else if (archive) params.path = (await pickFiles('选择插件归档', archiveFilter))[0]
        else params.path = await pickFolder(action === 'publish' ? '选择本地发布插件目录' : '选择本地插件目录')
        if (!params.path) return
      }
      if (action === 'enable') {
        const accepted = await ask(`启用 ${plugin?.name}@${plugin?.version}？插件原生代码将在应用进程中运行。SHA-256：${plugin?.integrity}`, { title: '授权运行原生插件', kind: 'warning' })
        if (!accepted) return
        params.authorized = true
      }
      if (action === 'uninstall' || action === 'rollback') {
        const accepted = await ask(`${action === 'uninstall' ? '确定卸载' : '确定回滚'} ${plugin?.name}？`, { title: '确认操作', kind: 'warning' })
        if (!accepted) return
      }
      if (action === 'configure') params.config = JSON.parse(config)
      const before = new Set((catalog?.installed ?? []).map((item) => `${item.name}@${item.integrity}`))
      const installLabel = plugin
        ? `正在安装 ${plugin.name}@${plugin.version}…`
        : labels[action] ?? '正在处理插件操作…'
      setBusyState({
        key,
        label: action === 'install' ? installLabel : `${labels[action] ?? '正在处理插件操作…'}${plugin ? ` ${plugin.name}@${plugin.version}` : ''}`,
        detail: action === 'install' ? '解包、校验完整性并安装运行依赖，可能需要联网下载' : '请稍候，正在执行本地插件管理操作',
      })
      let result = await invoke<NativePluginCatalog>('bundle_manage', { action, params })
      if (action === 'install') {
        const enabled = await confirmAndEnable(result, before, key)
        if (enabled) result = enabled
      }
      setBusyState({ key, label: '正在刷新插件目录…', detail: plugin?.name })
      useNativePluginStore.setState({ catalog: result, pages: result.pages ?? [] })
      await refresh()
      if (action === 'configure') setEditing(null)
    } catch (reason) {
      setLocalError(reason instanceof Error ? reason.message : String(reason))
    } finally {
      setBusyState(null)
    }
  }, [catalog?.installed, config, refresh])

  const installed = catalog?.installed ?? []
  const source = view === 'published' ? catalog?.published ?? [] : installed
  const rows = useMemo(() => {
    const needle = query.trim().toLowerCase()
    return source.filter((entry) => !needle || `${entry.name} ${entry.version} ${entry.description}`.toLowerCase().includes(needle))
  }, [query, source])

  return <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
    <PageHeader icon="extension" title="插件" subtitle="管理本地原生插件、创作扩展，并维护离线插件市场。" actions={<Button onClick={() => void refresh()} loading={loading}>刷新</Button>} />
    <nav className="flex items-center gap-2 border-y border-[var(--color-border)] px-6 py-2">
      {([['installed', '已安装'], ['market', '本地市场'], ['published', '本地发布']] as const).map(([id, label]) => <button key={id} type="button" aria-pressed={view === id} onClick={() => setView(id)} className="rounded-lg px-3 py-2 text-sm aria-pressed:bg-[var(--color-surface-selected)] aria-pressed:font-medium">{label}</button>)}
      <Button className="ml-auto" variant="secondary" loading={busyState?.key === (view === 'published' ? 'publish' : 'install')} onClick={() => void run(view === 'published' ? 'publish' : 'install')}>{view === 'published' ? '发布插件目录' : '安装插件目录'}</Button>
      <Button variant="secondary" loading={busyState?.key === `${view === 'published' ? 'publish' : 'install'}:archive`} onClick={() => void run(view === 'published' ? 'publish' : 'install', undefined, true)}>{view === 'published' ? '发布归档' : '安装归档'}</Button>
      <Button variant="secondary" onClick={() => { useSessionContextStore.getState().setDraft({ scene: 'create', interaction: 'agent', expertId: null }); useTabStore.getState().showHome(); fillComposer('请在当前工作区为我创建一个 SenAgentOS 原生插件。先检查现有插件包规范，生成 package.json、dsh.bundle.patch 和 dsh.bundle.pages 页面声明，再实现自定义 React 页面、运行所需的 Cordis 插件模块和完整本地依赖；列明能力与权限，完成静态检查后再让我从插件中心安装或发布。') }}>助手创作</Button>
    </nav>
    {busyState && (
      <div
        role="status"
        aria-live="polite"
        data-testid="plugin-operation-progress"
        className="mx-6 mt-3 flex flex-wrap items-center gap-2 rounded-xl border border-[var(--color-brand)]/25 bg-[var(--color-primary-fixed)]/60 px-4 py-2.5 text-sm text-[var(--color-text-primary)]"
      >
        <span className="material-symbols-outlined animate-spin text-[18px] text-[var(--color-brand)]" aria-hidden="true">progress_activity</span>
        <div className="min-w-0 flex-1">
          <div className="truncate font-medium">{busyState.label}</div>
          {busyState.detail && <div className="truncate text-xs text-[var(--color-text-tertiary)]">{busyState.detail}</div>}
        </div>
        <span className="shrink-0 text-xs tabular-nums text-[var(--color-text-secondary)]">已用时 {busyElapsed}s</span>
        <div className="basis-full h-1 overflow-hidden rounded-full bg-[var(--color-border)]/60">
          <div className="h-full w-1/2 animate-pulse rounded-full bg-[var(--color-brand)]" />
        </div>
      </div>
    )}
    <div className="flex min-h-0 flex-1 flex-col overflow-auto px-6 py-4">
      <div className="mx-auto w-full max-w-5xl space-y-4">
        {view === 'market' ? (
          <section className="space-y-3 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4">
            <div className="grid gap-3 md:grid-cols-2">
              <Input label="在线市场 HTTPS API 基址" value={marketUrlDraft} onChange={(event) => setMarketUrlDraft(event.target.value)} placeholder="https://plugins.example.com/" />
              <Input label={marketConfig.tokenConfigured ? '更新 Bearer Token（留空保留现有）' : 'Bearer Token'} type="password" value={marketTokenDraft} onChange={(event) => setMarketTokenDraft(event.target.value)} placeholder={marketConfig.tokenConfigured ? '已保存于加密凭据库' : '输入市场访问令牌'} />
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Button loading={marketLoading} onClick={() => void saveMarketConfig()}>保存并连接</Button>
              <Button variant="secondary" loading={marketLoading} onClick={() => void loadMarket()}>刷新市场</Button>
              <span className="text-xs text-[var(--color-text-tertiary)]">Token 由 Rust Gateway 保存到加密凭据库并仅由 Gateway 发往市场。</span>
            </div>
          </section>
        ) : null}
        <SearchInput value={query} onChange={setQuery} placeholder="搜索插件名称" />
        <p className="text-xs text-[var(--color-text-tertiary)]">原生插件未运行在安全沙箱中。安装来源与 SHA-256 完整性可供核验；启用前必须确认并授权执行。</p>
        {(error || localError) && <ErrorBanner message={localError ?? error!} />}
        {view === 'market' ? (
          !marketReady ? <EmptyState icon="storefront" title="配置在线插件市场" hint="填写市场 HTTPS API 基址和 Bearer Token 后即可浏览。" /> : marketLoading ? <div className="py-10 text-center">正在连接在线插件市场…</div> : marketItems.length === 0 ? <EmptyState icon="search_off" title="没有匹配的在线插件" hint="尝试调整搜索词或刷新市场。" /> : <div className="space-y-3">{marketItems.map((entry) => {
            const installedMatch = installed.find((item) => item.name === entry.id)
            const updateAvailable = !!installedMatch && installedMatch.version !== entry.version
            return <article key={entry.id} className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4">
              <div className="flex flex-wrap items-center gap-2"><h2 className="min-w-0 flex-1 break-all font-semibold">{entry.name}</h2><span>v{entry.version}</span>{updateAvailable && <span className="rounded-full bg-[var(--color-warning-container)] px-2 py-1 text-xs">可更新</span>}</div>
              <p className="mt-2 text-sm text-[var(--color-text-secondary)]">{entry.description || '无描述'}</p>
              <div className="mt-2 text-xs text-[var(--color-text-tertiary)]">{entry.author || '未知作者'}{entry.categories?.length ? ` · ${entry.categories.join(' · ')}` : ''}</div>
              <div className="mt-3 flex gap-2"><Button size="sm" loading={busyState?.key === `market:${entry.id}`} disabled={busy && busyState?.key !== `market:${entry.id}`} onClick={() => void installMarketPlugin(entry, entry.version)}>{updateAvailable ? '下载更新版本' : installedMatch ? '重新安装/检查更新' : '下载并安装'}</Button></div>
            </article>
          })}</div>
        ) : loading ? <div className="py-10 text-center">加载插件目录…</div> : rows.length === 0 ? <EmptyState icon="extension_off" title={view === 'published' ? '本地市场尚无发布插件' : '尚无插件'} hint="可导入插件目录或 .tgz 归档，也可通过助手创作模式生成插件。" /> : <div className="space-y-3">{rows.map((plugin) => <article key={`${plugin.name}@${plugin.version}`} className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4">
          <div className="flex flex-wrap items-center gap-2"><h2 className="min-w-0 flex-1 break-all font-semibold">{plugin.name}</h2><span>v{plugin.version}</span>{view !== 'published' && <span className="rounded-full bg-[var(--color-surface-container-high)] px-2 py-1 text-xs">{plugin.enabled ? '已启用' : '已停用'}</span>}</div>
          <p className="mt-2 text-sm text-[var(--color-text-secondary)]">{plugin.description || '无描述'}</p>
          <div className="mt-2 break-all text-[11px] text-[var(--color-text-tertiary)]">SHA-256 · {plugin.integrity}</div>
          {!!plugin.pages?.length && <div className="mt-2 text-xs">菜单页面：{plugin.pages.map((page) => page.title).join('、')}</div>}
          <div className="mt-3 flex flex-wrap gap-2">{view === 'published' ? <><Button size="sm" loading={busyState?.key === `installPublished:${plugin.name}`} disabled={busy || installed.some((item) => item.name === plugin.name && item.integrity === plugin.integrity)} onClick={() => void run('installPublished', plugin)}>从本地市场安装</Button><Button size="sm" variant="secondary" loading={busyState?.key === `export:${plugin.name}`} disabled={busy} onClick={() => void run('export', plugin)}>导出归档</Button></> : <><Button size="sm" loading={busyState?.key === `${plugin.enabled ? 'disable' : 'enable'}:${plugin.name}`} disabled={busy && busyState?.key !== `${plugin.enabled ? 'disable' : 'enable'}:${plugin.name}`} onClick={() => void run(plugin.enabled ? 'disable' : 'enable', plugin)}>{plugin.enabled ? '停用' : '授权并启用'}</Button><Button size="sm" variant="secondary" disabled={busy} onClick={() => { setEditing(plugin); setConfig(JSON.stringify(plugin.config ?? {}, null, 2)) }}>配置</Button>{!!plugin.history?.length && <Button size="sm" variant="secondary" loading={busyState?.key === `rollback:${plugin.name}`} disabled={busy} onClick={() => void run('rollback', plugin)}>回滚至 {plugin.history[plugin.history.length - 1]}</Button>}<Button size="sm" variant="danger" loading={busyState?.key === `uninstall:${plugin.name}`} disabled={busy} onClick={() => void run('uninstall', plugin)}>卸载</Button></>}</div>
        </article>)}</div>}
      </div>
    </div>
    {editing && <Modal open title={`配置 ${editing.name}`} onClose={() => setEditing(null)} footer={<><Button variant="secondary" disabled={busy} onClick={() => setEditing(null)}>取消</Button><Button loading={busyState?.key === `configure:${editing.name}`} onClick={() => void run('configure', editing)}>保存</Button></>}><textarea className="min-h-64 w-full rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] p-3 font-mono text-sm" value={config} onChange={(event) => setConfig(event.target.value)} /></Modal>}
  </div>
}
