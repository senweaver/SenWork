import { useEffect, useState } from 'react'
import { api } from '../../api/client'
import { useSessionContextStore } from '../../stores/sessionContextStore'
import { useSettingsStore } from '../../stores/settingsStore'
type Connector = {
  name: string
  enabled: boolean
  transport: string
  approval: 'pending' | 'approved' | 'always_allow' | 'denied'
  status: 'connected' | 'connecting' | 'disconnected' | 'error' | 'disabled' | null
  registered: number | null
  tools: number | null
  resources: number | null
}

type Snapshot = { enabled: boolean; selected: string[] | null; servers: Connector[] }

function diagnosis(server: Connector, zh: boolean) {
  if (server.approval === 'denied') return zh ? '已拒绝授权' : 'Access denied'
  if (!server.enabled) return zh ? '全局停用' : 'Disabled globally'
  switch (server.status) {
    case 'connected': return zh ? `已连接 · ${server.tools} 个工具 · ${server.resources} 个资源` : `Connected · ${server.tools} tools · ${server.resources} resources`
    case 'connecting': return zh ? '正在连接' : 'Connecting'
    case 'disconnected': return zh ? '已断开，请在设置中重新连接' : 'Disconnected. Reconnect in settings.'
    case 'error': return zh ? '连接失败，请检查启动命令、地址或凭据' : 'Connection failed. Check the command, address or credentials.'
    case 'disabled': return zh ? '连接已停用' : 'Connection disabled'
    default: return server.registered === null ? (zh ? '尚无连接记录' : 'No connection history') : (zh ? `已注册 ${server.registered} 个工具 · 尚无探测记录` : `${server.registered} tools registered · Not probed yet`)
  }
}

export function SessionConnectors({ sessionId, compact = false }: { sessionId: string | null; compact?: boolean }) {
  const zh = useSettingsStore(s => s.locale).startsWith('zh')
  const draft = useSessionContextStore(s => s.draftConnectors)
  const setDraftConnectors = useSessionContextStore(s => s.setDraftConnectors)
  const path = `/api/sessions/${encodeURIComponent(sessionId ?? 'composer-draft')}/connectors`
  const [data, setData] = useState<Snapshot | null>(null)
  const [busy, setBusy] = useState(true)
  const [error, setError] = useState(false)
  const [revision, setRevision] = useState(0)
  const [query, setQuery] = useState('')
  const replacing = useSessionContextStore(s => !!sessionId && !!s.replacing[sessionId])
  const saving = useSessionContextStore(s => !!sessionId && !!s.connectorSaving[sessionId])
  useEffect(() => {
    let current = true
    setBusy(true)
    setError(false)
    if (saving) return () => { current = false }
    api.get<Snapshot>(path).then(snapshot => {
      if (current) {
        setData(snapshot)
        if (sessionId) {
          useSessionContextStore.getState().setConnectorSelection(sessionId, snapshot.selected)
          if (!useSessionContextStore.getState().connectorSaving[sessionId]) useSessionContextStore.getState().setConnectorSaving(sessionId, false)
        }
      }
    }).catch(() => {
      if (current) setError(true)
    }).finally(() => {
      if (current) setBusy(false)
    })
    return () => { current = false }
  }, [path, revision, saving])

  async function save(servers: string[] | null) {
    if (!sessionId) {
      setDraftConnectors(servers)
      return
    }
    const store = useSessionContextStore.getState()
    if (store.replacing[sessionId] || store.connectorSaving[sessionId]) return
    setBusy(true)
    const saved = await store.saveSessionConnectors(sessionId, servers)
    if (saved) {
      setData((prev) => prev ? { ...prev, selected: saved.selected } : prev)
    } else {
      setError(true)
    }
    setBusy(false)
  }

  const selection = sessionId ? data?.selected ?? null : draft
  const locked = busy || saving || replacing
  const selected = selection ?? data?.servers.filter(s => s.enabled).map(s => s.name) ?? []
  const action = 'rounded-lg px-2 py-1 text-[var(--color-text-accent)] hover:bg-[var(--color-surface-hover)] disabled:opacity-40'
  return <section className="space-y-2 text-xs text-[var(--color-text-primary)]" aria-busy={busy}>
    <div className="flex flex-wrap items-center gap-1">
      <strong className="mr-auto">{zh ? '本会话' : 'This session'}{data && ` · ${selection === null ? (zh ? '跟随全局' : 'Inherited') : (zh ? '自定义' : 'Custom')} · ${zh ? `已选 ${selected.length}` : `${selected.length} selected`}`}</strong>
      <button type="button" className={action} disabled={locked} onClick={() => setRevision(v => v + 1)}>{zh ? '刷新诊断' : 'Refresh'}</button>
      <button type="button" className={action} disabled={locked || error || !data || selection === null} onClick={() => void save(null)}>{zh ? '跟随全局' : 'Use global settings'}</button>
      <button type="button" className={action} disabled={locked || error || !data || selection?.length === 0} onClick={() => void save([])}>{zh ? '全部撤权' : 'Revoke all'}</button>
    </div>
    <p className="text-[var(--color-text-secondary)]">{sessionId ? (zh ? '勾选后立即保存。取消勾选会阻止后续调用，不中断已发出的请求，也不删除全局凭据。' : 'Changes save immediately. Unchecking blocks future calls without interrupting current requests or deleting global credentials.') : (zh ? '选择将在创建会话时生效，不修改全局设置。' : 'Selections apply when the session is created and do not change global settings.')}</p>
    {busy && <p role="status">{zh ? '正在同步连接器…' : 'Syncing connectors…'}</p>}
    {error && <p role="alert" className="text-[var(--color-error)]">{zh ? '同步失败，请刷新诊断确认当前授权。' : 'Sync failed. Refresh to confirm current access.'}</p>}
    {data && !data.enabled && <p>{zh ? 'MCP 全局开关已关闭。' : 'MCP is disabled globally.'}</p>}
    {data?.servers.length === 0 && <p>{zh ? '尚未配置连接器，请在 MCP 设置中添加。' : 'No connectors configured. Add one in MCP settings.'}</p>}
    {compact && !!data?.servers.length && <input type="search" value={query} onChange={e => setQuery(e.target.value)}
      aria-label={zh ? '搜索连接器' : 'Search connectors'} placeholder={zh ? '搜索连接器' : 'Search connectors'}
      className="h-9 w-full border-b border-[var(--color-border)] bg-transparent px-2 text-sm outline-none focus:border-[var(--color-brand)]" />}
    <div className="max-h-[40vh] overflow-y-auto">
      {data?.servers.filter(server => `${server.name} ${server.transport}`.toLowerCase().includes(query.trim().toLowerCase())).map(server => {
        const checked = selected.includes(server.name)
        return <label key={server.name} className="flex items-center gap-3 rounded-lg p-2 hover:bg-[var(--color-surface-hover)]">
          <input type="checkbox" checked={checked} disabled={locked || error || !server.enabled}
            onChange={() => {
              const available = selected.filter(name => data.servers.some(s => s.name === name && s.enabled))
              void save(checked ? available.filter(n => n !== server.name) : [...available, server.name])
            }} />
          <span className="min-w-0 flex-1 break-all">{server.name} · {server.transport}
            <span className="mt-1 block text-[var(--color-text-secondary)]">{diagnosis(server, zh)}</span>
          </span>
          {checked && <span>{zh ? '取消授权' : 'Revoke'}</span>}
        </label>
      })}
    </div>
  </section>
}

