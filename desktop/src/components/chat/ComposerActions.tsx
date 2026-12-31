import { createContext, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { useAnchoredDropdown } from '../../hooks/useAnchoredDropdown'
import { useSettingsStore } from '../../stores/settingsStore'
import { useTranslation, type TranslationKey } from '../../i18n'
import { useExpertStore } from '../../stores/expertStore'
import { localized } from '../../api/experts'
import { useSessionContextStore } from '../../stores/sessionContextStore'
import { api } from '../../api/client'
import { SessionConnectors } from './ConnectorPicker'
import { TokenUsageRing } from './TokenUsageRing'
import { ComposerSkills, ComposerSkillImport, type ComposerSkill } from './ComposerSkills'
import type { SceneId } from '../../api/scenes'

const controls = 'button:enabled, input:enabled:not([type="hidden"])'
const widths = { files: 232, mode: 264, expert: 320, skills: 320, connectors: 380, knowledge: 288 }
type Panel = keyof typeof widths
export const ComposerPanel = createContext<{ panel: Panel; close: () => void } | null>(null)

export function ComposerActions({ sessionId, scene, files, children, knowledge, skills, selectedSkills, onToggleSkill, disabled }: {
  sessionId: string | null
  scene: SceneId
  files: ReactNode
  children: ReactNode
  knowledge: ReactNode
  skills: readonly { name: string; description?: string }[]
  selectedSkills: readonly string[]
  onToggleSkill: (name: string) => void
  disabled: boolean
}) {
  const locale = useSettingsStore(s => s.locale)
  const zh = locale.startsWith('zh')
  const t = useTranslation()
  const binding = useSessionContextStore(s => sessionId ? s.contexts[sessionId] : s.draft)
  const expert = useExpertStore(s => s.experts.find(item => item.id === binding?.expertId))
  const connectorSelection = useSessionContextStore(s => sessionId ? s.connectorSelections[sessionId] : s.draftConnectors)
  const [open, setOpen] = useState(false)
  const [panel, setPanel] = useState<Panel | null>(null)
  const [inline, setInline] = useState(false)
  const [query, setQuery] = useState('')
  const [importing, setImporting] = useState(false)
  const [added, setAdded] = useState<ComposerSkill[]>([])
  const { triggerRef, menuRef, style, portalTarget, updatePosition } = useAnchoredDropdown<HTMLButtonElement>(open, () => setOpen(false), { preferUp: true, positionOnly: true })
  const main = useRef<HTMLDivElement>(null)
  const sub = useRef<HTMLDivElement>(null)
  const hover = useRef<number | undefined>(undefined)
  const pendingFocus = useRef('')
  const id = useId()
  const label = zh ? '添加' : 'Add'
  const showExperience = scene !== 'code'
  const rows: [Panel, string, string, string?][] = [
    ['files', 'attach_file', zh ? '添加文件' : 'Add file'],
    ...(showExperience ? [
      ['mode', 'tune', zh ? '模式' : 'Mode', t(`interaction.${binding?.interaction ?? 'agent'}` as TranslationKey)] as [Panel, string, string, string?],
      ['expert', 'person_search', zh ? '专家' : 'Experts', expert ? localized(expert.name, locale) : undefined] as [Panel, string, string, string?],
    ] : []),
    ['skills', 'auto_awesome', zh ? '技能' : 'Skills', selectedSkills.length ? `${selectedSkills.length}` : undefined],
    ['connectors', 'extension', zh ? '连接器' : 'Connectors', connectorSelection === undefined ? undefined : connectorSelection === null ? (zh ? '跟随全局' : 'Inherited') : `${connectorSelection.length}`],
    ['knowledge', 'menu_book', zh ? '知识库' : 'Knowledge bases', binding?.knowledgeBaseIds.length ? `${binding.knowledgeBaseIds.length}` : undefined],
  ]
  const filtered = rows.filter(([, , name]) => name.toLowerCase().includes(query.trim().toLowerCase()))
  const rowFor = (name: string) => main.current?.querySelector<HTMLButtonElement>(`[data-panel="${name}"]`)
  const cancel = () => window.clearTimeout(hover.current)
  const close = () => {
    cancel()
    setOpen(false)
    setPanel(null)
    setQuery('')
    setInline(false)
    pendingFocus.current = ''
    triggerRef.current?.focus({ preventScroll: true })
  }
  const back = () => {
    cancel()
    pendingFocus.current = panel ?? 'search'
    setPanel(null)
    setInline(false)
  }
  const focusSub = () => {
    const menu = sub.current
    if (!menu) return
    const target = menu.querySelector<HTMLElement>('input:not([type="checkbox"]):enabled') ?? menu.querySelector<HTMLElement>('button[aria-pressed="true"]:enabled') ?? menu.querySelector<HTMLElement>(controls)
    ;(target ?? menu).focus({ preventScroll: true })
  }
  const activate = (name: Panel, focus: boolean) => {
    cancel()
    if (focus && panel === name) return focusSub()
    if (sub.current?.contains(document.activeElement)) rowFor(name)?.focus({ preventScroll: true })
    pendingFocus.current = focus ? 'sub' : ''
    setPanel(name)
  }
  useEffect(() => {
    if (!sessionId || !open || panel === 'connectors') return
    let current = true
    const store = useSessionContextStore.getState()
    if (store.connectorSaving[sessionId] || store.replacing[sessionId] || store.connectorSelections[sessionId] !== undefined) return
    api.get<{ selected: string[] | null }>(`/api/sessions/${encodeURIComponent(sessionId)}/connectors`).then(snapshot => {
      if (current && !useSessionContextStore.getState().connectorSaving[sessionId]) store.setConnectorSelection(sessionId, snapshot.selected)
    }).catch(() => {})
    return () => { current = false }
  }, [sessionId, open, panel === 'connectors'])
  useLayoutEffect(() => {
    const root = menuRef.current
    const child = sub.current
    if (!panel || !root || !child || style?.visibility !== 'visible') return
    const position = () => {
      const bounds = root.getBoundingClientRect()
      const row = rowFor(panel)?.getBoundingClientRect()
      const anchor = triggerRef.current?.getBoundingClientRect()
      if (!anchor || (!inline && !row)) return
      const width = widths[panel]
      const mainWidth = Math.min(200, window.innerWidth - 16)
      const mainLeft = inline ? Math.max(8, Math.min(anchor.left, window.innerWidth - mainWidth - 8)) : bounds.left
      const right = window.innerWidth - mainLeft - mainWidth >= width + 12
      const left = mainLeft >= width + 12
      const compact = !right && !left
      if (compact !== inline) {
        if (compact || child.contains(document.activeElement)) pendingFocus.current = 'sub'
        setInline(compact)
        return
      }
      if (compact) return
      child.style.left = `${right ? bounds.right + 4 : bounds.left - width - 4}px`
      child.style.visibility = 'visible'
      child.style.top = `${Math.max(8, Math.min((row?.top ?? bounds.top) - 5, window.innerHeight - child.offsetHeight - 8))}px`
    }
    position()
    const observer = new ResizeObserver(position)
    observer.observe(child)
    observer.observe(root)
    window.addEventListener('resize', position)
    window.addEventListener('scroll', position, true)
    return () => {
      observer.disconnect()
      window.removeEventListener('resize', position)
      window.removeEventListener('scroll', position, true)
    }
  }, [panel, inline, style, menuRef, triggerRef])
  useLayoutEffect(() => {
    if (!open || style?.visibility !== 'visible') return
    updatePosition()
    const target = pendingFocus.current
    if (target === 'sub' && sub.current?.style.visibility === 'hidden') return
    pendingFocus.current = ''
    if (target === 'sub') focusSub()
    else if (target) {
      const items = main.current?.querySelectorAll<HTMLElement>('[data-panel]')
      const item = target === 'last' ? items?.[items.length - 1] : target === 'first' ? items?.[0] : rowFor(target)
      ;(item ?? main.current?.querySelector('input'))?.focus({ preventScroll: true })
    }
  }, [open, style, inline, panel, query, updatePosition])
  useEffect(() => {
    if (!open) return
    const outside = (e: Event) => {
      if (!(e.target instanceof Node) || triggerRef.current?.contains(e.target) || menuRef.current?.contains(e.target) || sub.current?.contains(e.target)) return
      cancel()
      setOpen(false)
      setPanel(null)
      setInline(false)
      setQuery('')
      pendingFocus.current = ''
    }
    document.addEventListener('pointerdown', outside, true)
    document.addEventListener('focusin', outside, true)
    return () => {
      cancel()
      document.removeEventListener('pointerdown', outside, true)
      document.removeEventListener('focusin', outside, true)
    }
  }, [open, menuRef, triggerRef])
  const show = (focus = 'search') => {
    pendingFocus.current = focus
    setOpen(true)
  }
  const navigate = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!(e.target instanceof HTMLElement)) return
    if (e.nativeEvent.isComposing || e.keyCode === 229) { e.stopPropagation(); return }
    const target = e.target
    const key = e.key
    if (importing) return
    if (!open) {
      if (key === 'ArrowDown' || key === 'ArrowUp') {
        e.preventDefault()
        show(key === 'ArrowUp' ? 'last' : 'first')
      }
      return
    }
    e.stopPropagation()
    const nested = sub.current?.contains(target)
    const text = target instanceof HTMLInputElement && target.type !== 'checkbox'
    const items = Array.from((nested ? sub : main).current?.querySelectorAll<HTMLElement>(controls) ?? [])
    const index = items.indexOf(target)
    if (key === 'Escape' || (key === 'ArrowLeft' && !text)) {
      e.preventDefault()
      if (panel) back()
      else close()
    } else if (key === 'Tab') {
      e.preventDefault()
      const next = items[index + (e.shiftKey ? -1 : 1)]
      if (next) next.focus()
      else if (nested) back()
      else if (!e.shiftKey && panel) focusSub()
      else close()
    } else if ((key === 'ArrowRight' && target.dataset.panel) || (key === 'Enter' && text)) {
      e.preventDefault()
      if (!nested) rowFor(target.dataset.panel ?? filtered[0]?.[0] ?? '')?.click()
      else sub.current?.querySelector<HTMLButtonElement>('[data-result]:enabled')?.click()
    } else if (items.length && (key === 'ArrowDown' || key === 'ArrowUp' || (!text && (key === 'Home' || key === 'End')))) {
      e.preventDefault()
      const next = key === 'Home' ? 0 : key === 'End' ? items.length - 1 : (index + items.length + (key === 'ArrowDown' ? 1 : -1)) % items.length
      if (!nested && panel) { cancel(); setPanel(null) }
      items[next]?.focus()
    }
  }
  const current = rows.find(([name]) => name === panel)
  const detail = panel && current && <div key={panel} ref={sub} id={`${id}-detail`} tabIndex={-1} role="dialog" aria-label={current[2]} onPointerEnter={cancel}
    className={`${inline ? '' : 'sw-menu fixed z-[30001] max-h-[calc(100vh-16px)] overflow-y-auto p-1'} text-sm outline-none [&_button:focus-visible]:outline-2 [&_button:focus-visible]:outline-[var(--color-brand)]`}
    style={inline ? undefined : { width: widths[panel], visibility: 'hidden', overscrollBehavior: 'contain' }}>
    {inline && <button type="button" className="sw-menu-item flex h-9 w-full items-center gap-2 px-2" onClick={back}><span className="material-symbols-outlined text-[16px]">arrow_back</span>{zh ? '返回' : 'Back'}</button>}
    {panel === 'files' && <div className="[&_button]:h-9 [&_button]:px-3 [&_button]:text-left" onClick={e => { if (e.target instanceof Element && e.target.closest('button:enabled')) { if (sub.current?.contains(document.activeElement)) close(); else { cancel(); setOpen(false); setPanel(null); setInline(false); setQuery('') } } }}>{files}</div>}
    {panel === 'connectors' && <div className="p-2"><SessionConnectors sessionId={sessionId} compact /></div>}
    {panel === 'skills' && <ComposerSkills skills={[...skills, ...added.filter(item => !skills.some(skill => skill.name === item.name))]} disabled={disabled} selected={selectedSkills} onToggle={onToggleSkill} close={close} onImport={() => { close(); setImporting(true) }} />}
    <ComposerPanel.Provider value={{ panel, close }}>
      {(panel === 'mode' || panel === 'expert') && children}
      {panel === 'knowledge' && knowledge}
    </ComposerPanel.Provider>
  </div>
  return <div className="relative" onKeyDown={navigate}>
    <button ref={triggerRef} type="button" aria-label={open ? (zh ? '关闭添加菜单' : 'Close add menu') : label} aria-haspopup="dialog" aria-controls={open ? id : undefined} aria-expanded={open} className="material-symbols-outlined size-8 rounded-full hover:bg-[var(--color-surface-hover)]" onClick={() => open ? close() : show()}>{open ? 'close' : 'add'}</button>
    {open && style && createPortal(<div ref={menuRef} id={id} role="dialog" aria-label={label} className="sw-menu p-1 text-sm" style={{ ...style, width: inline && panel ? widths[panel] : 200 }}>
      <div ref={main} hidden={inline}>
        <div className="mb-1 flex h-9 items-center gap-2 border-b border-[var(--color-border)] px-2">
          <span aria-hidden className="material-symbols-outlined text-[16px]">search</span>
          <input aria-label={zh ? '搜索菜单' : 'Search menu'} placeholder={zh ? '搜索' : 'Search'} className="min-w-0 flex-1 bg-transparent outline-none" value={query} onChange={e => { cancel(); setPanel(null); setQuery(e.target.value) }} />
        </div>
        {filtered.map(([name, icon, text, count]) => <button key={name} type="button" data-panel={name} aria-haspopup="dialog" aria-controls={panel === name ? `${id}-detail` : undefined} aria-expanded={panel === name}
          className={`sw-menu-item flex h-9 w-full items-center gap-2 px-2.5 text-sm ${panel === name ? 'bg-[var(--color-surface-hover)]' : ''}`}
          onPointerEnter={e => {
            cancel()
            if (e.pointerType !== 'mouse' || panel === name) return
            hover.current = window.setTimeout(() => activate(name, false), panel ? 180 : 100)
          }} onPointerLeave={cancel} onClick={() => activate(name, true)}>
          <span aria-hidden className="material-symbols-outlined text-[16px]">{icon}</span>{text}
          <span className="ml-auto truncate text-xs text-[var(--color-text-secondary)]">{count}</span>
          <span aria-hidden className="material-symbols-outlined text-[16px]">chevron_right</span>
        </button>)}
        {!filtered.length && <div role="status" className="p-2">{zh ? '无匹配项' : 'No matches'}</div>}
        <div className="mt-1 flex h-9 items-center justify-between border-t border-[var(--color-border)] px-2.5 text-xs text-[var(--color-text-secondary)]">
          {zh ? '上下文用量' : 'Context usage'}<TokenUsageRing sessionId={sessionId} size={16} />
        </div>
      </div>
      {inline && detail}
    </div>, portalTarget)}
    {open && !inline && detail && createPortal(detail, portalTarget)}
    {importing && <ComposerSkillImport onInstalled={items => setAdded(current => [...current, ...items.filter(item => !current.some(skill => skill.name === item.name))])} onClose={() => { setImporting(false); show(); setPanel('skills'); pendingFocus.current = 'sub' }} />}
  </div>
}
