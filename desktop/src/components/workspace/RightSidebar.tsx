// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useTabStore } from '../../stores/tabStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useUIStore } from '../../stores/uiStore'
import { useTranslation } from '../../i18n'
import { RightSidebarShell } from './RightSidebarShell'
import { usePluginClientStore } from '../../stores/pluginClientStore'

export function RightSidebar() {
  const t = useTranslation()
  const width = useUIStore((s) => s.rightSidebarWidth)
  const widthAuto = useUIStore((s) => s.rightSidebarWidthAuto)
  const setOpen = useUIStore((s) => s.setRightSidebarOpen)
  const activeTabId = useTabStore((s) => s.activeTabId)
  const sessions = useSessionStore((s) => s.sessions)
  const activeRightTab = usePluginClientStore((s) => s.activeRightTab)
  const rightTabs = usePluginClientStore((s) => s.rightTabs)
  const selectRightTab = usePluginClientStore((s) => s.selectRightTab)

  const activeSession = activeTabId ? sessions.find((entry) => entry.id === activeTabId) : null
  const workDir = activeSession?.workDir ?? null
  const pluginTab = activeRightTab ? rightTabs[activeRightTab] : undefined

  const shellClass = widthAuto
    ? 'flex flex-col flex-1 min-w-[240px] border-l border-[var(--color-border)] bg-[var(--color-surface)] min-h-0 h-full overflow-hidden'
    : 'flex flex-col min-w-[240px] border-l border-[var(--color-border)] bg-[var(--color-surface)] min-h-0 h-full overflow-hidden'

  if (pluginTab?.body) {
    const Body = pluginTab.body
    const Title = pluginTab.titleComponent
    let injected: Record<string, unknown> = {}
    try {
      injected = pluginTab.inject?.(activeTabId && !activeTabId.startsWith('__') ? activeTabId : undefined) ?? {}
    } catch (error) {
      console.error(`[plugin-client] ${pluginTab.plugin} right tab inject`, error)
    }
    return (
      <aside
        data-testid="right-sidebar"
        data-width-mode={widthAuto ? 'auto' : 'manual'}
        style={widthAuto ? undefined : { flex: `0 1 ${width}px`, maxWidth: '100%' }}
        className={shellClass}
      >
        <div className="flex h-full min-h-0 flex-col">
          <header className="flex h-9 flex-shrink-0 items-center justify-between border-b border-[var(--color-border)] px-3">
            <div className="min-w-0 flex-1 truncate text-xs font-semibold text-[var(--color-text-primary)]">
              {Title ? <Title /> : pluginTab.title}
            </div>
            <button
              type="button"
              onClick={() => {
                selectRightTab(null)
                setOpen(false)
              }}
              aria-label="关闭"
              title="关闭"
              className="flex h-6 w-6 items-center justify-center rounded text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
            >
              <span className="material-symbols-outlined text-[16px]">close</span>
            </button>
          </header>
          <div className="min-h-0 flex-1 overflow-auto">
            <Body {...injected} />
          </div>
        </div>
      </aside>
    )
  }

  return (
    <aside
      data-testid="right-sidebar"
      data-width-mode={widthAuto ? 'auto' : 'manual'}
      style={widthAuto ? undefined : { flex: `0 1 ${width}px`, maxWidth: '100%' }}
      className={shellClass}
    >
      <RightSidebarShell
        sessionId={activeTabId ?? null}
        workDir={workDir}
        onClose={() => setOpen(false)}
        emptyHint={t('rightSidebar.empty')}
      />
    </aside>
  )
}
