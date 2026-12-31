// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { getOverlayRoot } from '../../hooks/useAnchoredDropdown'
import { useTranslation } from '../../i18n'
import { parentOf } from '../../stores/workspaceFilesStore'
import type { FileTreeNode } from '../../types/workspaceFile'

export type ContextMenuTarget =
  | { kind: 'root' }
  | { kind: 'node'; node: FileTreeNode }

type Props = {
  x: number
  y: number
  target: ContextMenuTarget
  canReveal: boolean
  canOpenTerminal: boolean
  multiSelectionCount?: number
  onClose: () => void
  onNewFile: (parentRelPath: string) => void
  onNewFolder: (parentRelPath: string) => void
  onRename: (node: FileTreeNode) => void
  onDelete: (node: FileTreeNode) => void
  onRefresh: () => void
  onUpload: (parentRelPath: string) => void
  onAddToChat: (node: FileTreeNode) => void
  onFindInFolder: (node: FileTreeNode) => void
  onShowHistory: (node: FileTreeNode) => void
  onCopyAbsolutePath: (node: FileTreeNode) => void
  onCopyRelativePath: (node: FileTreeNode) => void
  onCopyAsMarkdown?: (node: FileTreeNode) => void
  onReveal: (node: FileTreeNode) => void
  onOpenInTerminal: (node: FileTreeNode) => void
  onCopyEntry: (node: FileTreeNode) => void
  onCutEntry: (node: FileTreeNode) => void
  onPasteInto: (targetDir: string) => void
  canPaste: boolean
}

export function FileTreeContextMenu({
  x,
  y,
  target,
  canReveal,
  canOpenTerminal,
  multiSelectionCount = 0,
  onClose,
  onNewFile,
  onNewFolder,
  onRename,
  onDelete,
  onRefresh,
  onUpload,
  onAddToChat,
  onFindInFolder,
  onShowHistory,
  onCopyAbsolutePath,
  onCopyRelativePath,
  onCopyAsMarkdown,
  onReveal,
  onOpenInTerminal,
  onCopyEntry,
  onCutEntry,
  onPasteInto,
  canPaste,
}: Props) {
  const t = useTranslation()
  const ref = useRef<HTMLDivElement | null>(null)
  const [pos, setPos] = useState({ x, y })

  useLayoutEffect(() => {
    const el = ref.current
    if (!el) {
      setPos({ x, y })
      return
    }
    const rect = el.getBoundingClientRect()
    const margin = 6
    let nextX = x
    let nextY = y
    if (nextX + rect.width + margin > window.innerWidth) {
      nextX = Math.max(margin, window.innerWidth - rect.width - margin)
    }
    if (nextY + rect.height + margin > window.innerHeight) {
      nextY = Math.max(margin, window.innerHeight - rect.height - margin)
    }
    setPos({ x: nextX, y: nextY })
  }, [x, y, target])

  useEffect(() => {
    function onDoc(event: MouseEvent) {
      if (ref.current && !ref.current.contains(event.target as Node)) {
        onClose()
      }
    }
    function onKey(event: KeyboardEvent) {
      if (event.isComposing) return
      if (event.key === 'Escape') {
        event.preventDefault()
        event.stopPropagation()
        onClose()
      }
    }
    document.addEventListener('mousedown', onDoc)
    document.addEventListener('keydown', onKey, true)
    return () => {
      document.removeEventListener('mousedown', onDoc)
      document.removeEventListener('keydown', onKey, true)
    }
  }, [onClose])

  useLayoutEffect(() => {
    const menu = ref.current
    const opener = document.activeElement
    menu?.querySelector<HTMLButtonElement>('button')?.focus({ preventScroll: true })
    return () => {
      if ((menu?.contains(document.activeElement) || document.activeElement === document.body) && opener instanceof HTMLElement && opener.isConnected) {
        opener.focus({ preventScroll: true })
      }
    }
  }, [target])

  const node = target.kind === 'node' ? target.node : null
  const isDir = node?.isDir ?? true
  const newParentRel = node
    ? node.isDir
      ? node.relPath
      : parentOf(node.relPath)
    : ''
  const deleteLabel =
    node && multiSelectionCount > 1
      ? t('files.deleteSelected', { count: multiSelectionCount })
      : t('files.delete')
  const addToChatLabel =
    node && multiSelectionCount > 1
      ? t('files.tree.addToChatSelected', { count: multiSelectionCount })
      : t('files.tree.addToChat')

  return createPortal(
    <div
      ref={ref}
      role="menu"
      onContextMenu={(e) => { e.preventDefault(); e.stopPropagation() }}
      onMouseDown={(e) => e.stopPropagation()}
      onClick={(e) => e.stopPropagation()}
      style={{ left: pos.x, top: pos.y, boxShadow: 'var(--shadow-dropdown)' }}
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
      className="sw-menu fixed z-50 w-56 max-w-[calc(100vw-12px)] max-h-[calc(100vh-12px)] overflow-y-auto p-1"
    >
      <MenuItem
        label={t('files.newFile')}
        icon="note_add"
        onClick={() => {
          onNewFile(newParentRel)
          onClose()
        }}
      />
      <MenuItem
        label={t('files.newFolder')}
        icon="create_new_folder"
        onClick={() => {
          onNewFolder(newParentRel)
          onClose()
        }}
      />
      <MenuItem
        label={t('files.upload')}
        icon="upload_file"
        onClick={() => {
          onUpload(newParentRel)
          onClose()
        }}
      />
      {canPaste && (
        <MenuItem
          label={t('workspace.paste')}
          icon="content_paste"
          onClick={() => {
            onPasteInto(newParentRel)
            onClose()
          }}
        />
      )}
      <Separator />
      {node && (
        <>
          <MenuItem
            label={addToChatLabel}
            icon="forum"
            onClick={() => {
              onAddToChat(node)
              onClose()
            }}
          />
          <MenuItem
            label={t('files.tree.findInFolder')}
            icon="manage_search"
            onClick={() => {
              onFindInFolder(node)
              onClose()
            }}
          />
          {!isDir && (
            <MenuItem
              label={t('files.history.menu')}
              icon="history"
              onClick={() => {
                onShowHistory(node)
                onClose()
              }}
            />
          )}
          <Separator />
          <MenuItem
            label={t('files.rename')}
            icon="edit"
            onClick={() => {
              onRename(node)
              onClose()
            }}
          />
          <MenuItem
            label={deleteLabel}
            icon="delete"
            danger
            onClick={() => {
              onDelete(node)
              onClose()
            }}
          />
          <Separator />
          <MenuItem
            label={t('workspace.copy')}
            icon="file_copy"
            onClick={() => {
              onCopyEntry(node)
              onClose()
            }}
          />
          <MenuItem
            label={t('workspace.cut')}
            icon="content_cut"
            onClick={() => {
              onCutEntry(node)
              onClose()
            }}
          />
          <MenuItem
            label={t('files.tree.copyPath')}
            icon="content_copy"
            onClick={() => {
              onCopyAbsolutePath(node)
              onClose()
            }}
          />
          <MenuItem
            label={t('files.tree.copyRelativePath')}
            icon="link"
            onClick={() => {
              onCopyRelativePath(node)
              onClose()
            }}
          />
          {!isDir && onCopyAsMarkdown && (
            <MenuItem
              label={t('files.tree.copyMarkdown')}
              icon="code_blocks"
              onClick={() => {
                onCopyAsMarkdown(node)
                onClose()
              }}
            />
          )}
          {canReveal && (
            <MenuItem
              label={t('files.tree.reveal')}
              icon="folder_open"
              onClick={() => {
                onReveal(node)
                onClose()
              }}
            />
          )}
          {canOpenTerminal && (
            <MenuItem
              label={t('files.tree.openInTerminal')}
              icon="terminal"
              onClick={() => {
                onOpenInTerminal(node)
                onClose()
              }}
            />
          )}
          <Separator />
        </>
      )}
      <MenuItem
        label={t('files.refresh')}
        icon="refresh"
        onClick={() => {
          onRefresh()
          onClose()
        }}
      />
    </div>, getOverlayRoot()
  )
}

function MenuItem({
  label,
  icon,
  onClick,
  danger,
}: {
  label: string
  icon: string
  onClick: () => void
  danger?: boolean
}) {
  return (
    <button
      type="button"
      role="menuitem"
      onClick={onClick}
      className={`sw-menu-item flex w-full items-center gap-2 px-2.5 py-1.5 text-left ${
        danger
          ? 'text-[var(--color-danger)] hover:bg-[var(--color-danger)]/10'
          : 'text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]'
      }`}
    >
      <span className="material-symbols-outlined text-[14px]">{icon}</span>
      <span className="flex-1">{label}</span>
    </button>
  )
}

function Separator() {
  return <div className="my-1 h-px bg-[var(--color-border)]" />
}
