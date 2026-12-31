// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useContext, useEffect, useLayoutEffect, useMemo, useState, type KeyboardEvent, type RefObject } from 'react'
import { ComposerPanel } from './ComposerActions'
import { createPortal } from 'react-dom'
import { useTranslation, type TranslationKey } from '../../i18n'
import { useAnchoredDropdown } from '../../hooks/useAnchoredDropdown'
import { localized } from '../../api/experts'
import type { InteractionId, SceneId, SessionContextBinding } from '../../api/scenes'
import { EMPTY_BINDING } from '../../api/scenes'
import { bindingOf, useSessionContextStore } from '../../stores/sessionContextStore'
import { useExpertStore } from '../../stores/expertStore'
import { useKnowledgeBaseStore } from '../../stores/knowledgeBaseStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useTabStore } from '../../stores/tabStore'
import { useUIStore } from '../../stores/uiStore'
import { ExpertAvatar } from '../experts/ExpertAvatar'

const INTERACTIONS: Array<{ id: InteractionId; icon: string }> = [
  { id: 'agent', icon: 'bolt' },
  { id: 'plan', icon: 'checklist' },
  { id: 'ask', icon: 'chat' },
  { id: 'quick', icon: 'speed' },
  { id: 'expert', icon: 'person_celebrate' },
]

const PILL =
  'flex max-w-[200px] items-center gap-1 rounded-full bg-[var(--color-surface-container-low)] px-2.5 py-0.5 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)] disabled:cursor-not-allowed disabled:opacity-50'
const PILL_ACTIVE =
  'flex max-w-[200px] items-center gap-1 rounded-full bg-[var(--color-primary-fixed)] px-2.5 py-0.5 text-xs font-semibold text-[var(--color-brand)] transition-colors hover:brightness-95 disabled:cursor-not-allowed disabled:opacity-50'
const MENU =
  'sw-menu [&_button:focus-visible]:outline-2 [&_button:focus-visible]:outline-[var(--color-brand)]'

function usePickerNavigation(open: boolean, visible: boolean, menu: RefObject<HTMLDivElement | null>, trigger: RefObject<HTMLButtonElement | null>, close: () => void) {
  useLayoutEffect(() => {
    if (!open || !visible) return
    const root = menu.current
    const target = root?.querySelector<HTMLElement>('input:not(:disabled)') ?? root?.querySelector<HTMLElement>('button[aria-pressed="true"]:not(:disabled)') ?? root?.querySelector<HTMLElement>('button:not(:disabled)')
    target?.focus({ preventScroll: true })
  }, [open, visible, menu])
  return (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return
    const target = event.target
    if (target instanceof HTMLInputElement && !['ArrowUp', 'ArrowDown', 'Tab', 'Escape'].includes(event.key)) return
    const items = Array.from(menu.current?.querySelectorAll<HTMLElement>('input, button:not(:disabled)') ?? [])
    const index = items.indexOf(target as HTMLElement)
    if (event.key === 'Escape' || event.key === 'ArrowLeft' || (event.key === 'Tab' && (event.shiftKey ? index <= 0 : index === items.length - 1))) {
      event.preventDefault()
      event.stopPropagation()
      trigger.current?.focus()
      close()
      return
    }
    if (!items.length || !['Home', 'End', 'ArrowDown', 'ArrowUp'].includes(event.key)) return
    event.preventDefault()
    event.stopPropagation()
    items[event.key === 'Home' ? 0 : event.key === 'End' ? items.length - 1 : (index + items.length + (event.key === 'ArrowDown' ? 1 : -1)) % items.length]?.focus()
  }
}

type Props = {
  sessionId: string | null
  scene: SceneId
  disabled?: boolean
  section?: 'binding' | 'knowledge'
  onMentionExpert: (name: string, expertId: string) => void
}

function useBinding(sessionId: string | null): [SessionContextBinding, (patch: Partial<SessionContextBinding>) => void] {
  const context = useSessionContextStore((s) => (sessionId ? s.contexts[sessionId] : undefined))
  const draft = useSessionContextStore((s) => s.draft)
  const addToast = useUIStore((s) => s.addToast)
  const binding = sessionId ? (context ? bindingOf(context) : EMPTY_BINDING) : draft
  const apply = (patch: Partial<SessionContextBinding>) => {
    const store = useSessionContextStore.getState()
    if (sessionId && (store.saving[sessionId] || store.replacing[sessionId])) return
    if (!sessionId) {
      store.setDraft(patch)
      return
    }
    void store.update(sessionId, patch).catch((err) => {
      addToast({ type: 'error', message: err instanceof Error ? err.message : String(err) })
    })
  }
  return [binding, apply]
}

export function SessionContextBar({ sessionId, scene, disabled = false, section, onMentionExpert }: Props) {
  const [binding, apply] = useBinding(sessionId)
  const unsettled = useSessionContextStore(s => !!sessionId && !!(!s.contexts[sessionId] || s.loading[sessionId] || s.errors[sessionId] || s.saving[sessionId] || s.replacing[sessionId]))
  const showInteraction = scene === 'work' || scene === 'create'
  const locked = disabled || unsettled
  const cascade = useContext(ComposerPanel)
  return (
    <div className={cascade ? '[&_button]:text-sm [&_input]:text-sm [&_.material-symbols-outlined]:text-[16px]' : 'contents'}>
      {section !== 'knowledge' && showInteraction && (!cascade || cascade.panel === 'mode') && (
        <InteractionPicker
          value={binding.interaction ?? 'agent'}
          hasExpert={!!binding.expertId}
          disabled={locked}
          onChange={(interaction) => apply({ interaction })}
        />
      )}
      {section !== 'knowledge' && (!cascade || cascade.panel === 'expert') && <ExpertPicker
        scene={scene}
        value={binding.expertId}
        disabled={locked}
        onChange={(expertId) => {
          const patch: Partial<SessionContextBinding> = { expertId }
          if (!expertId && binding.interaction === 'expert') patch.interaction = 'agent'
          if (expertId && showInteraction && binding.interaction !== 'expert') patch.interaction = 'expert'
          apply(patch)
        }}
        onMention={onMentionExpert}
      />}
      {section !== 'binding' && (!cascade || cascade.panel === 'knowledge') && <KnowledgePicker
        value={binding.knowledgeBaseIds}
        disabled={locked}
        onChange={(knowledgeBaseIds) => apply({ knowledgeBaseIds })}
      />}
    </div>
  )
}

function InteractionPicker({
  value,
  hasExpert,
  disabled,
  onChange,
}: {
  value: InteractionId
  hasExpert: boolean
  disabled: boolean
  onChange: (value: InteractionId) => void
}) {
  const t = useTranslation()
  const cascade = useContext(ComposerPanel)
  const [standalone, setStandalone] = useState(false)
  const open = !!cascade || standalone
  const setOpen = (next: boolean | ((v: boolean) => boolean)) => {
    if (cascade && next === false) cascade.close()
    else setStandalone(next)
  }
  const { triggerRef, menuRef, style, portalTarget } = useAnchoredDropdown<HTMLButtonElement>(
    standalone,
    () => setStandalone(false),
    { estimatedHeight: 260, preferUp: true },
  )
  const navigate = usePickerNavigation(standalone, style?.visibility === 'visible', menuRef, triggerRef, () => setOpen(false))
  const current = INTERACTIONS.find((item) => item.id === value) ?? INTERACTIONS[0]!
  const content = <>
          {INTERACTIONS.map((item) => {
            const unavailable = item.id === 'expert' && !hasExpert
            const active = item.id === value
            return <button key={item.id} type="button" aria-pressed={active} disabled={unavailable || disabled}
              title={unavailable ? t('interaction.expertNeedsExpert') : t(`interaction.${item.id}.desc` as TranslationKey)}
              onClick={() => {
                triggerRef.current?.focus()
                onChange(item.id)
                setOpen(false)
              }} className={`sw-menu-item flex h-9 w-full items-center gap-2 px-2.5 text-left ${active ? 'bg-[var(--color-surface-hover)]' : ''}`}>
              <span className="material-symbols-outlined text-[16px]">{item.icon}</span>
              {t(`interaction.${item.id}` as TranslationKey)}
              {active && <span className="material-symbols-outlined ml-auto text-[16px]">check</span>}
            </button>
          })}
        </>
  return (
    <div className="relative">
      {!cascade && <button
        ref={triggerRef}
        aria-expanded={open}
        aria-haspopup="dialog"
        type="button"
        disabled={disabled}
        onClick={() => setOpen((v) => !v)}
        className={value === 'agent' ? PILL : PILL_ACTIVE}
        title={t('interaction.label')}
      >
        <span className="material-symbols-outlined text-[14px]">{current.icon}</span>
        <span className="truncate">{t('interaction.label')}: {t(`interaction.${current.id}` as TranslationKey)}</span>
        <span className="material-symbols-outlined text-[12px]">expand_more</span>
      </button>}
      {cascade ? content : open && style && createPortal(
        <div ref={menuRef} role="dialog" onKeyDown={navigate} data-composer-context-menu className={`${MENU} w-[260px] p-1.5`} style={style}>
          {INTERACTIONS.map((item) => {
            const unavailable = item.id === 'expert' && !hasExpert
            const active = item.id === value
            return (
              <button
                key={item.id}
                type="button"
                aria-pressed={active}
                    disabled={unavailable || disabled}
                onClick={() => {
                  triggerRef.current?.focus()
                  onChange(item.id)
                  setOpen(false)
                }}
                className={`flex w-full items-start gap-2 rounded-lg px-2.5 py-2 text-left transition-colors disabled:cursor-not-allowed disabled:opacity-45 ${
                  active ? 'bg-[var(--color-primary-fixed)]' : 'hover:bg-[var(--color-surface-hover)]'
                }`}
              >
                <span className={`material-symbols-outlined mt-0.5 text-[16px] ${active ? 'text-[var(--color-brand)]' : 'text-[var(--color-text-tertiary)]'}`}>
                  {item.icon}
                </span>
                <span className="min-w-0 flex-1">
                  <span className="block text-xs font-semibold text-[var(--color-text-primary)]">
                    {t(`interaction.${item.id}` as TranslationKey)}
                  </span>
                  <span className="mt-0.5 block text-[11px] leading-snug text-[var(--color-text-tertiary)]">
                    {unavailable ? t('interaction.expertNeedsExpert') : t(`interaction.${item.id}.desc` as TranslationKey)}
                  </span>
                </span>
              </button>
            )
          })}
        </div>, portalTarget)}
    </div>
  )
}

function ExpertPicker({
  scene,
  value,
  disabled,
  onChange,
  onMention,
}: {
  scene: SceneId
  value: string | null
  disabled: boolean
  onChange: (expertId: string | null) => void
  onMention: (name: string, expertId: string) => void
}) {
  const t = useTranslation()
  const locale = useSettingsStore((s) => s.locale)
  const experts = useExpertStore((s) => s.experts)
  const fetchExperts = useExpertStore((s) => s.fetch)
  const cascade = useContext(ComposerPanel)
  const [standalone, setStandalone] = useState(false)
  const open = !!cascade || standalone
  const setOpen = (next: boolean | ((v: boolean) => boolean)) => {
    if (cascade && next === false) cascade.close()
    else setStandalone(next)
  }
  const [query, setQuery] = useState('')
  const { triggerRef, menuRef, style, portalTarget } = useAnchoredDropdown<HTMLButtonElement>(
    standalone,
    () => setStandalone(false),
    { estimatedHeight: 420, preferUp: true, overflow: 'hidden' },
  )

  useEffect(() => {
    void fetchExperts()
  }, [fetchExperts])

  useEffect(() => {
    if (!open) setQuery('')
  }, [open])

  const navigate = usePickerNavigation(standalone, style?.visibility === 'visible', menuRef, triggerRef, () => setOpen(false))
  const renderPanel = (content: React.ReactNode) => cascade ? content : open && style && createPortal(
    <div ref={menuRef} role="dialog" onKeyDown={navigate} data-composer-context-menu className={`${MENU} flex w-[320px] flex-col`} style={style}>{content}</div>, portalTarget)
  const current = experts.find((expert) => expert.id === value) ?? null
  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase()
    const matches = experts.filter((expert) => {
      if (!q) return true
      return [expert.name.zh, expert.name.en, expert.profession.zh, expert.profession.en, expert.id]
        .some((text) => text?.toLowerCase().includes(q))
    })
    return [...matches].sort((a, b) => {
      const sa = a.scenes.includes(scene) ? 0 : 1
      const sb = b.scenes.includes(scene) ? 0 : 1
      return sa - sb
    })
  }, [experts, query, scene])

  return (
    <div className="relative">
      {!cascade && <button
        ref={triggerRef}
        aria-expanded={open}
        aria-haspopup="dialog"
        type="button"
        disabled={disabled}
        onClick={() => setOpen((v) => !v)}
        className={value ? PILL_ACTIVE : PILL}
        title={t('composer.expert.title')}
      >
        {current ? (
          <ExpertAvatar expert={current} size={16} rounded="rounded-full" />
        ) : (
          <span className="material-symbols-outlined text-[14px]">person_search</span>
        )}
        <span className="truncate">{current ? localized(current.name, locale) : value ?? t('composer.expert.label')}</span>
        <span className="material-symbols-outlined text-[12px]">expand_more</span>
      </button>}
      {renderPanel(<div className="flex min-h-0 flex-col">
          <div className="border-b border-[var(--color-border)] p-2">
            <input
              autoFocus={!cascade}
              aria-label={t('composer.expert.search')}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t('composer.expert.search')}
              className="h-7 w-full rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] px-2 text-xs text-[var(--color-text-primary)] outline-none focus:border-[var(--color-border-focus)]"
            />
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto p-1.5" style={{ maxHeight: 300 }}>
            {value && (
              <button
                type="button"
                onClick={() => {
                  triggerRef.current?.focus()
                  onChange(null)
                  setOpen(false)
                }}
                className="mb-1 flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
              >
                <span className="material-symbols-outlined text-[16px]">person_off</span>
                {t('composer.expert.clear')}
              </button>
            )}
            {filtered.length === 0 ? (
              <div className="px-3 py-6 text-center text-xs text-[var(--color-text-tertiary)]">
                {t('composer.expert.empty')}
              </div>
            ) : (
              filtered.map((expert) => {
                const active = expert.id === value
                const name = localized(expert.name, locale)
                return (
                  <div
                    key={expert.id}
                    className={`group flex items-center gap-2 rounded-lg px-2 py-1.5 ${
                      active ? 'bg-[var(--color-primary-fixed)]' : 'hover:bg-[var(--color-surface-hover)]'
                    }`}
                  >
                    <button
                      type="button"
                      disabled={disabled}
                      data-result
                      aria-pressed={active}
                      onClick={() => {
                        triggerRef.current?.focus()
                        onChange(expert.id)
                        setOpen(false)
                      }}
                      className="flex min-w-0 flex-1 items-center gap-2 text-left"
                    >
                      <ExpertAvatar expert={expert} size={28} rounded="rounded-lg" />
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-xs font-semibold text-[var(--color-text-primary)]">{name}</span>
                        <span className="block truncate text-[11px] text-[var(--color-text-tertiary)]">
                          {localized(expert.profession, locale) || localized(expert.description, locale)}
                        </span>
                      </span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setOpen(false)
                        onMention(name, expert.id)
                      }}
                      title={t('composer.expert.mention')}
                      aria-label={t('composer.expert.mention')}
                      className="flex h-6 w-6 flex-shrink-0 items-center justify-center rounded-md text-[var(--color-text-tertiary)] opacity-0 transition-opacity hover:bg-[var(--color-surface-container-high)] hover:text-[var(--color-text-primary)] group-hover:opacity-100 focus-visible:opacity-100"
                    >
                      <span className="material-symbols-outlined text-[15px]">alternate_email</span>
                    </button>
                  </div>
                )
              })
            )}
          </div>
          <div className="border-t border-[var(--color-border)] p-1.5">
            <button
              type="button"
              onClick={() => {
                setOpen(false)
                useTabStore.getState().openPage('experts', t('nav.experts'))
              }}
              className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
            >
              <span className="material-symbols-outlined text-[16px]">storefront</span>
              {t('composer.expert.browse')}
            </button>
          </div>
        </div>)}
    </div>
  )
}

function KnowledgePicker({
  value,
  disabled,
  onChange,
}: {
  value: string[]
  disabled: boolean
  onChange: (ids: string[]) => void
}) {
  const t = useTranslation()
  const bases = useKnowledgeBaseStore((s) => s.bases)
  const fetchBases = useKnowledgeBaseStore((s) => s.fetch)
  const cascade = useContext(ComposerPanel)
  const [standalone, setStandalone] = useState(false)
  const open = !!cascade || standalone
  const setOpen = (next: boolean | ((v: boolean) => boolean)) => {
    if (cascade && next === false) cascade.close()
    else setStandalone(next)
  }
  const { triggerRef, menuRef, style, portalTarget } = useAnchoredDropdown<HTMLButtonElement>(
    standalone,
    () => setStandalone(false),
    { estimatedHeight: 320, preferUp: true },
  )

  useEffect(() => {
    if (open) void fetchBases(true)
  }, [open, fetchBases])

  useEffect(() => {
    void fetchBases()
  }, [fetchBases])

  const navigate = usePickerNavigation(standalone, style?.visibility === 'visible', menuRef, triggerRef, () => setOpen(false))
  useEffect(() => {
    if (!open || disabled) return
    if (document.activeElement === document.body) menuRef.current?.querySelector<HTMLElement>('button[aria-pressed="true"]:not(:disabled), button:not(:disabled)')?.focus()
  }, [disabled, open, menuRef])
  const renderPanel = (content: React.ReactNode) => cascade ? content : open && style && createPortal(
    <div ref={menuRef} role="dialog" onKeyDown={navigate} data-composer-context-menu className={`${MENU} w-[280px] p-1.5`} style={style}>{content}</div>, portalTarget)
  const mounted = value
  const toggle = (id: string) => {
    onChange(value.includes(id) ? value.filter((x) => x !== id) : [...value, id])
  }

  return (
    <div className="relative">
      {!cascade && <button
        ref={triggerRef}
        aria-expanded={open}
        aria-haspopup="dialog"
        type="button"
        disabled={disabled}
        onClick={() => setOpen((v) => !v)}
        className={mounted.length > 0 ? PILL_ACTIVE : PILL}
        title={t('composer.knowledge.title')}
      >
        <span className="material-symbols-outlined text-[14px]">menu_book</span>
        <span className="truncate">
          {mounted.length > 0
            ? t('composer.knowledge.count', { count: mounted.length })
            : t('composer.knowledge.label')}
        </span>
        <span className="material-symbols-outlined text-[12px]">expand_more</span>
      </button>}
      {renderPanel(<div>
          <div className="px-2 pb-1 pt-0.5 text-[10px] font-bold uppercase tracking-widest text-[var(--color-outline)]">
            {t('composer.knowledge.title')}
          </div>
          {bases.length === 0 ? (
            <div className="px-3 py-5 text-center text-xs text-[var(--color-text-tertiary)]">
              {t('composer.knowledge.empty')}
            </div>
          ) : (
            <div className="max-h-[220px] overflow-y-auto">
              {bases.map((base) => {
                const on = value.includes(base.id)
                return (
                  <button
                    key={base.id}
                    type="button"
                    aria-pressed={on}
                    disabled={disabled}
                    onClick={() => toggle(base.id)}
                    className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left hover:bg-[var(--color-surface-hover)]"
                  >
                    <span className={`material-symbols-outlined text-[16px] ${on ? 'text-[var(--color-brand)]' : 'text-[var(--color-text-tertiary)]'}`}>
                      {on ? 'check_box' : 'check_box_outline_blank'}
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-xs font-medium text-[var(--color-text-primary)]">{base.name}</span>
                      <span className="block text-[10px] text-[var(--color-text-tertiary)]">
                        {t('knowledge.docCount', { count: base.documentCount })}
                      </span>
                    </span>
                  </button>
                )
              })}
            </div>
          )}
          <div className="mt-1 border-t border-[var(--color-border)] pt-1">
            <button
              type="button"
              onClick={() => {
                setOpen(false)
                useTabStore.getState().openPage('knowledge', t('nav.knowledge'))
              }}
              className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
            >
              <span className="material-symbols-outlined text-[16px]">settings</span>
              {t('composer.knowledge.manage')}
            </button>
          </div>
        </div>)}
    </div>
  )
}
