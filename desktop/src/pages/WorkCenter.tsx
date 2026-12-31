import { lazy, useEffect, useState } from 'react'
import styles from './WorkspacePage.module.css'
import { useAgentStore } from '../stores/agentStore'
import { usePageFocus } from '../lib/navigation'

const Experts = lazy(() => import('./ExpertsPage').then(m => ({ default: m.ExpertsPage })))
const Skills = lazy(() => import('./SkillsPage').then(m => ({ default: m.SkillsPage })))
const Connectors = lazy(() => import('./McpSettings').then(m => ({ default: m.McpSettings })))
const Assistants = lazy(() => import('./AgentsSettings').then(m => ({ default: m.AgentsSettings })))

function AssistantDirectory() {
  const { allAgents, isLoading, error, fetchAgents } = useAgentStore()
  useEffect(() => { void fetchAgents() }, [fetchAgents])
  return <div className="space-y-3 text-sm">
    <div className="flex items-center justify-between"><strong>可用助理 · {allAgents.filter(a => a.isActive).length}</strong><button className="h-8 rounded-md border border-[var(--color-border)] px-3 text-sm hover:bg-[var(--color-surface-hover)] disabled:opacity-50" disabled={isLoading} onClick={() => fetchAgents()}>刷新</button></div>
    {error ? <p role="alert">{error}</p> : isLoading ? <p>加载中…</p> : !allAgents.length && <p>尚未配置助理</p>}
    {allAgents.map(agent => <details className="rounded-lg border border-[var(--color-border)] px-4 py-3" key={`${agent.source}:${agent.agentType}`}>
      <summary className="cursor-pointer">{agent.agentType} · {agent.isActive ? '可用' : '未激活'}</summary>
      <p className="my-2 whitespace-pre-wrap">{agent.description}</p>
      <p className="text-xs opacity-70">{agent.source} · {agent.modelDisplay || agent.model || '默认模型'}</p>
      {agent.tools && <p className="mt-2 break-words text-xs">工具：{agent.tools.join('、') || '无'}</p>}
    </details>)}
  </div>
}

const sections = {
  assistants: ['我的助理', '助理设置', '专家'],
  resources: ['专家', '技能', '连接器'],
}

export default function WorkCenter({ page }: { page: keyof typeof sections }) {
  const [section, select] = useState(sections[page][0])
  const [sessionId, setSessionId] = useState<string | null>(null)
  const [connectorFocus, setConnectorFocus] = useState(0)
  usePageFocus('resources', (target) => {
    if (page !== 'resources') return
    if (target === 'connectors') {
      setSessionId(null)
      select('连接器')
      setConnectorFocus(0)
      return
    }
    const prefix = target.startsWith('connectors:') ? 'connectors:' : 'session:'
    if (!target.startsWith(prefix)) return
    setSessionId(target.slice(prefix.length))
    if (prefix === 'connectors:') {
      select('连接器')
      setConnectorFocus((n) => n + 1)
    }
  }, page === 'resources')
  return <div className={`${styles.page} flex min-h-0 flex-1 flex-col`}>
    <nav className="flex shrink-0 items-center gap-1 overflow-x-auto border-b border-[var(--color-border)] px-5 py-2 text-sm text-[var(--color-text-secondary)]">
      {sections[page].map(label => <button key={label} aria-pressed={section === label} onClick={() => select(label)}
        className="min-h-8 shrink-0 rounded-md px-3 py-1.5 hover:bg-[var(--color-surface-hover)] aria-pressed:bg-[var(--color-surface-selected)] aria-pressed:font-medium aria-pressed:text-[var(--color-text-primary)]">{label}</button>)}
    </nav>
    {section === '专家' ? <Experts /> : section === '技能' ? <Skills /> :
      section === '连接器' ? <Connectors key={connectorFocus} sessionId={sessionId ?? undefined} expandSessionAccess={connectorFocus > 0} /> :
      <div className="min-h-0 flex-1 overflow-auto px-6 pb-8 pt-3">
        <div className="mx-auto max-w-4xl">
          {section === '我的助理' ? <AssistantDirectory /> : section === '助理设置' ? <Assistants /> : null}
        </div>
      </div>}
  </div>
}
