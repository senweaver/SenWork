// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useRef, useState } from 'react'
import { Modal } from '../shared/Modal'
import { Button } from '../shared/Button'
import { useTranslation } from '../../i18n'
import { useUIStore } from '../../stores/uiStore'
import { useMcpStore } from '../../stores/mcpStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useTabStore } from '../../stores/tabStore'
import { SessionConnectors } from '../chat/ConnectorPicker'
import type { McpServerRecord } from '../../types/mcp'

type PanelProps = {
  inModal?: boolean
  sessionId?: string
  expandSessionAccess?: boolean
  cwd?: string
  onAdd: () => void
  onEdit: (server: McpServerRecord) => void
  onOpenMarket?: () => void
  onSelectServer?: (server: McpServerRecord) => void
  selectedServerName?: string | null
}

type ModalProps = {
  open: boolean
  onClose: () => void
  sessionId?: string
  expandSessionAccess?: boolean
  cwd?: string
  onAdd: () => void
  onEdit: (server: McpServerRecord) => void
  onOpenMarket?: () => void
  selectedServerName?: string | null
}

function statusTone(status: McpServerRecord['status']) {
  switch (status) {
    case 'connected':
      return 'bg-emerald-500'
    case 'checking':
      return 'bg-amber-500'
    case 'failed':
      return 'bg-rose-500'
    case 'needs-auth':
      return 'bg-orange-500'
    default:
      return 'bg-[var(--color-text-tertiary)]'
  }
}

function ToggleSwitch({
  checked,
  disabled,
  onChange,
}: {
  checked: boolean
  disabled?: boolean
  onChange: () => void
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      onClick={onChange}
      className={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors ${
        checked ? 'bg-[var(--color-brand)]' : 'bg-[var(--color-border)]'
      } ${disabled ? 'cursor-not-allowed opacity-50' : 'cursor-pointer'}`}
    >
      <span
        className={`inline-block h-[18px] w-[18px] transform rounded-full bg-white shadow-sm transition-transform ${
          checked ? 'translate-x-[22px]' : 'translate-x-[3px]'
        }`}
      />
    </button>
  )
}

export function McpManagerPanel({
  inModal = false,
  sessionId,
  expandSessionAccess = false,
  cwd,
  onAdd,
  onEdit,
  onOpenMarket,
  onSelectServer,
  selectedServerName,
}: PanelProps) {
  const t = useTranslation()
  const servers = useMcpStore((s) => s.servers)
  const isLoading = useMcpStore((s) => s.isLoading)
  const error = useMcpStore((s) => s.error)
  const mcpEnabled = useMcpStore((s) => s.mcpEnabled)
  const fetchServers = useMcpStore((s) => s.fetchServers)
  const toggleServer = useMcpStore((s) => s.toggleServer)
  const reconnectServer = useMcpStore((s) => s.reconnectServer)
  const refreshServerStatus = useMcpStore((s) => s.refreshServerStatus)
  const deleteServer = useMcpStore((s) => s.deleteServer)
  const addToast = useUIStore((s) => s.addToast)
  const sessions = useSessionStore((s) => s.sessions)
  const sessionTab = useTabStore((s) => s.tabs.find((tab) => tab.sessionId === (sessionId ?? s.activeTabId) && tab.type === 'session' && !tab.sessionId.startsWith('__') && !tab.sessionId.startsWith('team-member:')))
  const activeSessionId = sessionTab?.sessionId
  const activeSession = sessions.find((session) => session.id === activeSessionId)
  const currentWorkDir = cwd ?? activeSession?.workDir ?? undefined
  const [query, setQuery] = useState('')
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set())
  const [busyName, setBusyName] = useState<string | null>(null)
  const [pendingDelete, setPendingDelete] = useState<McpServerRecord | null>(null)
  const [deleting, setDeleting] = useState(false)
  const pollAttemptsRef = useRef<Map<string, number>>(new Map())

  useEffect(() => {
    void fetchServers(undefined, currentWorkDir)
  }, [fetchServers, currentWorkDir])

  useEffect(() => {
    for (const server of servers) {
      if (server.status !== 'checking') pollAttemptsRef.current.delete(server.name)
    }
    const targets = servers.filter((server) => {
      if (!server.enabled || server.status !== 'checking') return false
      return (pollAttemptsRef.current.get(server.name) ?? 0) < 8
    })
    if (targets.length === 0) return
    let cancelled = false
    const timer = window.setTimeout(() => {
      void (async () => {
        for (const server of targets) {
          if (cancelled) return
          pollAttemptsRef.current.set(server.name, (pollAttemptsRef.current.get(server.name) ?? 0) + 1)
          try {
            await refreshServerStatus(server, server.projectPath ?? currentWorkDir ?? undefined)
          } catch {
          }
        }
      })()
    }, 1200)
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [servers, refreshServerStatus, currentWorkDir])

  useEffect(() => {
    if (servers.length === 0) return
    setExpanded((current) => {
      if (current.size > 0) return current
      const firstWithTools = servers.find((server) => (server.tools?.length ?? 0) > 0)
      return firstWithTools ? new Set([firstWithTools.name]) : current
    })
  }, [servers])

  useEffect(() => {
    if (!selectedServerName) return
    setExpanded((current) => {
      if (current.has(selectedServerName)) return current
      const next = new Set(current)
      next.add(selectedServerName)
      return next
    })
  }, [selectedServerName])

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase()
    if (!needle) return servers
    return servers.filter((server) => {
      const haystack = [server.name, server.summary, server.transport, ...(server.tools ?? [])]
        .join(' ')
        .toLowerCase()
      return haystack.includes(needle)
    })
  }, [query, servers])

  const enabledCount = useMemo(() => servers.filter((server) => server.enabled).length, [servers])

  const handleToggle = async (server: McpServerRecord) => {
    setBusyName(server.name)
    try {
      const updated = await toggleServer(server, server.projectPath ?? currentWorkDir ?? undefined)
      addToast({
        type: 'success',
        message: updated.enabled
          ? t('settings.mcp.toast.enabled', { name: server.name })
          : t('settings.mcp.toast.disabled', { name: server.name }),
      })
    } catch (err) {
      addToast({
        type: 'error',
        message: err instanceof Error ? err.message : t('settings.mcp.toast.toggleFailed'),
      })
    } finally {
      setBusyName(null)
    }
  }

  const handleReconnect = async (server: McpServerRecord) => {
    pollAttemptsRef.current.delete(server.name)
    setBusyName(server.name)
    try {
      const updated = await reconnectServer(server, server.projectPath ?? currentWorkDir ?? undefined)
      addToast({
        type: updated.status === 'connected' ? 'success' : 'warning',
        message: updated.status === 'connected'
          ? t('settings.mcp.toast.reconnected', { name: server.name })
          : updated.statusDetail || updated.statusLabel,
      })
    } catch (err) {
      addToast({
        type: 'error',
        message: err instanceof Error ? err.message : t('settings.mcp.toast.reconnectFailed'),
      })
    } finally {
      setBusyName(null)
    }
  }

  const confirmDelete = async () => {
    const server = pendingDelete
    if (!server) return
    setDeleting(true)
    try {
      await deleteServer(server, server.projectPath ?? currentWorkDir ?? undefined)
      addToast({ type: 'success', message: t('settings.mcp.toast.deleted', { name: server.name }) })
      setPendingDelete(null)
    } catch (err) {
      addToast({
        type: 'error',
        message: err instanceof Error ? err.message : t('settings.mcp.toast.deleteFailed'),
      })
    } finally {
      setDeleting(false)
    }
  }

  const toggleExpanded = (name: string) => {
    setExpanded((current) => {
      const next = new Set(current)
      if (next.has(name)) next.delete(name)
      else next.add(name)
      return next
    })
  }

  const hubButton = onOpenMarket ? (
    <Button variant="secondary" size="sm" onClick={onOpenMarket}>
      <span className="material-symbols-outlined text-[15px]">storefront</span>
      {t('mcp.manager.hub')}
    </Button>
  ) : null

  const header = inModal ? (
    <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
      <p className="text-xs text-[var(--color-text-secondary)]">{t('mcp.manager.subtitle')}</p>
      <div className="flex items-center gap-2">
        {hubButton}
        <Button size="sm" onClick={onAdd}>
          <span className="material-symbols-outlined text-[15px]">add</span>
          {t('mcp.manager.add')}
        </Button>
      </div>
    </div>
  ) : (
    <div className="mb-4 flex flex-wrap items-start justify-between gap-3">
      <div>
        <h2 className="text-base font-semibold text-[var(--color-text-primary)]">{t('settings.mcp.managerTitle')}</h2>
        <p className="mt-1 text-xs text-[var(--color-text-secondary)]">{t('mcp.manager.subtitle')}</p>
      </div>
      <div className="flex items-center gap-2">
        {hubButton}
        <Button size="sm" onClick={onAdd}>
          <span className="material-symbols-outlined text-[15px]">add</span>
          {t('mcp.manager.add')}
        </Button>
      </div>
    </div>
  )

  return (
    <div className="min-w-0">
      {header}
      <div className="mb-3 flex flex-wrap items-center gap-2">
        <div className="relative min-w-0 flex-1">
          <span className="material-symbols-outlined pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-[16px] text-[var(--color-text-tertiary)]">search</span>
          <input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t('mcp.manager.search')}
            className="h-9 w-full rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] pl-8 pr-3 text-sm text-[var(--color-text-primary)] outline-none placeholder:text-[var(--color-text-tertiary)] focus:border-[var(--color-border-focus)]"
          />
        </div>
      </div>
      <div className="mb-2 flex items-center justify-between text-xs">
        <span className="font-semibold text-[var(--color-text-primary)]">
          {t('mcp.manager.myMcp', { count: servers.length })}
        </span>
        <span className="text-[var(--color-text-tertiary)]">
          {t('mcp.manager.enabledCount', { count: enabledCount })}
        </span>
      </div>

      {!mcpEnabled && servers.length > 0 && (
        <div className="mb-3 rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs text-amber-700">
          {t('mcp.manager.globalDisabled')}
        </div>
      )}
      {error && (
        <div className="mb-3 rounded-lg border border-[var(--color-error)]/20 bg-[var(--color-error)]/5 px-3 py-2 text-xs text-[var(--color-error)]">
          {error}
        </div>
      )}
      {isLoading && servers.length === 0 ? (
        <div className="flex justify-center py-12">
          <div className="h-6 w-6 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
        </div>
      ) : filtered.length === 0 ? (
        <div className="rounded-2xl border border-dashed border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-6 py-10 text-center">
          <span className="material-symbols-outlined mb-2 block text-[32px] text-[var(--color-text-tertiary)]">hub</span>
          <p className="text-xs text-[var(--color-text-secondary)]">
            {query.trim() ? t('mcp.manager.noMatch') : t('settings.mcp.empty')}
          </p>
          <p className="mt-1 text-[11px] text-[var(--color-text-tertiary)]">
            {query.trim() ? '' : t('settings.mcp.emptyHint')}
          </p>
          <Button className="mt-4" size="sm" onClick={onAdd}>
            <span className="material-symbols-outlined text-[15px]">add</span>
            {t('mcp.manager.add')}
          </Button>
        </div>
      ) : (
        <div className="overflow-hidden rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface)]">
          {filtered.map((server) => {
            const isExpanded = expanded.has(server.name)
            const tools = server.tools ?? []
            const isBusy = busyName === server.name
            const isSelected = selectedServerName === server.name
            return (
              <div
                key={`${server.scope}:${server.name}`}
                className={`border-t border-[var(--color-border)] px-3 py-3 first:border-t-0 ${
                  isSelected ? 'bg-[var(--color-surface-selected)]/40' : ''
                }`}
              >
                <div className="flex items-center gap-2.5">
                  <button
                    type="button"
                    onClick={() => toggleExpanded(server.name)}
                    aria-label={t('mcp.manager.tools')}
                    className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)]"
                  >
                    <span className={`material-symbols-outlined text-[16px] transition-transform ${isExpanded ? 'rotate-180' : ''}`}>
                      expand_more
                    </span>
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      onSelectServer?.(server)
                      toggleExpanded(server.name)
                    }}
                    className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-[var(--color-primary-fixed)] text-sm font-bold uppercase text-[var(--color-brand)]"
                  >
                    {server.name.slice(0, 1)}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      onSelectServer?.(server)
                      toggleExpanded(server.name)
                    }}
                    className="min-w-0 flex-1 text-left"
                  >
                    <div className="flex items-center gap-1.5">
                      <span className="truncate text-xs font-semibold text-[var(--color-text-primary)]">{server.name}</span>
                      <span className={`h-1.5 w-1.5 shrink-0 rounded-full ${statusTone(server.status)}`} />
                    </div>
                    <div className="mt-0.5 truncate text-[11px] text-[var(--color-text-tertiary)]">
                      {`${t('settings.mcp.scope.user')} · ${server.transport.toUpperCase()} · ${server.statusLabel}`}
                    </div>
                  </button>
                  <div className="flex shrink-0 items-center gap-0.5">
                    {server.enabled && (
                      <button
                        type="button"
                        onClick={() => void handleReconnect(server)}
                        disabled={isBusy}
                        title={t('settings.mcp.form.reconnect')}
                        aria-label={t('settings.mcp.form.reconnect')}
                        className="flex h-8 w-8 items-center justify-center rounded-lg text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)] disabled:opacity-40"
                      >
                        <span className={`material-symbols-outlined text-[16px] ${isBusy ? 'animate-spin' : ''}`}>sync</span>
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => onEdit(server)}
                      title={t('common.edit')}
                      aria-label={t('common.edit')}
                      className="flex h-8 w-8 items-center justify-center rounded-lg text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
                    >
                      <span className="material-symbols-outlined text-[16px]">settings</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setPendingDelete(server)}
                      title={t('settings.mcp.form.uninstall')}
                      aria-label={t('settings.mcp.form.uninstall')}
                      className="flex h-8 w-8 items-center justify-center rounded-lg text-[var(--color-text-tertiary)] hover:bg-[var(--color-error)]/10 hover:text-[var(--color-error)]"
                    >
                      <span className="material-symbols-outlined text-[16px]">delete</span>
                    </button>
                    <ToggleSwitch
                      checked={server.enabled}
                      disabled={isBusy || !server.canToggle}
                      onChange={() => void handleToggle(server)}
                    />
                  </div>
                </div>
                {isExpanded && (
                  <div className="mt-2.5 pl-8">
                    {server.statusDetail && (
                      <p className="mb-2 text-[11px] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">{server.statusDetail}</p>
                    )}
                    {tools.length > 0 ? (
                      <div className="flex flex-wrap gap-1.5">
                        {tools.map((tool) => (
                          <span
                            key={tool}
                            className="rounded-md bg-[var(--color-surface-container-high)] px-2 py-1 font-[var(--font-mono)] text-[11px] text-[var(--color-text-secondary)]"
                          >
                            {tool}
                          </span>
                        ))}
                      </div>
                    ) : (
                      <p className="text-[11px] text-[var(--color-text-tertiary)]">
                        {server.enabled
                          ? server.status === 'connected'
                            ? t('mcp.manager.connectedNoTools')
                            : t('mcp.manager.noTools')
                          : t('mcp.manager.disabledHint')}
                      </p>
                    )}
                    <div className="mt-2 flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() => onEdit(server)}
                        className="text-[11px] text-[var(--color-text-accent)] hover:underline"
                      >
                        {t('common.edit')}
                      </button>
                      <button
                        type="button"
                        onClick={() => setPendingDelete(server)}
                        className="text-[11px] text-[var(--color-error)] hover:underline"
                      >
                        {t('settings.mcp.form.uninstall')}
                      </button>
                    </div>
                  </div>
                )}
              </div>
            )
          })}
        </div>
      )}

      {activeSessionId && (
        <details open={expandSessionAccess || undefined} className="mt-4 rounded-xl border border-[var(--color-border)] p-3 text-xs">
          <summary className="cursor-pointer break-words font-medium">
            {t('settings.mcp.sessionAccess', { title: sessionTab?.title || t('sidebar.untitled') })}
          </summary>
          <div className="mt-3">
            <SessionConnectors
              key={`${activeSessionId}:${JSON.stringify(servers.map(({ name, enabled, status }) => [name, enabled, status]))}`}
              sessionId={activeSessionId}
            />
          </div>
        </details>
      )}

      <Modal
        open={pendingDelete !== null}
        onClose={() => {
          if (deleting) return
          setPendingDelete(null)
        }}
        title={t('settings.mcp.form.deleteTitle')}
        footer={(
          <>
            <Button variant="ghost" size="sm" onClick={() => setPendingDelete(null)} disabled={deleting}>
              {t('settings.mcp.form.cancel')}
            </Button>
            <Button variant="danger" size="sm" onClick={() => void confirmDelete()} loading={deleting}>
              {t('settings.mcp.form.confirmDelete')}
            </Button>
          </>
        )}
      >
        <p className="text-xs leading-5 text-[var(--color-text-secondary)]">
          {pendingDelete ? t('settings.mcp.form.deleteConfirmBody', { name: pendingDelete.name }) : ''}
        </p>
      </Modal>
    </div>
  )
}

export function McpManagerModal({
  open,
  onClose,
  sessionId,
  expandSessionAccess,
  cwd,
  onAdd,
  onEdit,
  onOpenMarket,
  selectedServerName,
}: ModalProps) {
  const t = useTranslation()
  return (
    <Modal
      open={open}
      onClose={onClose}
      title={t('settings.mcp.managerTitle')}
      width={760}
    >
      <McpManagerPanel
        inModal
        sessionId={sessionId}
        expandSessionAccess={expandSessionAccess}
        cwd={cwd}
        onAdd={onAdd}
        onEdit={onEdit}
        onOpenMarket={onOpenMarket}
        selectedServerName={selectedServerName}
      />
    </Modal>
  )
}
