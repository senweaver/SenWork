// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Button } from '../components/shared/Button'
import { Modal } from '../components/shared/Modal'
import { McpEditorModal, type McpEditorSeed } from '../components/mcp/McpEditorModal'
import { McpManagerModal, McpManagerPanel } from '../components/mcp/McpManagerModal'
import { useTranslation } from '../i18n'
import { useUIStore } from '../stores/uiStore'
import { useMcpStore } from '../stores/mcpStore'
import { useSessionStore } from '../stores/sessionStore'
import { useTabStore } from '../stores/tabStore'
import { mcpApi, mcpMarketIconSrc } from '../api/mcp'
import type { McpMarketItem, McpServerRecord } from '../types/mcp'

type Props = {
  sessionId?: string
  expandSessionAccess?: boolean
  mode?: 'market' | 'manage'
}

function missingLabel(field: string, t: ReturnType<typeof useTranslation>) {
  if (field === 'env' || field.startsWith('env.')) return field
  if (field === 'headers' || field.startsWith('headers.')) return field
  if (field === 'apiKey') return t('mcp.editor.missingApiKey')
  if (field === 'oauth') return t('mcp.editor.missingOAuth')
  if (field === 'args') return t('settings.mcp.form.arguments')
  if (field === 'command') return t('settings.mcp.form.command')
  if (field === 'url') return t('settings.mcp.form.url')
  if (field === 'headersHelper') return t('settings.mcp.form.headersHelper')
  return t('mcp.editor.missingConfig')
}

function MarketCard({
  item,
  installed,
  installing,
  failedIcon,
  onOpen,
  onInstall,
  onOpenInstalled,
  onIconError,
  t,
}: {
  item: McpMarketItem
  installed?: McpServerRecord
  installing: boolean
  failedIcon: boolean
  onOpen: () => void
  onInstall: () => void
  onOpenInstalled: () => void
  onIconError: (src: string) => void
  t: ReturnType<typeof useTranslation>
}) {
  const icon = mcpMarketIconSrc(item)
  const fallbackLetter = (item.displayName || item.name || 'M').trim().charAt(0).toUpperCase()
  return (
    <article className="group flex min-h-[104px] flex-col rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface)] p-3 transition-all hover:border-[var(--color-border-focus)] hover:bg-[var(--color-surface-hover)] hover:shadow-sm">
      <div className="flex items-start gap-3">
        <button
          type="button"
          onClick={onOpen}
          className="flex h-11 w-11 shrink-0 items-center justify-center overflow-hidden rounded-xl bg-[var(--color-primary-fixed)] text-base font-bold text-[var(--color-brand)]"
        >
          {icon && !failedIcon ? (
            <img
              src={icon}
              alt=""
              loading="lazy"
              referrerPolicy="no-referrer"
              className="h-full w-full object-cover"
              onError={() => icon && onIconError(icon)}
            />
          ) : (
            fallbackLetter || <span className="material-symbols-outlined text-[20px]">hub</span>
          )}
        </button>
        <div className="min-w-0 flex-1">
          <div className="flex items-start justify-between gap-2">
            <button
              type="button"
              onClick={onOpen}
              className="min-w-0 flex-1 truncate text-left text-[13px] font-semibold text-[var(--color-text-primary)]"
              title={item.displayName || item.name}
            >
              {item.displayName || item.name}
            </button>
            <button
              type="button"
              onClick={installed ? onOpenInstalled : onInstall}
              disabled={installing}
              aria-label={installed ? t('mcp.market.installed') : t('mcp.market.install')}
              title={installed ? t('mcp.market.installed') : t('mcp.market.install')}
              className={`flex h-6 w-6 shrink-0 items-center justify-center rounded-full transition-colors ${
                installed
                  ? 'text-emerald-600 hover:bg-emerald-500/10'
                  : 'text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-container-high)] hover:text-[var(--color-text-primary)]'
              } ${installing ? 'opacity-60' : ''}`}
            >
              {installing ? (
                <span className="h-3.5 w-3.5 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
              ) : (
                <span className="material-symbols-outlined text-[17px]">{installed ? 'check_circle' : 'add'}</span>
              )}
            </button>
          </div>
          <button
            type="button"
            onClick={onOpen}
            className="mt-1 block w-full text-left"
          >
            <p className="line-clamp-2 text-[11px] leading-4 text-[var(--color-text-secondary)]">
              {item.description || t('mcp.market.noDescription')}
            </p>
          </button>
        </div>
      </div>
    </article>
  )
}

export function McpSettings({ sessionId, expandSessionAccess = false, mode = 'market' }: Props = {}) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const servers = useMcpStore((s) => s.servers)
  const configLocation = useMcpStore((s) => s.configLocation)
  const selectedServer = useMcpStore((s) => s.selectedServer)
  const selectServer = useMcpStore((s) => s.selectServer)
  const fetchServers = useMcpStore((s) => s.fetchServers)
  const sessions = useSessionStore((s) => s.sessions)
  const sessionTab = useTabStore((s) =>
    s.tabs.find(
      (tab) =>
        tab.sessionId === (sessionId ?? s.activeTabId) &&
        tab.type === 'session' &&
        !tab.sessionId.startsWith('__') &&
        !tab.sessionId.startsWith('team-member:'),
    ),
  )
  const activeSessionId = sessionTab?.sessionId
  const activeSession = sessions.find((session) => session.id === activeSessionId)
  const currentWorkDir = activeSession?.workDir || undefined

  const [query, setQuery] = useState('')
  const [items, setItems] = useState<McpMarketItem[]>([])
  const [page, setPage] = useState(1)
  const [hasMore, setHasMore] = useState(false)
  const [loading, setLoading] = useState(false)
  const [loadingMore, setLoadingMore] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [detail, setDetail] = useState<McpMarketItem | null>(null)
  const [detailLoading, setDetailLoading] = useState(false)
  const [detailError, setDetailError] = useState<string | null>(null)
  const [installingId, setInstallingId] = useState<string | null>(null)
  const [failedIcons, setFailedIcons] = useState<Set<string>>(() => new Set())
  const [managerOpen, setManagerOpen] = useState(false)
  const [selectedServerName, setSelectedServerName] = useState<string | null>(null)
  const [editor, setEditor] = useState<{ seed: McpEditorSeed } | null>(null)
  const requestRef = useRef(0)

  const installedByName = useMemo(() => {
    const map = new Map<string, McpServerRecord>()
    for (const server of servers) {
      if (!map.has(server.name)) map.set(server.name, server)
    }
    return map
  }, [servers])

  useEffect(() => {
    void fetchServers(undefined, currentWorkDir)
  }, [fetchServers, currentWorkDir])

  useEffect(() => {
    if (expandSessionAccess) setManagerOpen(true)
  }, [expandSessionAccess])

  useEffect(() => {
    if (!selectedServer) return
    setManagerOpen(false)
    setEditor({ seed: { mode: 'edit', server: selectedServer } })
    selectServer(null)
  }, [selectedServer, selectServer])

  const fetchMarket = useCallback(async (nextPage: number, reset: boolean) => {
    const requestId = ++requestRef.current
    if (reset) {
      setLoading(true)
      setError(null)
    } else {
      setLoadingMore(true)
    }
    try {
      const response = await mcpApi.market({ q: query, page: nextPage, pageSize: 40 })
      if (requestId !== requestRef.current) return
      setItems((current) => {
        if (reset) return response.items
        const seen = new Set(current.map((item) => item.id))
        return [...current, ...response.items.filter((item) => !seen.has(item.id))]
      })
      setPage(response.page)
      setHasMore(response.hasMore)
    } catch (err) {
      if (requestId === requestRef.current) {
        setError(err instanceof Error ? err.message : String(err))
      }
    } finally {
      if (requestId === requestRef.current) {
        setLoading(false)
        setLoadingMore(false)
      }
    }
  }, [query])

  useEffect(() => {
    if (mode !== 'market') return
    const timer = window.setTimeout(() => void fetchMarket(1, true), 260)
    return () => window.clearTimeout(timer)
  }, [fetchMarket, mode])

  const openDetail = async (item: McpMarketItem) => {
    setDetail(item)
    setDetailLoading(true)
    setDetailError(null)
    try {
      const result = await mcpApi.marketDetail(item.id)
      setDetail((current) => (current?.id === item.id ? result.detail : current))
    } catch (err) {
      setDetailError(err instanceof Error ? err.message : String(err))
    } finally {
      setDetailLoading(false)
    }
  }

  const openEditor = (seed: McpEditorSeed) => {
    setManagerOpen(false)
    setEditor({ seed })
  }

  const refreshServers = useCallback(async () => {
    await fetchServers(undefined, currentWorkDir)
  }, [fetchServers, currentWorkDir])

  const installItem = async (item: McpMarketItem) => {
    const existing = installedByName.get(item.installName)
    if (existing) {
      setDetail(null)
      setSelectedServerName(existing.name)
      setManagerOpen(true)
      return
    }
    if (installingId) return
    setInstallingId(item.id)
    try {
      const result = await mcpApi.marketInstall(item.id)
      await refreshServers()
      if (result.requiresConfiguration) {
        const config = result.draft?.config ?? result.detail?.config ?? { type: 'stdio', command: '', args: [], env: {} }
        setDetail(null)
        addToast({ type: 'warning', message: t('mcp.market.needConfigToast', { name: result.name || item.name }) })
        openEditor({
          mode: 'create',
          draft: { name: result.name || result.draft?.name || item.installName, config },
          missingFields: result.missingFields,
        })
        return
      }
      if (result.server) {
        addToast({
          type: 'success',
          message: result.alreadyInstalled
            ? t('mcp.market.alreadyInstalledToast', { name: result.server.name })
            : t('mcp.market.installedToast', { name: result.server.name }),
        })
        setDetail(null)
      }
    } catch (err) {
      addToast({
        type: 'error',
        message: err instanceof Error ? err.message : t('mcp.market.installFailed'),
      })
    } finally {
      setInstallingId(null)
    }
  }

  const handleEditorClose = () => {
    setEditor(null)
    if (mode === 'market') setManagerOpen(true)
  }

  const handleEditorSaved = async (saved: McpServerRecord) => {
    const wasEdit = editor?.seed.mode === 'edit'
    setEditor(null)
    await refreshServers()
    addToast({
      type: 'success',
      message: wasEdit ? t('settings.mcp.toast.saved', { name: saved.name }) : t('settings.mcp.toast.created', { name: saved.name }),
    })
    setSelectedServerName(saved.name)
    if (mode === 'market') setManagerOpen(true)
  }

  const editorModal = (
    <McpEditorModal
      open={editor !== null}
      seed={editor?.seed ?? null}
      cwd={currentWorkDir}
      configLocation={configLocation}
      onClose={handleEditorClose}
      onBack={handleEditorClose}
      onSaved={(saved) => void handleEditorSaved(saved)}
    />
  )

  if (mode === 'manage') {
    return (
      <>
        <McpManagerPanel
          sessionId={sessionId}
          expandSessionAccess={expandSessionAccess}
          cwd={currentWorkDir}
          onAdd={() => openEditor({ mode: 'create' })}
          onEdit={(server) => openEditor({ mode: 'edit', server })}
          onSelectServer={(server) => setSelectedServerName(server.name)}
          selectedServerName={selectedServerName}
        />
        {editorModal}
      </>
    )
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
      <div className="flex shrink-0 flex-wrap items-center justify-end gap-3 px-6 pb-3 pt-4">
        <div className="relative w-64 max-w-full">
          <span className="material-symbols-outlined pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-[16px] text-[var(--color-text-tertiary)]">search</span>
          <input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t('mcp.market.search')}
            aria-label={t('mcp.market.search')}
            className="h-9 w-full rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] pl-8 pr-3 text-sm text-[var(--color-text-primary)] outline-none placeholder:text-[var(--color-text-tertiary)] focus:border-[var(--color-border-focus)]"
          />
        </div>
        <Button
          size="sm"
          onClick={() => {
            setSelectedServerName(null)
            setManagerOpen(true)
          }}
        >
          <span className="material-symbols-outlined text-[15px]">edit_square</span>
          {t('mcp.market.custom')}
        </Button>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-8">
        {error && (
          <div className="mb-4 flex items-center justify-between gap-3 rounded-xl border border-[var(--color-error)]/20 bg-[var(--color-error)]/5 px-3 py-2 text-xs text-[var(--color-error)]">
            <span className="min-w-0 [overflow-wrap:anywhere]">{error}</span>
            <Button variant="secondary" size="sm" onClick={() => void fetchMarket(1, true)}>
              {t('common.retry')}
            </Button>
          </div>
        )}
        {loading && items.length === 0 ? (
          <div className="flex justify-center py-20">
            <div className="h-7 w-7 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
          </div>
        ) : items.length === 0 ? (
          <div className="rounded-2xl border border-dashed border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-6 py-16 text-center">
            <span className="material-symbols-outlined mb-2 block text-[36px] text-[var(--color-text-tertiary)]">storefront</span>
            <p className="text-sm font-medium text-[var(--color-text-secondary)]">
              {query.trim() ? t('mcp.market.noMatch') : t('mcp.market.empty')}
            </p>
            <p className="mt-1 text-xs text-[var(--color-text-tertiary)]">
              {query.trim() ? t('mcp.market.noMatchHint') : t('mcp.market.emptyHint')}
            </p>
            {!loading && (
              <Button className="mt-4" variant="secondary" size="sm" onClick={() => void fetchMarket(1, true)}>
                {t('common.retry')}
              </Button>
            )}
          </div>
        ) : (
          <>
            <div className="grid grid-cols-[repeat(auto-fill,minmax(180px,1fr))] gap-3">
              {items.map((item) => {
                const existing = installedByName.get(item.installName)
                const iconSrc = mcpMarketIconSrc(item)
                return (
                  <MarketCard
                    key={item.id}
                    item={item}
                    installed={existing}
                    installing={installingId === item.id}
                    failedIcon={Boolean(iconSrc && failedIcons.has(iconSrc))}
                    onOpen={() => void openDetail(item)}
                    onInstall={() => void installItem(item)}
                    onOpenInstalled={() => {
                      setSelectedServerName(existing?.name ?? null)
                      setManagerOpen(true)
                    }}
                    onIconError={(src) => setFailedIcons((current) => new Set(current).add(src))}
                    t={t}
                  />
                )
              })}
            </div>
            {hasMore && (
              <div className="mt-6 flex justify-center">
                <Button
                  variant="secondary"
                  size="sm"
                  loading={loadingMore}
                  disabled={loadingMore}
                  onClick={() => void fetchMarket(page + 1, false)}
                >
                  {t('mcp.market.loadMore')}
                </Button>
              </div>
            )}
          </>
        )}
      </div>

      <Modal
        open={detail !== null}
        onClose={() => setDetail(null)}
        title={detail ? detail.displayName || detail.name : ''}
        width={680}
      >
        {detail && (
          <div className="space-y-4">
            <div className="flex items-start gap-3">
              <div className="flex h-12 w-12 shrink-0 items-center justify-center overflow-hidden rounded-xl bg-[var(--color-primary-fixed)] text-base font-bold text-[var(--color-brand)]">
                {mcpMarketIconSrc(detail) && !failedIcons.has(mcpMarketIconSrc(detail)!) ? (
                  <img
                    src={mcpMarketIconSrc(detail)!}
                    alt=""
                    referrerPolicy="no-referrer"
                    className="h-full w-full object-cover"
                    onError={() => {
                      const src = mcpMarketIconSrc(detail)
                      if (src) setFailedIcons((current) => new Set(current).add(src))
                    }}
                  />
                ) : (
                  (detail.displayName || detail.name || 'M').charAt(0).toUpperCase()
                )}
              </div>
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--color-text-tertiary)]">
                  <span>{detail.author}</span>
                  <span>·</span>
                  <span>{detail.installName}</span>
                  {detail.level && <span className="rounded-full bg-[var(--color-surface-container-high)] px-2 py-0.5 text-[11px]">Level {detail.level}</span>}
                </div>
                <p className="mt-2 text-xs leading-5 text-[var(--color-text-secondary)]">
                  {detail.description || t('mcp.market.noDescription')}
                </p>
              </div>
            </div>

            {detail.labels?.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {detail.labels.slice(0, 12).map((label) => (
                  <span key={label} className="rounded-full bg-[var(--color-surface-container-high)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)]">
                    {label}
                  </span>
                ))}
              </div>
            )}

            {detailLoading && (
              <div className="flex items-center gap-2 text-xs text-[var(--color-text-tertiary)]">
                <span className="h-4 w-4 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
                {t('common.loading')}
              </div>
            )}
            {detailError && (
              <div className="rounded-lg border border-[var(--color-error)]/20 bg-[var(--color-error)]/5 px-3 py-2 text-xs text-[var(--color-error)]">
                {detailError}
              </div>
            )}

            {detail.missingFields && detail.missingFields.length > 0 && (
              <div className="rounded-xl border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs text-amber-700">
                <div className="font-medium">{t('mcp.market.needsConfig')}</div>
                <div className="mt-1.5 flex flex-wrap gap-1.5">
                  {detail.missingFields.map((field) => (
                    <span key={field} className="rounded-full bg-amber-500/15 px-2 py-0.5 text-[11px]">
                      {missingLabel(field, t)}
                    </span>
                  ))}
                </div>
              </div>
            )}

            {detail.config && (
              <div>
                <div className="mb-1.5 text-xs font-semibold text-[var(--color-text-primary)]">{t('mcp.market.configPreview')}</div>
                <pre className="max-h-44 overflow-auto rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-3 text-[11px] leading-5 text-[var(--color-text-secondary)]">
                  {JSON.stringify(detail.config, null, 2)}
                </pre>
              </div>
            )}

            {detail.readme && (
              <div>
                <div className="mb-1.5 text-xs font-semibold text-[var(--color-text-primary)]">{t('mcp.market.readme')}</div>
                <div className="max-h-60 overflow-y-auto whitespace-pre-wrap rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-3 text-[11px] leading-5 text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">
                  {detail.readme}
                </div>
              </div>
            )}

            <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
              <a
                href={detail.detailUrl}
                target="_blank"
                rel="noreferrer"
                className="text-xs text-[var(--color-brand)] hover:underline"
              >
                {t('mcp.market.openSource')}
              </a>
              <div className="flex items-center gap-2">
                {installedByName.has(detail.installName) ? (
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => {
                      setSelectedServerName(detail.installName)
                      setDetail(null)
                      setManagerOpen(true)
                    }}
                  >
                    <span className="material-symbols-outlined text-[15px]">settings</span>
                    {t('mcp.market.manageInstalled')}
                  </Button>
                ) : (
                  <Button
                    size="sm"
                    loading={installingId === detail.id}
                    disabled={installingId !== null}
                    onClick={() => void installItem(detail)}
                  >
                    {detail.requiresConfiguration ? t('mcp.market.installAndConfigure') : t('mcp.market.install')}
                  </Button>
                )}
              </div>
            </div>
          </div>
        )}
      </Modal>

      <McpManagerModal
        open={managerOpen}
        onClose={() => setManagerOpen(false)}
        sessionId={sessionId}
        expandSessionAccess={expandSessionAccess}
        cwd={currentWorkDir}
        selectedServerName={selectedServerName}
        onAdd={() => openEditor({ mode: 'create' })}
        onEdit={(server) => openEditor({ mode: 'edit', server })}
        onOpenMarket={() => setManagerOpen(false)}
      />
      {editorModal}
    </div>
  )
}
