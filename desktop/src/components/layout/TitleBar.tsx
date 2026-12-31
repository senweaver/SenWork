// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import {
  forwardRef,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
  type Ref,
} from 'react'
import { createPortal } from 'react-dom'
import { useTranslation, type TranslationKey } from '../../i18n'
import { useUIStore } from '../../stores/uiStore'
import { useUpdateStore } from '../../stores/updateStore'
import { useSceneStore } from '../../stores/sceneStore'
import { useActiveContentScene, useSessionContextStore } from '../../stores/sessionContextStore'
import { useTabStore } from '../../stores/tabStore'
import { useChatStore } from '../../stores/chatStore'
import { useSessionRunStateStore } from '../../stores/sessionRunStateStore'
import type { SceneId } from '../../api/scenes'
import { focusSession } from '../../lib/focusSession'
import { enterMinimalMode } from '../../lib/minimalMode'
import { useComputerUseStore } from '../../stores/computerUseStore'
import { useComputerRecorderStore } from '../../stores/computerRecorderStore'

const isTauri = typeof window !== 'undefined' && ('__TAURI_INTERNALS__' in window || '__TAURI__' in window)
const isMacOSEnv =
  typeof navigator !== 'undefined' &&
  /Mac/i.test(navigator.platform) &&
  !(navigator.userAgent ?? '').includes('Mobile')

const ZOOM_STORAGE_KEY = 'senweaver-ui-zoom-pct'
const ZOOM_MIN = 75
const ZOOM_MAX = 150
const ZOOM_STEP = 12.5

const DOCS_URL = 'https://github.com/senweaver/SenWork/blob/main/README.md'
const GITHUB_REPO_URL = 'https://github.com/senweaver/SenWork'

function readZoomPct(): number {
  try {
    const raw = localStorage.getItem(ZOOM_STORAGE_KEY)
    const n = raw ? parseFloat(raw) : 100
    if (!Number.isFinite(n)) return 100
    return Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, n))
  } catch {
    return 100
  }
}

function applyZoomPct(pct: number): number {
  const clamped = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, pct))
  try {
    localStorage.setItem(ZOOM_STORAGE_KEY, String(clamped))
  } catch {

  }
  document.documentElement.style.fontSize = `${(16 * clamped) / 100}px`
  return clamped
}

export function TitleBar() {
  const t = useTranslation()
  const sidebarOpen = useUIStore((s) => s.sidebarOpen)
  const sidebarLabel = t(sidebarOpen ? 'sidebar.collapse' : 'sidebar.expand')
  const [zoomPct, setZoomPct] = useState<number>(() => readZoomPct())

  type MenuId = 'help'
  const [openMenu, setOpenMenu] = useState<MenuId | null>(null)

  const helpBtnRef = useRef<HTMLButtonElement>(null)

  const helpPanelRef = useRef<HTMLDivElement>(null)

  const showMacTrafficLights = isTauri && isMacOSEnv
  const showWindowsCaption = isTauri && !isMacOSEnv

  const [captionMaximized, setCaptionMaximized] = useState(false)

  useEffect(() => {
    applyZoomPct(readZoomPct())
  }, [])

  useEffect(() => {
    if (!showWindowsCaption) return
    let cancelled = false
    let unlisten: (() => void) | undefined
    void import('@tauri-apps/api/window').then(async ({ getCurrentWindow }) => {
      if (cancelled) return
      const w = getCurrentWindow()
      const sync = async () => {
        if (!cancelled) setCaptionMaximized(await w.isMaximized())
      }
      await sync()
      const fn = await w.onResized(() => {
        void sync()
      })
      if (!cancelled) unlisten = fn
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [showWindowsCaption])

  const closeAll = useCallback(() => setOpenMenu(null), [])

  useEffect(() => {
    if (!openMenu) return
    const onPointerDown = (e: MouseEvent) => {
      const node = e.target as Node
      if (helpPanelRef.current?.contains(node)) return
      if (helpBtnRef.current?.contains(node)) return
      setOpenMenu(null)
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return
      const panel = helpPanelRef.current
      if (!panel) return
      if (event.key === 'Escape' || event.key === 'Tab') {
        if (event.key === 'Escape') event.preventDefault()
        event.stopPropagation()
        helpBtnRef.current?.focus({ preventScroll: true })
        closeAll()
        return
      }
      if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return
      const items = Array.from(panel.querySelectorAll<HTMLButtonElement>('button:not(:disabled)'))
      if (!items.length) return
      event.preventDefault()
      const index = items.indexOf(document.activeElement as HTMLButtonElement)
      const step = event.key === 'ArrowUp' ? -1 : 1
      const next = event.key === 'Home' ? 0 : event.key === 'End' ? items.length - 1 : (index + items.length + step) % items.length
      items[next]?.focus()
    }
    helpPanelRef.current?.querySelector<HTMLButtonElement>('button:enabled')?.focus({ preventScroll: true })
    document.addEventListener('mousedown', onPointerDown)
    document.addEventListener('keydown', onKey, true)
    return () => {
      document.removeEventListener('mousedown', onPointerDown)
      document.removeEventListener('keydown', onKey, true)
    }
  }, [openMenu])

  const toggle = (id: MenuId) => {
    setOpenMenu((prev) => (prev === id ? null : id))
  }

  const checkForUpdatesMenu = () => {
    closeAll()
    void useUpdateStore.getState().checkForUpdates({ silent: false })
  }

  const openExternal = async (url: string) => {
    closeAll()
    try {
      const { open } = await import('@tauri-apps/plugin-shell')
      await open(url)
    } catch {
      window.open(url, '_blank', 'noopener,noreferrer')
    }
  }

  const changeZoom = (next: number) => {
    setZoomPct(applyZoomPct(next))
  }
  const zoomIn = () => changeZoom(readZoomPct() + ZOOM_STEP)
  const zoomOut = () => changeZoom(readZoomPct() - ZOOM_STEP)
  const zoomReset = () => changeZoom(100)
  const zoomLabel = Number.isInteger(zoomPct) ? `${zoomPct}%` : `${zoomPct.toFixed(1)}%`

  return (
    <div
      data-app-titlebar
      className="flex h-[var(--titlebar-height)] w-full shrink-0 select-none border-b border-[var(--color-border)] bg-[var(--color-surface)]"
    >
      {showMacTrafficLights ? (
        <MacTrafficLightsStrip t={t} />
      ) : (
        <div className="w-2 shrink-0" aria-hidden="true" />
      )}

      <div className="flex min-h-0 flex-1 items-center gap-1.5 px-2" data-tauri-drag-region>
        <img src="/app-icon.png" alt="" className="h-4 w-4 shrink-0" draggable={false} data-tauri-drag-region />

        <span className="hidden text-xs font-semibold text-[var(--color-text-primary)] sm:block" data-tauri-drag-region>SenWork</span>
        <button
          type="button"
          aria-label={sidebarLabel}
          title={sidebarLabel}
          aria-expanded={sidebarOpen}
          onClick={() => useUIStore.getState().toggleSidebar()}
          className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
        >
          <span className="material-symbols-outlined text-[17px]" aria-hidden="true">{sidebarOpen ? 'left_panel_close' : 'left_panel_open'}</span>
        </button>
        <MenuTrigger ref={helpBtnRef} label={t('menu.help')} isOpen={openMenu === 'help'} onToggle={() => toggle('help')} />

        <div className="min-w-8 flex-1" data-tauri-drag-region aria-hidden="true" />
      </div>

      <SceneSwitcher t={t} />

      <MinimalModeButton t={t} />

      {showWindowsCaption && <WindowsCaptionButtons isMaximized={captionMaximized} t={t} />}

      <AnchoredDropdown
        anchorRef={helpBtnRef}
        panelRef={helpPanelRef}
        open={openMenu === 'help'}
        repositionKey={zoomPct}
      >
        <MenuRow onClick={() => void openExternal(DOCS_URL)}>{t('menu.help.documentation')}</MenuRow>
        <MenuRow onClick={() => void openExternal(GITHUB_REPO_URL)}>{t('menu.help.github')}</MenuRow>
        <MenuDivider />
        <MenuGroupLabel>{t('menu.help.uiFontSize', { pct: zoomLabel })}</MenuGroupLabel>
        <MenuRow onClick={zoomIn} disabled={zoomPct >= ZOOM_MAX}>
          {t('menu.help.zoomIn')}
        </MenuRow>
        <MenuRow onClick={zoomOut} disabled={zoomPct <= ZOOM_MIN}>
          {t('menu.help.zoomOut')}
        </MenuRow>
        <MenuRow onClick={zoomReset} disabled={zoomPct === 100}>
          {t('menu.help.resetZoom')}
        </MenuRow>
        <MenuDivider />
        <MenuRow onClick={checkForUpdatesMenu}>{t('menu.help.checkForUpdates')}</MenuRow>
      </AnchoredDropdown>
    </div>
  )
}

const MenuTrigger = forwardRef<
  HTMLButtonElement,
  { label: string; isOpen: boolean; onToggle: () => void }
>(function MenuTrigger({ label, isOpen, onToggle }, ref) {
  return (
    <button
      ref={ref}
      type="button"
      data-mac-menu-trigger=""
      aria-expanded={isOpen}
      aria-haspopup="menu"
      onClick={(e) => {
        e.stopPropagation()
        onToggle()
      }}
      className="rounded-[var(--radius-md)] bg-transparent px-1.5 py-0.5 text-[12px] leading-tight text-[var(--color-text-secondary)] shadow-none transition-colors hover:bg-transparent hover:text-[var(--color-text-primary)]"
    >
      {label}
    </button>
  )
})

function AnchoredDropdown({
  anchorRef,
  panelRef,
  open,
  repositionKey,
  children,
}: {
  anchorRef: RefObject<HTMLButtonElement | null>
  panelRef: RefObject<HTMLDivElement | null>
  open: boolean
  repositionKey?: number
  children: ReactNode
}) {
  const [pos, setPos] = useState({ top: 0, left: 0 })

  const updatePos = useCallback(() => {
    const el = anchorRef.current
    if (!el) return
    const r = el.getBoundingClientRect()
    const width = panelRef.current?.offsetWidth ?? 200
    setPos({ top: r.bottom + 4, left: Math.max(8, Math.min(r.left, window.innerWidth - width - 8)) })
  }, [anchorRef, panelRef])

  useLayoutEffect(() => {
    if (!open) return
    updatePos()
  }, [open, updatePos, repositionKey])

  useEffect(() => {
    if (!open) return
    window.addEventListener('scroll', updatePos, true)
    window.addEventListener('resize', updatePos)
    return () => {
      window.removeEventListener('scroll', updatePos, true)
      window.removeEventListener('resize', updatePos)
    }
  }, [open, updatePos])

  if (!open || typeof document === 'undefined') return null

  return createPortal(
    <div
      ref={panelRef as Ref<HTMLDivElement>}
      role="menu"
      data-mac-menu-panel=""
      className="sw-menu fixed z-[230] w-[min(15rem,calc(100vw-16px))] overflow-y-auto p-1 [&_button]:min-h-8 [&_button]:rounded-lg [&_button]:text-sm"
      style={{ top: pos.top, left: pos.left, maxHeight: `calc(100vh - ${pos.top + 8}px)` }}
    >
      {children}
    </div>,
    document.body,
  )
}

function MenuDivider() {
  return <div role="separator" className="my-1 h-px bg-[var(--color-border)]" />
}

function MenuGroupLabel({ children }: { children: ReactNode }) {
  return (
    <div className="px-3 pb-0.5 pt-1 text-[11px] font-medium text-[var(--color-text-tertiary)]">
      {children}
    </div>
  )
}

function MenuRow({
  children,
  onClick,
  disabled = false,
}: {
  children: ReactNode
  onClick: () => void
  disabled?: boolean
}) {
  return (
    <button
      type="button"
      role="menuitem"
      disabled={disabled}
      onClick={onClick}
      className="flex w-full px-3 py-1.5 text-left text-xs text-[var(--color-text-primary)] transition-colors hover:bg-[var(--color-surface-hover)] disabled:cursor-default disabled:opacity-45 disabled:hover:bg-transparent"
    >
      {children}
    </button>
  )
}

async function tauriCaptionAction(kind: 'minimize' | 'toggle-maximize' | 'close'): Promise<void> {
  const { getCurrentWindow } = await import('@tauri-apps/api/window')
  const w = getCurrentWindow()
  if (kind === 'minimize') await w.minimize()
  else if (kind === 'toggle-maximize') await w.toggleMaximize()
  else await w.close()
}

type T = ReturnType<typeof useTranslation>

function MacTrafficLightsStrip({ t }: { t: T }) {
  const closeLabel = t('titlebar.window.close')
  const minimizeLabel = t('titlebar.window.minimize')
  const zoomLabel = t('titlebar.window.zoom')
  return (
    <div className="flex h-full w-[78px] shrink-0 items-center gap-2 px-3 pt-px">
      <button
        type="button"
        title={closeLabel}
        aria-label={closeLabel}
        onClick={() => void tauriCaptionAction('close')}
        className="h-[11px] w-[11px] shrink-0 rounded-full bg-[#ff5f57] ring-1 ring-black/[0.12] hover:brightness-95 dark:ring-black/35"
      />
      <button
        type="button"
        title={minimizeLabel}
        aria-label={minimizeLabel}
        onClick={() => void tauriCaptionAction('minimize')}
        className="h-[11px] w-[11px] shrink-0 rounded-full bg-[#febc2f] ring-1 ring-black/[0.12] hover:brightness-95 dark:ring-black/35"
      />
      <button
        type="button"
        title={zoomLabel}
        aria-label={zoomLabel}
        onClick={() => void tauriCaptionAction('toggle-maximize')}
        className="h-[11px] w-[11px] shrink-0 rounded-full bg-[#28c840] ring-1 ring-black/[0.12] hover:brightness-95 dark:ring-black/35"
      />
    </div>
  )
}

const WORK_MODES = [
  { id: 'work', icon: 'work' },
  { id: 'code', icon: 'code' },
  { id: 'computer', icon: 'desktop_windows' },
] as const

function stopComputerActivity() {
  const cu = useComputerUseStore.getState()
  if (
    cu.status === 'running' ||
    cu.status === 'thinking' ||
    cu.status === 'connecting' ||
    cu.status === 'call_user'
  ) {
    cu.stop()
  }
  const rec = useComputerRecorderStore.getState()
  if (rec.status === 'recording') {
    rec.stopRecording()
  }
}

function SceneSwitcher({ t }: { t: T }) {
  const computer = useUIStore((s) => s.scene === 'computer')
  const sessionId = useTabStore((s) => s.tabs.find((tab) => tab.sessionId === s.activeTabId && tab.type === 'session')?.sessionId ?? null)
  const effectiveScene = useActiveContentScene(sessionId)
  const saving = useSessionContextStore((s) => !!sessionId && !!(s.saving[sessionId] || s.replacing[sessionId] || s.connectorSaving[sessionId]))
  const contextUnknown = useSessionContextStore(s => !!sessionId && (!s.contexts[sessionId] || !!s.errors[sessionId] || !!s.loading[sessionId]))
  const scene = computer ? 'computer' : contextUnknown ? null : effectiveScene === 'create' ? 'work' : effectiveScene
  const busy = useChatStore((s) => {
    const session = sessionId ? s.sessions[sessionId] : undefined
    return !!session && (session.chatState !== 'idle' || !!session.pendingPermission)
  })
  const running = useSessionRunStateStore((s) => !!sessionId && s.running.has(sessionId))
  const scenes = useSceneStore((s) => s.scenes)
  const fetchScenes = useSceneStore((s) => s.fetch)
  const sceneLoadError = useSceneStore(s => s.error)

  useEffect(() => {
    void fetchScenes()
  }, [fetchScenes])

  const available = (id: SceneId) => scenes.find((s) => s.id === id)?.available ?? id !== 'computer'

  async function select(target: 'work' | 'code' | 'computer') {
    const ui = useUIStore.getState()
    if (target === 'computer') {
      useTabStore.getState().showHome()
      focusSession(null)
      ui.setScene(target)
      return
    }
    if (sessionId && (contextUnknown || effectiveScene !== target || !useSessionContextStore.getState().contexts[sessionId]?.scene)) {
      const context = useSessionContextStore.getState()
      try {
        if (context.saving[sessionId] || context.replacing[sessionId] || context.connectorSaving[sessionId] || context.loading[sessionId]) return
        const saved = await context.update(sessionId, { scene: target })
        if (!saved) throw new Error(t('scene.saveFailed'))
      } catch (error) {
        ui.addToast({ type: 'error', message: `${t('scene.saveFailed')} ${error instanceof Error ? error.message : ''}`.trim() })
        return
      }
      if (useTabStore.getState().activeTabId !== sessionId || useUIStore.getState().scene !== ui.scene) return
    }
    if (useUIStore.getState().scene === 'computer') stopComputerActivity()
    useTabStore.getState().showHome()
    focusSession(null)
    ui.setScene(target)
  }

  return (
    <div
      role="radiogroup"
      aria-busy={contextUnknown && !useSessionContextStore.getState().errors[sessionId ?? '']}
      aria-label={t('scene.switcher')}
      onKeyDown={(event) => {
        const keys = ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End']
        if (event.nativeEvent.isComposing || !keys.includes(event.key)) return
        const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('button[aria-disabled="false"]'))
        if (buttons.length < 2) return
        event.preventDefault()
        const current = buttons.indexOf(document.activeElement as HTMLButtonElement)
        const step = event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 1
        const next = event.key === 'Home' ? 0 : event.key === 'End' ? buttons.length - 1 : (current + step + buttons.length) % buttons.length
        buttons[next]?.focus()
        buttons[next]?.click()
      }}
      className="my-1 mr-2 flex shrink-0 items-center gap-0.5 rounded-full bg-[var(--color-surface-container-low)] p-0.5"
    >
      {WORK_MODES.map((option) => {
        const active = option.id === scene
        const unavailable = !active && !available(option.id)
        const blocked = !active && option.id !== 'computer' && (saving || ((contextUnknown || effectiveScene !== option.id) && (busy || running)))
        const label = t(`scene.${option.id}` as TranslationKey)
        return (
          <button
            key={option.id}
            type="button"
            role="radio"
            aria-checked={active}
            aria-disabled={unavailable || blocked}
            title={unavailable ? t('scene.unavailable') : blocked ? t('scene.busy') : label}
            onClick={() => {
              if (active) {
                const tabStore = useTabStore.getState()
                const activeTab = tabStore.tabs.find((tab) => tab.sessionId === tabStore.activeTabId)
                if (activeTab && activeTab.type !== 'session') {
                  tabStore.showHome()
                  focusSession(null)
                }
                return
              }
              if (!unavailable && !blocked) void select(option.id)
            }}
            className={`inline-flex h-7 items-center gap-1 rounded-full px-2.5 text-[0.8125rem] transition-colors aria-disabled:opacity-50 ${
              active
                ? 'bg-[var(--color-surface)] font-semibold text-[var(--color-text-primary)] shadow-sm'
                : 'text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]'
            }`}
          >
            <span className="material-symbols-outlined text-[15px]">{option.icon}</span>
            <span>{label}</span>
          </button>
        )
      })}
      {sceneLoadError && <button type="button" className="material-symbols-outlined text-[16px]" title={t('scene.saveFailed')} aria-label={t('scene.saveFailed')} onClick={() => void fetchScenes()}>refresh</button>}
    </div>
  )
}

function MinimalModeButton({ t }: { t: T }) {
  const label = t('titlebar.minimal.enter')
  return (
    <button
      type="button"
      title={label}
      aria-label={label}
      onClick={() => void enterMinimalMode()}
      className="inline-flex h-full shrink-0 items-center gap-1 px-3 text-[12px] text-[var(--color-text-secondary)] transition-colors hover:bg-[color-mix(in_srgb,var(--color-text-primary)_8%,transparent)]"
    >
      <span className="material-symbols-outlined text-[18px]">picture_in_picture_alt</span>
    </button>
  )
}

function WindowsCaptionButtons({ isMaximized, t }: { isMaximized: boolean; t: T }) {
  const minimizeLabel = t('titlebar.window.minimize')
  const maximizeLabel = isMaximized
    ? t('titlebar.window.restore')
    : t('titlebar.window.maximize')
  const closeLabel = t('titlebar.window.close')
  return (
    <div className="flex h-full shrink-0">
      <button
        type="button"
        title={minimizeLabel}
        aria-label={minimizeLabel}
        onClick={() => void tauriCaptionAction('minimize')}
        className="inline-flex h-full w-[46px] items-center justify-center text-[var(--color-text-secondary)] transition-colors hover:bg-[color-mix(in_srgb,var(--color-text-primary)_8%,transparent)]"
      >
        <svg width="11" height="11" viewBox="0 0 11 11" fill="none" aria-hidden="true">
          <rect x="0" y="5" width="11" height="1" rx="0.5" fill="currentColor" />
        </svg>
      </button>
      <button
        type="button"
        title={maximizeLabel}
        aria-label={maximizeLabel}
        onClick={() => void tauriCaptionAction('toggle-maximize')}
        className="inline-flex h-full w-[46px] items-center justify-center text-[var(--color-text-secondary)] transition-colors hover:bg-[color-mix(in_srgb,var(--color-text-primary)_8%,transparent)]"
      >
        {isMaximized ? (
          <svg width="11" height="11" viewBox="0 0 11 11" fill="none" aria-hidden="true">
            <rect x="0" y="3" width="7" height="7" rx="1" stroke="currentColor" strokeWidth="1" />
            <rect x="3" y="1" width="7" height="7" rx="1" stroke="currentColor" strokeWidth="1" />
          </svg>
        ) : (
          <svg width="11" height="11" viewBox="0 0 11 11" fill="none" aria-hidden="true">
            <rect x="1" y="1" width="9" height="9" rx="1" stroke="currentColor" strokeWidth="1" />
          </svg>
        )}
      </button>
      <button
        type="button"
        title={closeLabel}
        aria-label={closeLabel}
        onClick={() => void tauriCaptionAction('close')}
        className="inline-flex h-full w-[46px] items-center justify-center text-[var(--color-text-secondary)] transition-colors hover:bg-[#e81123] hover:text-white"
      >
        <svg width="11" height="11" viewBox="0 0 11 11" fill="none" aria-hidden="true">
          <path
            stroke="currentColor"
            strokeLinecap="round"
            strokeWidth="1"
            d="M1.5 1.5 L9.5 9.5 M9.5 1.5 L1.5 9.5"
          />
        </svg>
      </button>
    </div>
  )
}
