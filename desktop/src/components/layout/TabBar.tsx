// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useTabStore, type Tab } from '../../stores/tabStore'
import { useChatStore } from '../../stores/chatStore'
import { useUIStore } from '../../stores/uiStore'
import { focusSession } from '../../lib/focusSession'
import { useIsSessionRunning } from '../../stores/sessionRunStateStore'
import { useQueueLengthForSession, useWorkspaceQueueStore } from '../../stores/workspaceQueueStore'
import { useTranslation } from '../../i18n'
import { useDockSuspend } from '../../hooks/useDockSuspend'
import { resolveSessionTitle } from '../../utils/sessionTitle'
import { RightSidebarToggle } from './RightSidebarToggle'
import { Spinner } from '../shared/Spinner'
import { ConversationTools } from '../chat/ConversationTools'

const icon = 'material-symbols-outlined inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-[18px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'

type Panel = 'search' | 'share' | 'close' | 'queue' | null

export function TabBar() {
  const tab = useTabStore(s => s.tabs.find(item => item.sessionId === s.activeTabId))
  return tab ? <SessionHeader key={tab.sessionId} tab={tab} /> : null
}

function SessionHeader({ tab }: { tab: Tab }) {
  const t = useTranslation()
  const id = tab.sessionId
  const session = tab.type === 'session'
  const title = session ? resolveSessionTitle(tab.title, t('sidebar.untitled')) : tab.title
  const running = useIsSessionRunning(session ? id : null)
  const queued = useQueueLengthForSession(session ? id : null)
  const pending = useChatStore(s => !!s.sessions[id]?.pendingPermission || s.sessions[id]?.chatState === 'permission_pending')
  const [panel, setPanel] = useState<Panel>(null)
  const confirm = panel === 'close' || panel === 'queue'
  const dialog = useRef<HTMLDialogElement>(null)
  useDockSuspend(confirm || panel === 'share')
  useEffect(() => {
    if (confirm) dialog.current?.showModal()
  }, [confirm])

  function close() {
    const store = useTabStore.getState()
    store.closeTab(id)
    const next = useTabStore.getState().activeTabId
    if (useTabStore.getState().tabs.find(item => item.sessionId === next)?.type === 'session') focusSession(next)
    else if (!next) focusSession(null)
  }

  function requestClose() {
    if (!session) return close()
    if (useWorkspaceQueueStore.getState().getQueueForSession(id).length) return setPanel('queue')
    const state = useChatStore.getState().sessions[id]
    if (running || pending || tab.status === 'running' || (state && state.chatState !== 'idle')) return setPanel('close')
    useChatStore.getState().suspendSession(id)
    close()
  }

  useEffect(() => {
    const handle = (event: KeyboardEvent) => {
      const ui = useUIStore.getState()
      if (event.defaultPrevented || event.isComposing || ui.settingsOverlayOpen || ui.templateLibraryOpen || ui.activeModal || ui.workspaceFinderMode || document.querySelector('dialog[open], [aria-modal="true"]')) return
      if (event.key === 'Escape' && panel === 'search') {
        event.preventDefault()
        setPanel(null)
        return
      }
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return
      if (event.target instanceof Element && event.target.closest('.monaco-editor, .xterm, .cm-editor, [role="dialog"]')) return
      const key = event.key.toLowerCase()
      if (key === 'f' && session) {
        event.preventDefault()
        setPanel('search')
        document.querySelector<HTMLInputElement>('#conversation-find')?.select()
      } else if (key === 'w') {
        event.preventDefault()
        requestClose()
      }
    }
    window.addEventListener('keydown', handle)
    return () => window.removeEventListener('keydown', handle)
  })

  return (
    <header className="shrink-0 border-b border-[var(--color-border)] bg-[var(--color-surface)] text-[var(--color-text-primary)]">
      <div className="flex min-h-12 min-w-0 items-center gap-1 px-3">
        {!session && <button className={icon} title="返回" aria-label="返回" onClick={requestClose}>arrow_back</button>}
        <h2 className="ml-1 min-w-0 truncate text-[15px] font-semibold" title={title}>{title}</h2>
        {pending ? <span className="material-symbols-outlined text-[16px] text-[var(--color-warning)]" title={t('tabs.awaitingApproval')}>help</span>
          : running || tab.status === 'running' ? <Spinner size={12} />
          : tab.status === 'error' && <span className="h-2 w-2 rounded-full bg-[var(--color-error)]" />}
        {queued > 0 && <span className="text-xs text-[var(--color-text-secondary)]">{t('tabs.queuedBadge', { count: queued })}</span>}
        <div data-tauri-drag-region className="h-10 flex-1" />
        {session && <>
          <button className={icon} aria-pressed={panel === 'search'} aria-label="搜索当前会话" title="搜索当前会话 (Ctrl+F)" onClick={() => setPanel(panel === 'search' ? null : 'search')}>search</button>
          <button className={icon} aria-label="分享会话" title="分享会话" onClick={() => setPanel('share')}>ios_share</button>
          <RightSidebarToggle />
        </>}
      </div>
      {(panel === 'search' || panel === 'share') && <ConversationTools sessionId={id} mode={panel} onClose={() => setPanel(null)} />}
      {confirm && createPortal(
        <dialog ref={dialog} onCancel={() => setPanel(null)} className="m-auto w-[min(92vw,440px)] rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface)] p-5 text-[var(--color-text-primary)] backdrop:bg-black/30">
          <h3 className="text-sm font-semibold">{panel === 'queue' ? t('tabs.close.queueWarning.title', { count: queued }) : t('tabs.closeConfirmTitle')}</h3>
          <p className="my-4 text-sm text-[var(--color-text-secondary)]">{panel === 'queue' ? t('tabs.close.queueWarning.body') : t('tabs.closeConfirmMessage')}</p>
          <div className="flex flex-wrap justify-end gap-2 text-sm [&>button]:h-9 [&>button]:rounded-lg [&>button]:border [&>button]:border-[var(--color-border)] [&>button]:px-3">
            <button onClick={() => setPanel(null)}>{t('common.cancel')}</button>
            <button onClick={() => {
              if (panel !== 'queue' && useWorkspaceQueueStore.getState().getQueueForSession(id).length) return setPanel('queue')
              const chat = useChatStore.getState()
              if (panel === 'queue') useWorkspaceQueueStore.getState().cancelAllForSession(id)
              if (chat.sessions[id]?.chatState !== 'idle') chat.stopGeneration(id)
              if (panel === 'queue') chat.disconnectSession(id)
              else chat.suspendSession(id)
              close()
            }}>{panel === 'queue' ? t('tabs.close.queueWarning.discard') : t('tabs.closeConfirmStop')}</button>
            <button className="bg-[var(--color-brand)] text-[var(--color-on-primary)]" onClick={() => {
              if (useWorkspaceQueueStore.getState().getQueueForSession(id).length) useWorkspaceQueueStore.getState().setKeepDraining(id, true)
              close()
            }}>{panel === 'queue' ? t('tabs.close.queueWarning.keep') : t('tabs.closeConfirmKeep')}</button>
          </div>
        </dialog>, document.body,
      )}
    </header>
  )
}
