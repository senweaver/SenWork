// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { getOverlayRoot } from '../../hooks/useAnchoredDropdown'
import { Icon } from '@iconify/react/dist/offline'
import { useShallow } from 'zustand/react/shallow'
import { useTranslation } from '../../i18n'
import {
  AI_FRESH_WINDOW_MS,
  flushEditorDraft,
  nameOf,
  useWorkspaceFilesStore,
} from '../../stores/workspaceFilesStore'
import { ensureVscodeIcons, getFileIconId, isVscodeIconsReady } from '../../lib/fileIcons'
import { UnsavedChangesDialog } from '../shared/UnsavedChangesDialog'
import { useUIStore } from '../../stores/uiStore'
import { useFreshnessNow } from '../../hooks/useFreshnessTicker'

const DRAG_MIME = 'application/x-sen-editor-tab'

type ContextMenu = {
  x: number
  y: number
  relPath: string
}

const MENU_VIEWPORT_MARGIN = 8

function parentSegments(relPath: string): string[] {
  const parts = relPath.replace(/\\/g, '/').split('/').filter(Boolean)
  return parts.slice(0, -1)
}

function computeDisambiguators(paths: string[]): Map<string, string> {
  const groups = new Map<string, string[]>()
  for (const path of paths) {
    const key = nameOf(path).toLowerCase()
    const list = groups.get(key)
    if (list) list.push(path)
    else groups.set(key, [path])
  }
  const out = new Map<string, string>()
  for (const group of groups.values()) {
    if (group.length < 2) continue
    const segments = group.map(parentSegments)
    const maxDepth = Math.max(1, ...segments.map((s) => s.length))
    let depth = 1
    while (depth < maxDepth) {
      const keys = segments.map((s) => s.slice(-depth).join('/'))
      if (new Set(keys).size === keys.length) break
      depth += 1
    }
    group.forEach((path, index) => {
      const segs = segments[index] ?? []
      const tail = segs.slice(-depth).join('/')
      const label = tail ? (segs.length > depth ? `…/${tail}` : tail) : './'
      out.set(path, label)
    })
  }
  return out
}

export function EditorTabs() {
  const t = useTranslation()
  const openTabs = useWorkspaceFilesStore((s) => s.openTabs)
  const activeTab = useWorkspaceFilesStore((s) => s.activeTab)
  const aiModifiedAt = useWorkspaceFilesStore(
    useShallow((s) => {
      const out: Record<string, number> = {}
      for (const tab of s.openTabs) {
        const ts = s.aiModifiedAt[tab]
        if (ts !== undefined) out[tab] = ts
      }
      return out
    }),
  )
  const externalChanged = useWorkspaceFilesStore(
    useShallow((s) => {
      const out: Record<string, number> = {}
      for (const tab of s.openTabs) {
        const ts = s.externalChanged[tab]
        if (ts !== undefined) out[tab] = ts
      }
      return out
    }),
  )
  const closeTab = useWorkspaceFilesStore((s) => s.closeTab)
  const closeAllTabs = useWorkspaceFilesStore((s) => s.closeAllTabs)
  const closeOtherTabs = useWorkspaceFilesStore((s) => s.closeOtherTabs)
  const saveFile = useWorkspaceFilesStore((s) => s.saveFile)
  const reorderTab = useWorkspaceFilesStore((s) => s.reorderTab)
  const setActiveTab = useWorkspaceFilesStore((s) => s.setActiveTab)
  const root = useWorkspaceFilesStore((s) => s.root)

  const dirtyByPath = useWorkspaceFilesStore(
    useShallow((s) => {
      const out: Record<string, boolean> = {}
      if (!s.root) return out
      for (const tab of s.openTabs) {
        const buf = s.files[`${s.root}::${tab}`]
        if (buf?.isDirty) out[tab] = true
      }
      return out
    }),
  )

  const [iconsReady, setIconsReady] = useState(() => isVscodeIconsReady())
  useEffect(() => {
    if (iconsReady) return
    let cancelled = false
    void ensureVscodeIcons().then(() => {
      if (!cancelled) setIconsReady(true)
    })
    return () => {
      cancelled = true
    }
  }, [iconsReady])

  const hasFreshAi = Object.values(aiModifiedAt).some(
    (ts) => Date.now() - ts < AI_FRESH_WINDOW_MS,
  )
  const now = useFreshnessNow(hasFreshAi)

  const [menu, setMenu] = useState<ContextMenu | null>(null)
  const [menuPos, setMenuPos] = useState<{ left: number; top: number } | null>(null)
  const menuRef = useRef<HTMLDivElement>(null)
  const dragOverIdx = useRef<number | null>(null)
  const disambiguators = useMemo(() => computeDisambiguators(openTabs), [openTabs])
  const [pendingConfirm, setPendingConfirm] = useState<{
    queue: string[]
    onAllResolved?: () => void
  } | null>(null)
  const [confirmBusy, setConfirmBusy] = useState(false)

  useEffect(() => {
    setPendingConfirm(null)
    setConfirmBusy(false)
    setMenu(null)
  }, [root])

  const currentConfirmTarget = pendingConfirm?.queue[0] ?? null

  const pendingConfirmRef = useRef(pendingConfirm)
  pendingConfirmRef.current = pendingConfirm

  const advanceConfirmQueue = useCallback(() => {
    const prev = pendingConfirmRef.current
    if (!prev) return
    const [, ...rest] = prev.queue
    if (rest.length === 0) {
      setPendingConfirm(null)
      prev.onAllResolved?.()
      return
    }
    setPendingConfirm({ queue: rest, onAllResolved: prev.onAllResolved })
  }, [])

  const handleConfirmCancel = useCallback(() => {
    setConfirmBusy(false)
    setPendingConfirm(null)
  }, [])

  const handleConfirmDiscard = useCallback(() => {
    if (!currentConfirmTarget) return
    closeTab(currentConfirmTarget)
    advanceConfirmQueue()
  }, [advanceConfirmQueue, closeTab, currentConfirmTarget])

  const handleConfirmSave = useCallback(async () => {
    if (!currentConfirmTarget) return
    setConfirmBusy(true)
    try {
      await saveFile(currentConfirmTarget)
      closeTab(currentConfirmTarget)
      advanceConfirmQueue()
    } catch {
    } finally {
      setConfirmBusy(false)
    }
  }, [advanceConfirmQueue, closeTab, currentConfirmTarget, saveFile])

  const isDirtyNow = useCallback((relPath: string) => {
    const s = useWorkspaceFilesStore.getState()
    if (!s.root) return false
    return s.files[`${s.root}::${relPath}`]?.isDirty === true
  }, [])

  const requestClose = useCallback(
    (relPath: string) => {
      flushEditorDraft()
      if (isDirtyNow(relPath)) {
        setPendingConfirm({ queue: [relPath] })
        return
      }
      closeTab(relPath)
    },
    [closeTab, isDirtyNow],
  )

  const requestCloseMany = useCallback(
    (relPaths: string[], onAllResolved: () => void) => {
      flushEditorDraft()
      const dirty: string[] = []
      const clean: string[] = []
      for (const rel of relPaths) {
        if (isDirtyNow(rel)) dirty.push(rel)
        else clean.push(rel)
      }
      for (const rel of clean) closeTab(rel)
      if (dirty.length === 0) {
        onAllResolved()
        return
      }
      setPendingConfirm({ queue: dirty, onAllResolved })
    },
    [closeTab, isDirtyNow],
  )

  const handleDragStart = useCallback(
    (event: React.DragEvent, relPath: string) => {
      event.dataTransfer.setData(DRAG_MIME, relPath)
      event.dataTransfer.effectAllowed = 'move'
    },
    [],
  )

  const handleDragOver = useCallback((event: React.DragEvent, idx: number) => {
    if (!event.dataTransfer.types.includes(DRAG_MIME)) return
    event.preventDefault()
    event.dataTransfer.dropEffect = 'move'
    dragOverIdx.current = idx
  }, [])

  const handleDrop = useCallback(
    (event: React.DragEvent, idx: number) => {
      const fromRelPath = event.dataTransfer.getData(DRAG_MIME)
      dragOverIdx.current = null
      if (!fromRelPath) return
      reorderTab(fromRelPath, idx)
    },
    [reorderTab],
  )

  const handleClose = useCallback(
    (event: React.MouseEvent | React.KeyboardEvent, relPath: string) => {
      event.stopPropagation()
      requestClose(relPath)
    },
    [requestClose],
  )

  const handleAuxClick = useCallback(
    (event: React.MouseEvent, relPath: string) => {

      if (event.button === 1) {
        event.preventDefault()
        requestClose(relPath)
      }
    },
    [requestClose],
  )

  const handleContextMenu = useCallback(
    (event: React.MouseEvent, relPath: string) => {
      event.preventDefault()
      setMenu({ x: event.clientX, y: event.clientY, relPath })
    },
    [],
  )

  useEffect(() => {
    if (!menu) return
    const close = (event: Event) => {
      if (event.type === 'mousedown' && menuRef.current?.contains(event.target as Node)) return
      setMenu(null)
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.isComposing || event.key !== 'Escape') return
      event.preventDefault()
      event.stopPropagation()
      setMenu(null)
    }
    window.addEventListener('mousedown', close)
    window.addEventListener('resize', close)
    window.addEventListener('blur', close)
    window.addEventListener('keydown', onKeyDown, true)
    return () => {
      window.removeEventListener('mousedown', close)
      window.removeEventListener('resize', close)
      window.removeEventListener('blur', close)
      window.removeEventListener('keydown', onKeyDown, true)
    }
  }, [menu])

  useLayoutEffect(() => {
    if (!menu) {
      setMenuPos(null)
      return
    }
    const el = menuRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    const maxLeft = window.innerWidth - rect.width - MENU_VIEWPORT_MARGIN
    const left = Math.max(MENU_VIEWPORT_MARGIN, Math.min(menu.x, maxLeft))
    const fitsBelow = menu.y + rect.height + MENU_VIEWPORT_MARGIN <= window.innerHeight
    const top = fitsBelow
      ? menu.y
      : Math.max(MENU_VIEWPORT_MARGIN, Math.min(menu.y - rect.height, window.innerHeight - rect.height - MENU_VIEWPORT_MARGIN))
    setMenuPos({ left, top })
  }, [menu])

  useLayoutEffect(() => {
    if (!menu || !menuPos) return
    const surface = menuRef.current
    if (!surface || surface.contains(document.activeElement)) return
    const opener = document.activeElement
    surface.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus({ preventScroll: true })
    return () => {
      if ((surface.contains(document.activeElement) || document.activeElement === document.body) && opener instanceof HTMLElement && opener.isConnected) opener.focus({ preventScroll: true })
    }
  }, [menu, menuPos])

  const editorCloseRequest = useUIStore((s) => s.editorCloseRequest)
  const clearEditorCloseRequest = useUIStore((s) => s.clearEditorCloseRequest)
  useEffect(() => {
    if (!editorCloseRequest) return
    requestClose(editorCloseRequest.relPath)
    clearEditorCloseRequest()
  }, [clearEditorCloseRequest, editorCloseRequest, requestClose])

  if (!root || openTabs.length === 0) {
    return null
  }

  return (
    <div className="relative flex h-9 flex-shrink-0 items-end overflow-x-auto overflow-y-hidden border-b border-[var(--color-border)] bg-[var(--color-surface-elevated)] scroll-smooth">
      {openTabs.map((relPath, idx) => {
        const isActive = relPath === activeTab
        const aiTs = aiModifiedAt[relPath]
        const aiAge = aiTs !== undefined ? now - aiTs : Number.POSITIVE_INFINITY
        const aiFresh = aiAge < AI_FRESH_WINDOW_MS

        const aiOpacity = aiFresh
          ? Math.max(0, Math.min(1, 1 - (aiAge - AI_FRESH_WINDOW_MS / 2) / (AI_FRESH_WINDOW_MS / 2)))
          : 0
        const isExternal = externalChanged[relPath] !== undefined
        const isDirty = !!dirtyByPath[relPath]
        const disambiguator = disambiguators.get(relPath)
        return (
          <button
            key={relPath}
            type="button"
            draggable
            onDragStart={(e) => handleDragStart(e, relPath)}
            onDragOver={(e) => handleDragOver(e, idx)}
            onDrop={(e) => handleDrop(e, idx)}
            onClick={() => setActiveTab(relPath)}
            aria-pressed={isActive}
            onKeyDown={(e) => {
              if (e.key === 'Delete') { e.preventDefault(); requestClose(relPath) }
            }}
            onAuxClick={(e) => handleAuxClick(e, relPath)}
            onContextMenu={(e) => handleContextMenu(e, relPath)}
            title={relPath}
            className={`group relative flex h-full ${disambiguator ? 'max-w-[280px]' : 'max-w-[200px]'} flex-shrink-0 items-center gap-1.5 border-r border-[var(--color-border)] px-2.5 text-xs transition-colors ${
              isActive
                ? 'bg-[var(--color-surface)] text-[var(--color-text-primary)]'
                : 'text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
            }`}
          >
            {isActive && (
              <span
                aria-hidden="true"
                className="absolute inset-x-0 top-0 h-[2px] bg-[var(--color-accent)]"
              />
            )}
            {iconsReady && (
              <Icon
                aria-hidden="true"
                icon={getFileIconId(nameOf(relPath), false, false)}
                width={14}
                height={14}
                className="flex-shrink-0"
              />
            )}
            <span className="min-w-0 truncate">{nameOf(relPath)}</span>
            {disambiguator && (
              <span className="min-w-0 shrink-[3] truncate text-[10px] text-[var(--color-text-tertiary)]">
                {disambiguator}
              </span>
            )}
            {aiFresh && (
              <span
                aria-label={t('files.tab.aiBadge')}
                title={t('files.tab.aiBadge')}
                style={{ opacity: aiOpacity, transition: 'opacity 250ms linear' }}
                className="flex h-4 min-w-[16px] items-center justify-center rounded-sm bg-[var(--color-warning)]/85 px-1 text-[10px] font-bold leading-none text-[var(--color-on-warning)]"
              >
                M
              </span>
            )}
            {isExternal && !aiFresh && (
              <span
                aria-label={t('files.tab.externalBadge')}
                title={t('files.tab.externalBadge')}
                className="material-symbols-outlined text-[14px] text-[var(--color-warning)]"
              >
                error
              </span>
            )}
            {isDirty && !aiFresh && (
              <span
                aria-label={t('files.unsavedChanges')}
                className="h-1.5 w-1.5 flex-shrink-0 rounded-full bg-[var(--color-text-secondary)]"
              />
            )}
            <span
              role="button"
              tabIndex={-1}
              aria-label={t('files.tab.close')}
              onClick={(e) => handleClose(e, relPath)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') handleClose(e, relPath)
              }}
              className={`ml-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)] ${
                isActive ? 'opacity-100' : 'opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100'
              }`}
            >
              <span className="material-symbols-outlined text-[12px]">close</span>
            </span>
          </button>
        )
      })}

      {menu && createPortal(
        <div
          ref={menuRef}
          role="menu"
          onMouseDown={(e) => e.stopPropagation()}
          onKeyDown={(e) => {
            if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) return
            const items = Array.from(e.currentTarget.querySelectorAll<HTMLButtonElement>('button:not(:disabled)'))
            if (!items.length) return
            const index = items.indexOf(document.activeElement as HTMLButtonElement)
            const next = e.key === 'Home' ? 0 : e.key === 'End' ? items.length - 1 : (index + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length
            e.preventDefault()
            e.stopPropagation()
            items[next]?.focus()
          }}
          className="sw-menu fixed z-50 w-52 max-w-[calc(100vw-16px)] max-h-[calc(100vh-16px)] overflow-y-auto p-1"
          style={{
            left: `${menuPos?.left ?? menu.x}px`,
            top: `${menuPos?.top ?? menu.y}px`,
            visibility: menuPos ? 'visible' : 'hidden',
          }}
        >
          <MenuItem
            label={t('files.tab.revealInTree')}
            onClick={() => {
              useWorkspaceFilesStore.getState().revealInTree(menu.relPath)
              setMenu(null)
            }}
          />
          <MenuItem
            label={t('files.tab.close')}
            onClick={() => {
              requestClose(menu.relPath)
              setMenu(null)
            }}
          />
          <MenuItem
            label={t('files.tab.closeOthers')}
            disabled={openTabs.length <= 1}
            onClick={() => {
              const others = openTabs.filter((rel) => rel !== menu.relPath)
              requestCloseMany(others, () => {
                closeOtherTabs(menu.relPath)
              })
              setMenu(null)
            }}
          />
          <MenuItem
            label={t('files.tab.closeAll')}
            onClick={() => {
              requestCloseMany([...openTabs], () => {
                closeAllTabs()
              })
              setMenu(null)
            }}
          />
        </div>, getOverlayRoot()
      )}

      <UnsavedChangesDialog
        open={!!currentConfirmTarget}
        title={t('editor.unsavedClose.title')}
        body={
          currentConfirmTarget
            ? t('editor.unsavedClose.body').replace('{name}', nameOf(currentConfirmTarget))
            : ''
        }
        saveLabel={t('editor.unsavedClose.save')}
        discardLabel={t('editor.unsavedClose.discard')}
        cancelLabel={t('editor.unsavedClose.cancel')}
        busy={confirmBusy}
        onSave={handleConfirmSave}
        onDiscard={handleConfirmDiscard}
        onCancel={handleConfirmCancel}
      />
    </div>
  )
}

function MenuItem({
  label,
  onClick,
  disabled,
}: {
  label: string
  onClick: () => void
  disabled?: boolean
}) {
  return (
    <button
      type="button"
      role="menuitem"
      disabled={disabled}
      onClick={onClick}
      className={`sw-menu-item w-full px-2.5 py-1.5 text-left ${
        disabled
          ? 'cursor-not-allowed text-[var(--color-text-tertiary)]'
          : 'text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]'
      }`}
    >
      {label}
    </button>
  )
}
