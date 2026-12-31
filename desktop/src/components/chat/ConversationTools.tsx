import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { create } from 'zustand'
import { useChatStore } from '../../stores/chatStore'
import { downloadBlob } from '../../lib/nativeDialogs'
import type { UIMessage } from '../../types/chat'
import { copyTextToClipboard } from './clipboard'
import { parseRefSegments, refsToPlainText } from './composerRefs'
import { sanitizeNarration } from '../../utils/sanitizeNarration'

const empty: UIMessage[] = []
const button = 'inline-flex shrink-0 items-center justify-center rounded-lg px-2 py-1.5 hover:bg-[var(--color-surface-hover)] disabled:opacity-40'
type Target = { sessionId: string; id?: string; query: string; occurrence: number }
export const useConversationTarget = create<{ target: Target | null }>(() => ({ target: null }))

type Props = { sessionId: string; mode: 'search' | 'share'; onClose: () => void }
type TextMessage = Extract<UIMessage, { type: 'user_text' | 'assistant_text' }>

function shareText(content: string) {
  return parseRefSegments(content).map(s => s.type === 'text' ? s.text : s.type === 'cred' ? '[凭据已隐藏]' : '[引用已省略]').join('')
    .replace(/<(think|thinking|reasoning|analysis|system|system-reminder|tool_call|tool_result|tool_use|attachment)\b[^>]*>[\s\S]*?(?:<\/\1\s*>|$)/gi, '')
    .replace(/-----BEGIN [^-]*PRIVATE KEY-----[\s\S]*?(?:-----END [^-]*PRIVATE KEY-----|$)/gi, '[私钥已隐藏]')
    .replace(/!\[[^\]]*\]\([^)]*\)|data:[^\s,]+;base64,[\w+/=]+/gi, '[附件已省略]')
    .replace(/(?:api[-_]?key|access[-_]?key|password|passwd|secret|token|authorization|cookie|private[-_]?key|密码|密钥|令牌)["']?\s*(?:[:=：]|是|为)\s*[^\r\n]*/gi, '[凭据已隐藏]')
    .replace(/(?:bearer|basic)\s+\S+|(?:sk-|gh[pousr]_|github_pat_|xox[baprs]-|AKIA|AIza|eyJ)[\w.\-+/=]{10,}|\w+:\/\/[^\s/]+:[^\s/]+@/gi, '[凭据已隐藏]')
    .trim()
}

export function ConversationTools({ sessionId, mode, onClose }: Props) {
  const messages = useChatStore(s => s.sessions[sessionId]?.messages ?? empty)
  const more = useChatStore(s => s.sessions[sessionId]?.historyHasMore === true)
  const before = useChatStore(s => s.sessions[sessionId]?.historyFirstIndex)
  const loading = useChatStore(s => !!s.sessions[sessionId]?.historyLoadingOlder)
  const loaded = useChatStore(s => !!s.sessions[sessionId]?.historyLoaded)
  const [input, setInput] = useState('')
  const [query, setQuery] = useState('')
  const [failed, setFailed] = useState(false)
  const [selected, setSelected] = useState<{ id: string; occurrence: number } | null>(null)
  const searching = mode === 'search'
  const fetchHistory = !searching || !!query
  useEffect(() => {
    const timer = window.setTimeout(() => { setSelected(null); setQuery(input.trim()) }, 180)
    return () => window.clearTimeout(timer)
  }, [input])
  useLayoutEffect(() => {
    useConversationTarget.setState({ target: { sessionId, query: '', occurrence: 0 } })
    return () => { useConversationTarget.setState({ target: null }) }
  }, [sessionId])
  useEffect(() => {
    if (!fetchHistory || !loaded || !more || loading || failed) return
    const timer = window.setTimeout(async () => {
      const store = useChatStore.getState()
      const current = store.sessions[sessionId]
      if (!current || current.historyFirstIndex !== before || current.historyLoadingOlder) return
      await store.loadOlderHistory(sessionId)
      const next = useChatStore.getState().sessions[sessionId]
      if (next?.historyHasMore && next.historyFirstIndex === before) setFailed(true)
    }, 0)
    return () => window.clearTimeout(timer)
  }, [fetchHistory, loaded, more, loading, failed, sessionId, before])
  const rows = useMemo(() => messages.filter((m): m is TextMessage => m.type === 'user_text' || m.type === 'assistant_text'), [messages])
  const hits = useMemo(() => {
    if (!query || !searching) return []
    const needle = query.toLowerCase()
    return rows.flatMap(m => {
      const display = m.type === 'assistant_text' ? sanitizeNarration(m.content) : refsToPlainText(m.content)
      const text = display.toLowerCase()
      const matches = []
      for (let offset = text.indexOf(needle); offset >= 0; offset = text.indexOf(needle, offset + needle.length)) {
        matches.push({ id: m.id, occurrence: matches.length, offset, text: display })
      }
      return matches
    })
  }, [rows, query, searching])
  const index = selected ? hits.findIndex(h => h.id === selected.id && h.occurrence === selected.occurrence) : -1
  const position = index < 0 ? hits.length - 1 : index
  const hit = hits[position]
  const move = (delta: number) => {
    if (hits.length > 0) setSelected(hits[(position + delta + hits.length) % hits.length] ?? null)
  }
  useLayoutEffect(() => {
    useConversationTarget.setState({ target: { sessionId, id: hit?.id, occurrence: hit?.occurrence ?? 0, query } })
  }, [sessionId, hit?.id, hit?.occurrence, query])
  const status = failed ? <button className={button} onClick={() => setFailed(false)}>历史加载失败，重试</button>
    : !loaded || (more && fetchHistory) ? '正在加载历史…' : null
  if (!searching) return <ShareDialog rows={rows} status={status} onClose={onClose} />
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-1 px-4 pb-2 text-xs" role="search" onKeyDown={e => {
      if (e.nativeEvent.isComposing) return
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); onClose() }
      if (e.key === 'Enter' && e.target instanceof HTMLInputElement) { e.preventDefault(); move(e.shiftKey ? -1 : 1) }
    }}>
      <input id="conversation-find" autoFocus placeholder="搜索当前会话" aria-label="搜索当前会话" value={input} onChange={e => setInput(e.target.value)} className="min-w-24 flex-1 rounded-lg border border-[var(--color-border)] bg-transparent px-3 py-2" />
      <span role="status" className="px-1 tabular-nums">{status} {query && `${position + 1} / ${hits.length}`}</span>
      <button className={button} disabled={!hit} aria-label="上一处" title="上一处 (Shift+Enter)" onClick={() => move(-1)}><span className="material-symbols-outlined">keyboard_arrow_up</span></button>
      <button className={button} disabled={!hit} aria-label="下一处" title="下一处 (Enter)" onClick={() => move(1)}><span className="material-symbols-outlined">keyboard_arrow_down</span></button>
      <button className={button} aria-label="关闭搜索" onClick={onClose}><span className="material-symbols-outlined">close</span></button>
      {hit && <div className="w-full truncate text-[var(--color-text-secondary)]">{hit.text.slice(Math.max(0, hit.offset - 24), hit.offset)}<mark>{hit.text.slice(hit.offset, hit.offset + query.length)}</mark>{hit.text.slice(hit.offset + query.length, hit.offset + query.length + 64)}</div>}
    </div>
  )
}

function ShareDialog({ rows, status, onClose }: { rows: TextMessage[]; status: React.ReactNode; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [selection, setSelection] = useState(new Set<string>())
  const [notice, setNotice] = useState('')
  const choices = useMemo(() => rows.filter(m => !m.superseded && !(m.type === 'user_text' && m.pending)).map(m => ({
    id: m.id, role: m.type === 'user_text' ? '我' : '助手', text: shareText(m.content),
  })).filter(m => m.text), [rows])
  const picked = choices.filter(m => selection.has(m.id))
  const preview = picked.map(m => `## ${m.role}\n\n${m.text}`).join('\n\n')
  useEffect(() => { dialog.current?.showModal() }, [])
  useEffect(() => { setNotice('') }, [preview])
  return createPortal(
    <dialog ref={dialog} aria-label="分享会话" onCancel={onClose} className="m-auto max-h-[calc(100dvh-2rem)] w-[min(92vw,820px)] overflow-y-auto overscroll-contain rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4 text-sm text-[var(--color-text-primary)] backdrop:bg-black/30 sm:p-5">
      <div className="flex items-center justify-between"><h2 className="font-semibold">分享会话</h2><button className={button} onClick={onClose}>关闭</button></div>
      <p className="my-2 text-xs text-[var(--color-text-secondary)]">仅分享所选对话正文，不含附件、引用文件、推理和工具日志。已遮盖常见凭据，请核对预览中的敏感信息。</p>
      <div className="flex flex-wrap items-center gap-2 text-xs"><button className={button} onClick={() => setSelection(new Set(choices.map(m => m.id)))}>全选已加载</button><button className={button} onClick={() => setSelection(new Set())}>清空</button>{status}</div>
      <div className="my-3 grid h-[50vh] min-h-0 grid-rows-2 gap-3 sm:grid-cols-2 sm:grid-rows-1">
        <div className="overflow-y-auto rounded-xl border border-[var(--color-border)] p-2">
          {!choices.length && !status && '没有可分享的消息'}
          {choices.map(m => <label key={m.id} className="flex cursor-pointer items-start gap-2 rounded-lg p-2 hover:bg-[var(--color-surface-hover)]">
            <input className="mt-1" type="checkbox" checked={selection.has(m.id)} onChange={() => setSelection(prev => {
              const next = new Set(prev)
              if (next.has(m.id)) next.delete(m.id)
              else next.add(m.id)
              return next
            })} />
            <span className="line-clamp-3 break-all text-xs leading-5"><b>{m.role}：</b>{m.text}</span>
          </label>)}
        </div>
        <pre aria-label="分享预览" tabIndex={0} className="min-h-0 min-w-0 overflow-auto whitespace-pre-wrap rounded-xl bg-[var(--color-surface-container-low)] p-3 font-sans text-xs leading-5 [overflow-wrap:anywhere]">{preview || '选择消息以预览分享内容'}</pre>
      </div>
      <div className="flex flex-wrap items-center justify-end gap-2 text-xs"><span className="mr-auto" role="status">已选 {picked.length} 条　{notice}</span>
        <button className={button} disabled={!preview} onClick={async () => setNotice(await copyTextToClipboard(preview) ? '已复制' : '复制失败，请手动复制预览')}>复制</button>
        <button className="rounded-lg bg-[var(--color-brand)] px-3 py-2 text-[var(--color-on-primary)] disabled:opacity-40" disabled={!preview} onClick={() => {
          try { downloadBlob(new Blob([preview], { type: 'text/markdown;charset=utf-8' }), `SenWork-${Date.now()}.md`) }
          catch { setNotice('导出失败，请复制预览') }
        }}>导出 Markdown</button>
      </div>
    </dialog>, document.body,
  )
}
