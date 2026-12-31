// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation, type TranslationKey } from '../i18n'
import {
  knowledgeBasesApi,
  type EmbeddingSettings,
  type EmbeddingStatus,
  type EmbeddingTestResult,
  type KnowledgeBaseDetail,
  type KnowledgeBaseSummary,
  type KnowledgeChunk,
  type KnowledgeDocument,
  type KnowledgeSearchHit,
} from '../api/knowledgeBases'
import { useKnowledgeBaseStore } from '../stores/knowledgeBaseStore'
import { useUIStore } from '../stores/uiStore'
import { ShareActions } from '../components/packages/LibraryShares'
import { LibraryStar, useLibraryVisits } from '../components/library/LibraryVisits'
import { canUseNativeDialogs, chooseBrowserFiles, pickFiles, pickFolder } from '../lib/nativeDialogs'
import { formatBytes } from '../lib/formatBytes'
import { formatRelativeTime } from '../lib/formatRelativeTime'
import { Button } from '../components/shared/Button'
import { Modal } from '../components/shared/Modal'
import { ConfirmDialog } from '../components/shared/ConfirmDialog'
import { Popover } from '../components/shared/Popover'
import { PackageImportButton } from '../components/packages/PackageDialogs'
import type { PackageInstallOutcome } from '../api/packages'
import {
  EmptyState,
  ErrorBanner,
  FormField,
  INPUT_CLASS,
  LoadingState,
  PageHeader,
  SearchInput,
  SideCard,
} from '../components/shared/PageChrome'

import styles from './WorkspacePage.module.css'

const DOC_STATUS_ICON: Record<string, string> = {
  pending: 'schedule',
  indexing: 'autorenew',
  ready: 'check_circle',
  failed: 'error',
}

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

function docStatusKey(status: KnowledgeDocument['status']) {
  return `knowledge.doc.status.${status}` as const
}

type QuickAddAction =
  | { kind: 'upload'; accept: string }
  | { kind: 'paths'; directory: boolean }
  | { kind: 'links' }

function AddMenuItem({
  icon,
  label,
  onClick,
}: {
  icon: string
  label: string
  onClick: () => void
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="sw-menu-item flex w-full items-center gap-2.5 px-3 py-2 text-left"
    >
      <span className="material-symbols-outlined text-[17px] text-[var(--color-text-secondary)]">
        {icon}
      </span>
      <span>{label}</span>
    </button>
  )
}

function AddMenuHint({ children }: { children: string }) {
  return (
    <div className="px-3 pb-1 pt-1.5 text-[10px] font-semibold uppercase tracking-widest text-[var(--color-outline)]">
      {children}
    </div>
  )
}

export function KnowledgePage({ selectedId, setSelectedId, onPublished, onInstalled }: {
  onInstalled: (outcome: PackageInstallOutcome) => void
  selectedId: string | null
  setSelectedId: (id: string | null) => void
  onPublished: () => void
}) {
  const t = useTranslation()
  const bases = useKnowledgeBaseStore((s) => s.bases)
  const embedding = useKnowledgeBaseStore((s) => s.embedding)
  const loaded = useKnowledgeBaseStore((s) => s.loaded)
  const loading = useKnowledgeBaseStore((s) => s.loading)
  const error = useKnowledgeBaseStore((s) => s.error)
  const fetchBases = useKnowledgeBaseStore((s) => s.fetch)
  const [creating, setCreating] = useState(false)
  const [quickAdd, setQuickAdd] = useState<QuickAddAction | null>(null)
  const [menuVersion, setMenuVersion] = useState(0)
  const packageImportRef = useRef<(() => void) | null>(null)

  useEffect(() => {
    void fetchBases(true)
  }, [fetchBases])

  const nativeDialogs = canUseNativeDialogs()

  if (selectedId) {
    return (
      <KnowledgeDetailView
        key={selectedId}
        baseId={selectedId}
        onPublished={onPublished}
        onBack={() => setSelectedId(null)}
      />
    )
  }

  return (
    <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-y-auto`}>
      <PageHeader
        icon="menu_book"
        title={t('knowledge.title')}
        subtitle={t('knowledge.subtitle')}
        actions={
          <Popover
            key={menuVersion}
            trigger="click"
            placement="bottom"
            minWidth={236}
            panelClassName="p-1"
            content={
              <div onClick={() => setMenuVersion((value) => value + 1)}>
                <AddMenuItem
                  icon="add"
                  label={t('knowledge.new')}
                  onClick={() => setCreating(true)}
                />
                <div className="my-1 border-t border-[var(--color-border)]" />
                <AddMenuHint>{t('knowledge.addMenu.typeHint')}</AddMenuHint>
                <AddMenuItem
                  icon="description"
                  label={t('knowledge.add.word')}
                  onClick={() => setQuickAdd({ kind: 'upload', accept: '.docx' })}
                />
                <AddMenuItem
                  icon="table_view"
                  label={t('knowledge.add.excel')}
                  onClick={() => setQuickAdd({ kind: 'upload', accept: '.xlsx,.csv,.tsv,.ods' })}
                />
                <AddMenuItem
                  icon="slideshow"
                  label={t('knowledge.add.ppt')}
                  onClick={() => setQuickAdd({ kind: 'upload', accept: '.pptx' })}
                />
                <AddMenuItem
                  icon="markdown"
                  label={t('knowledge.add.markdown')}
                  onClick={() => setQuickAdd({ kind: 'upload', accept: '.md,.markdown' })}
                />
                <AddMenuItem
                  icon="language"
                  label={t('knowledge.add.webpage')}
                  onClick={() => setQuickAdd({ kind: 'upload', accept: '.html,.htm' })}
                />
                <AddMenuItem
                  icon="more_horiz"
                  label={t('knowledge.add.more')}
                  onClick={() => setQuickAdd({ kind: 'upload', accept: '' })}
                />
                <div className="my-1 border-t border-[var(--color-border)]" />
                <AddMenuHint>{t('knowledge.addMenu.contentHint')}</AddMenuHint>
                <AddMenuItem
                  icon="upload_file"
                  label={t('knowledge.add.uploadFiles')}
                  onClick={() => setQuickAdd({ kind: 'upload', accept: '' })}
                />
                {nativeDialogs && (
                  <AddMenuItem
                    icon="folder_open"
                    label={t('knowledge.add.importFiles')}
                    onClick={() => setQuickAdd({ kind: 'paths', directory: false })}
                  />
                )}
                {nativeDialogs && (
                  <AddMenuItem
                    icon="drive_folder_upload"
                    label={t('knowledge.add.importFolder')}
                    onClick={() => setQuickAdd({ kind: 'paths', directory: true })}
                  />
                )}
                <AddMenuItem
                  icon="link"
                  label={t('knowledge.add.webLinks')}
                  onClick={() => setQuickAdd({ kind: 'links' })}
                />
                <div className="my-1 border-t border-[var(--color-border)]" />
                <AddMenuHint>{t('knowledge.addMenu.shareHint')}</AddMenuHint>
                <AddMenuItem
                  icon="inventory_2"
                  label={t('knowledge.add.package')}
                  onClick={() => packageImportRef.current?.()}
                />
              </div>
            }
          >
            <button
              type="button"
              className="inline-flex h-8 items-center justify-center gap-1.5 whitespace-nowrap rounded-[var(--radius-md)] bg-[image:var(--gradient-btn-primary)] px-3 text-[13px] font-medium text-[var(--color-btn-primary-fg)] shadow-[var(--shadow-button-primary)] transition-colors duration-150 hover:bg-[image:var(--gradient-btn-primary-hover)] hover:brightness-105 active:translate-y-[1px]"
            >
              <span className="material-symbols-outlined text-[15px]">add</span>
              {t('knowledge.addMenu')}
            </button>
          </Popover>
        }
      />
      <div className={`${styles.detailGrid} grid gap-4 px-6 pb-6`}>
        <div>
          {!loaded && loading ? (
            <LoadingState />
          ) : error && !loaded ? (
            <ErrorBanner message={error} />
          ) : bases.length === 0 ? (
            <EmptyState
              icon="menu_book"
              title={t('knowledge.empty')}
              hint={t('knowledge.emptyHint')}
              action={
                <Button
                  size="sm"
                  icon={<span className="material-symbols-outlined text-[15px]">add</span>}
                  onClick={() => setCreating(true)}
                >
                  {t('knowledge.new')}
                </Button>
              }
            />
          ) : (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,260px),1fr))] gap-3">
              {bases.map((base) => (
                <div key={base.id} className="relative flex flex-col">
                  <KnowledgeBaseCard base={base} onOpen={() => setSelectedId(base.id)} />
                  <div className="absolute right-2 top-2 flex">
                    <LibraryStar kind="knowledge-base" id={base.id} />
                    <ShareActions kind="knowledge-base" id={base.id} name={base.name} onPublished={onPublished} />
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
        <aside className="space-y-4">
          <SideCard title={t('knowledge.embedding.title')}>
            <EmbeddingStatusBlock status={embedding} />
          </SideCard>
          <EmbeddingSettingsPanel />
        </aside>
      </div>
      {creating && (
        <KnowledgeBaseEditorModal
          base={null}
          onClose={() => setCreating(false)}
          onSaved={(detail) => {
            setCreating(false)
            useKnowledgeBaseStore.getState().upsert(detail.knowledgeBase)
            void fetchBases(true)
            setSelectedId(detail.knowledgeBase.id)
          }}
        />
      )}
      {quickAdd && (
        <KnowledgeQuickAddModal
          action={quickAdd}
          onClose={() => setQuickAdd(null)}
          onDone={(baseId) => {
            setQuickAdd(null)
            void fetchBases(true)
            setSelectedId(baseId)
          }}
        />
      )}
      <PackageImportButton
        hiddenTrigger
        onReady={(open) => {
          packageImportRef.current = open
        }}
        onInstalled={onInstalled}
      />
    </div>
  )
}

function KnowledgeBaseCard({
  base,
  onOpen,
}: {
  base: KnowledgeBaseSummary
  onOpen: () => void
}) {
  const t = useTranslation()
  return (
    <button
      type="button"
      onClick={onOpen}
      className="group flex flex-col gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4 text-left transition-shadow hover:shadow-md"
    >
      <div className="flex items-start gap-2.5 pr-12">
        <span className="flex h-9 w-9 flex-shrink-0 items-center justify-center rounded-lg bg-[var(--color-primary-fixed)] text-[var(--color-brand)]">
          <span className="material-symbols-outlined text-[20px]">menu_book</span>
        </span>
        <div className="min-w-0 flex-1">
          <div className="truncate text-sm font-semibold text-[var(--color-text-primary)]">{base.name}</div>
          <div className="text-[11px] text-[var(--color-text-tertiary)]">
            {t('knowledge.docCount', { count: base.documentCount })}
          </div>
        </div>
        {base.vectorSearch && (
          <span
            title={t('knowledge.vectorBadge')}
            className="rounded bg-[var(--color-surface-container-high)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-secondary)]"
          >
            {t('knowledge.vectorBadge')}
          </span>
        )}
      </div>
      <p className="line-clamp-2 min-h-[2.4em] text-xs text-[var(--color-text-secondary)]">
        {base.description || t('knowledge.noDescription')}
      </p>
      <div className="flex flex-wrap items-center gap-3 text-[11px] text-[var(--color-text-tertiary)]">
        {base.pendingCount > 0 && (
          <span className="flex items-center gap-1 text-[var(--color-warning)]">
            <span className="material-symbols-outlined text-[13px] animate-spin">autorenew</span>
            {t('knowledge.indexingCount', { count: base.pendingCount })}
          </span>
        )}
        {base.failedCount > 0 && (
          <span className="flex items-center gap-1 text-[var(--color-error)]">
            <span className="material-symbols-outlined text-[13px]">error</span>
            {t('knowledge.failedCount', { count: base.failedCount })}
          </span>
        )}
        {base.needsReindex && base.pendingCount === 0 && (
          <span className="flex items-center gap-1 text-[var(--color-warning)]">
            <span className="material-symbols-outlined text-[13px]">sync_problem</span>
            {t('knowledge.needsReindex')}
          </span>
        )}
        {base.updatedAt > 0 && (
          <span className="ml-auto">{formatRelativeTime(base.updatedAt, undefined, 'minute')}</span>
        )}
      </div>
    </button>
  )
}

function EmbeddingStatusBlock({ status }: { status: EmbeddingStatus | null }) {
  const t = useTranslation()
  if (!status) {
    return <span className="text-xs text-[var(--color-text-tertiary)]">{t('common.loading')}</span>
  }
  const sourceKey = `knowledge.embedding.source.${status.source}` as TranslationKey
  const sourceLabel = t(sourceKey)
  return (
    <div className="space-y-2 text-xs">
      <div
        className={`flex items-center gap-1.5 font-medium ${
          status.error
            ? 'text-[var(--color-warning)]'
            : status.enabled
              ? 'text-[var(--color-success)]'
              : 'text-[var(--color-text-tertiary)]'
        }`}
      >
        <span className="material-symbols-outlined text-[16px]">
          {status.error ? 'warning' : status.enabled ? 'check_circle' : 'radio_button_unchecked'}
        </span>
        {status.enabled ? t('knowledge.embedding.enabled') : t('knowledge.embedding.disabled')}
      </div>
      {status.enabled && (
        <dl className="space-y-1 text-[11px] text-[var(--color-text-secondary)]">
          <div className="flex gap-2">
            <dt className="w-20 flex-shrink-0 text-[var(--color-text-tertiary)]">{t('knowledge.embedding.provider')}</dt>
            <dd className="min-w-0 flex-1 truncate">
              {status.provider}
              {status.source !== 'error' && status.source !== 'none' ? ` · ${sourceLabel}` : ''}
            </dd>
          </div>
          <div className="flex gap-2">
            <dt className="w-20 flex-shrink-0 text-[var(--color-text-tertiary)]">{t('knowledge.embedding.model')}</dt>
            <dd className="min-w-0 flex-1 truncate">{status.model}</dd>
          </div>
          <div className="flex gap-2">
            <dt className="w-20 flex-shrink-0 text-[var(--color-text-tertiary)]">{t('knowledge.embedding.dimensions')}</dt>
            <dd>{status.dimensions > 0 ? status.dimensions : t('knowledge.embedding.dimensionsAuto')}</dd>
          </div>
        </dl>
      )}
      {status.error && (
        <div className="rounded-lg border border-[var(--color-warning)]/30 bg-[var(--color-warning)]/8 px-2.5 py-2 text-[11px] leading-relaxed text-[var(--color-warning)]">
          {status.error}
        </div>
      )}
      {!status.enabled && !status.error && (
        <p className="text-[11px] leading-relaxed text-[var(--color-text-tertiary)]">
          {t('knowledge.embedding.disabledHint')}
        </p>
      )}
    </div>
  )
}

function embeddingOptionKey(option: { providerId: string; model: string }): string {
  return `${option.providerId}::${option.model}`
}

function EmbeddingSettingsPanel() {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const fetchBases = useKnowledgeBaseStore((s) => s.fetch)
  const [settings, setSettings] = useState<EmbeddingSettings | null>(null)
  const [selection, setSelection] = useState('auto')
  const [dimensions, setDimensions] = useState('')
  const [saving, setSaving] = useState(false)
  const [testing, setTesting] = useState(false)
  const [testResult, setTestResult] = useState<EmbeddingTestResult | null>(null)
  const [error, setError] = useState<string | null>(null)

  const applySettings = useCallback((next: EmbeddingSettings) => {
    setSettings(next)
    const preference = next.preference
    if (preference.providerId && preference.model) {
      setSelection(embeddingOptionKey({ providerId: preference.providerId, model: preference.model }))
    } else {
      setSelection('auto')
    }
    setDimensions(preference.dimensions ? String(preference.dimensions) : '')
  }, [])

  const reload = useCallback(async () => {
    try {
      applySettings(await knowledgeBasesApi.embeddingSettings())
      setError(null)
    } catch (err) {
      setError(errorText(err))
    }
  }, [applySettings])

  useEffect(() => {
    let cancelled = false
    knowledgeBasesApi
      .embeddingSettings()
      .then((next) => {
        if (!cancelled) applySettings(next)
      })
      .catch((err) => {
        if (!cancelled) setError(errorText(err))
      })
    return () => {
      cancelled = true
    }
  }, [applySettings])

  const options = settings?.options ?? []
  const groups = useMemo(() => {
    const map = new Map<string, { name: string; items: typeof options }>()
    for (const option of options) {
      const existing = map.get(option.providerId)
      if (existing) {
        existing.items.push(option)
      } else {
        map.set(option.providerId, { name: option.providerName, items: [option] })
      }
    }
    return Array.from(map.entries())
  }, [options])
  const selectedOption = options.find((option) => embeddingOptionKey(option) === selection) ?? null

  const buildPatch = (): {
    providerId: string | null
    model: string | null
    dimensions: number | null
  } | null => {
    if (selection !== 'auto' && !selectedOption) {
      setError(t('knowledge.embedding.modelRequired'))
      return null
    }
    let parsedDimensions: number | null = null
    if (dimensions.trim() !== '') {
      const parsed = Number.parseInt(dimensions, 10)
      if (!Number.isFinite(parsed) || parsed <= 0 || parsed > 8192) {
        setError(t('knowledge.embedding.dimensionsInvalid'))
        return null
      }
      parsedDimensions = parsed
    }
    return {
      providerId: selectedOption ? selectedOption.providerId : null,
      model: selectedOption ? selectedOption.model : null,
      dimensions: parsedDimensions,
    }
  }

  const save = async () => {
    const patch = buildPatch()
    if (!patch) return
    setSaving(true)
    setError(null)
    setTestResult(null)
    try {
      const next = await knowledgeBasesApi.updateEmbeddingSettings(patch)
      applySettings(next)
      addToast({ type: 'success', message: t('knowledge.embedding.saved') })
      void fetchBases(true)
    } catch (err) {
      setError(errorText(err))
    } finally {
      setSaving(false)
    }
  }

  const test = async () => {
    const patch = buildPatch()
    if (!patch) return
    setTesting(true)
    setError(null)
    setTestResult(null)
    try {
      const result = await knowledgeBasesApi.testEmbedding(patch)
      setTestResult(result)
      if (result.ok) {
        addToast({
          type: 'success',
          message: t('knowledge.embedding.testOk', {
            provider: result.provider ?? '',
            model: result.model ?? '',
            dimensions: String(result.dimensions ?? 0),
            ms: String(result.latencyMs ?? 0),
          }),
        })
      } else {
        addToast({
          type: 'error',
          message: t('knowledge.embedding.testFailed', { error: result.error ?? '' }),
        })
      }
      void useKnowledgeBaseStore.getState().fetch(true)
    } catch (err) {
      setError(errorText(err))
    } finally {
      setTesting(false)
    }
  }

  return (
    <SideCard title={t('knowledge.embedding.settingsTitle')}>
      <div className="space-y-2.5">
        <div className="flex items-start justify-between gap-2">
          <p className="text-[11px] leading-relaxed text-[var(--color-text-tertiary)]">
            {t('knowledge.embedding.settingsHint')}
          </p>
          <button
            type="button"
            title={t('common.refresh')}
            aria-label={t('common.refresh')}
            onClick={() => void reload()}
            className="flex h-6 w-6 flex-shrink-0 items-center justify-center rounded-md text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
          >
            <span className="material-symbols-outlined text-[15px]">refresh</span>
          </button>
        </div>
        {settings && <EmbeddingStatusBlock status={settings.status} />}
        {settings && options.length === 0 && (
          <div className="space-y-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-2.5">
            <p className="text-[11px] leading-relaxed text-[var(--color-text-tertiary)]">
              {t('knowledge.embedding.noOptions')}
            </p>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => useUIStore.getState().openSettingsOverlay('providers')}
            >
              {t('knowledge.embedding.goProviders')}
            </Button>
          </div>
        )}
        {options.length > 0 && (
          <FormField label={t('knowledge.embedding.sourceLabel')} hint={t('knowledge.embedding.autoHint')} group>
            <select
              className={INPUT_CLASS}
              value={selection}
              onChange={(e) => {
                setSelection(e.target.value)
                setTestResult(null)
              }}
            >
              <option value="auto">{t('knowledge.embedding.auto')}</option>
              {selection !== 'auto' && !selectedOption && (
                <option value={selection}>{settings?.preference.model ?? selection}</option>
              )}
              {groups.map(([providerId, group]) => (
                <optgroup key={providerId} label={group.name}>
                  {group.items.map((option) => (
                    <option key={embeddingOptionKey(option)} value={embeddingOptionKey(option)}>
                      {option.model}
                      {option.dimensions > 0 ? ` (${option.dimensions})` : ''}
                    </option>
                  ))}
                </optgroup>
              ))}
            </select>
          </FormField>
        )}
        <FormField label={t('knowledge.embedding.dimensions')}>
          <input
            className={INPUT_CLASS}
            type="number"
            min={1}
            max={8192}
            value={dimensions}
            placeholder={t('knowledge.embedding.dimensionsAuto')}
            onChange={(e) => setDimensions(e.target.value)}
          />
        </FormField>
        {error && <ErrorBanner message={error} />}
        {testResult && (
          <div
            className={`rounded-lg border px-2.5 py-2 text-[11px] leading-relaxed ${
              testResult.ok
                ? 'border-[var(--color-success)]/30 bg-[var(--color-success)]/8 text-[var(--color-success)]'
                : 'border-[var(--color-error)]/30 bg-[var(--color-error)]/8 text-[var(--color-error)]'
            }`}
          >
            {testResult.ok
              ? t('knowledge.embedding.testOk', {
                  provider: testResult.provider ?? '',
                  model: testResult.model ?? '',
                  dimensions: String(testResult.dimensions ?? 0),
                  ms: String(testResult.latencyMs ?? 0),
                })
              : t('knowledge.embedding.testFailed', { error: testResult.error ?? '' })}
          </div>
        )}
        <div className="flex justify-end gap-2">
          <Button variant="secondary" size="sm" loading={testing} disabled={saving} onClick={() => void test()}>
            {t('knowledge.embedding.test')}
          </Button>
          <Button size="sm" loading={saving} disabled={testing} onClick={() => void save()}>
            {t('common.save')}
          </Button>
        </div>
      </div>
    </SideCard>
  )
}

function KnowledgeDetailView({ baseId, onBack, onPublished }: { baseId: string; onBack: () => void; onPublished: () => void }) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const [detail, setDetail] = useState<KnowledgeBaseDetail | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [editing, setEditing] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [reindexing, setReindexing] = useState(false)
  const [uploading, setUploading] = useState(false)
  const [dragOver, setDragOver] = useState(false)
  const [linkOpen, setLinkOpen] = useState(false)
  const [pendingDocDelete, setPendingDocDelete] = useState<KnowledgeDocument | null>(null)
  const [chunksDoc, setChunksDoc] = useState<KnowledgeDocument | null>(null)
  const [chunks, setChunks] = useState<KnowledgeChunk[] | null>(null)
  const [chunksError, setChunksError] = useState<string | null>(null)
  const [query, setQuery] = useState('')
  const [searching, setSearching] = useState(false)
  const [searchError, setSearchError] = useState<string | null>(null)
  const [hits, setHits] = useState<KnowledgeSearchHit[] | null>(null)
  const [elapsed, setElapsed] = useState(0)
  const fileInputRef = useRef<HTMLInputElement | null>(null)

  const load = useCallback(async (silent = false) => {
    if (!silent) setLoading(true)
    try {
      const next = await knowledgeBasesApi.get(baseId)
      setDetail(next)
      if (!silent) useLibraryVisits.getState().visit('knowledge-base', baseId)
      useKnowledgeBaseStore.getState().upsert(next.knowledgeBase)
      setError(null)
    } catch (err) {
      if (!silent) setError(errorText(err))
    } finally {
      if (!silent) setLoading(false)
    }
  }, [baseId])

  useEffect(() => {
    void load()
  }, [load])

  const pending = useMemo(() => {
    if (!detail) return false
    return (
      detail.knowledgeBase.pendingCount > 0 ||
      detail.documents.some((doc) => doc.status === 'pending' || doc.status === 'indexing')
    )
  }, [detail])

  useEffect(() => {
    if (!pending) return
    const timer = window.setInterval(() => void load(true), 2500)
    return () => window.clearInterval(timer)
  }, [pending, load])

  const reindex = async () => {
    setReindexing(true)
    try {
      const res = await knowledgeBasesApi.reindex(baseId)
      addToast({ type: 'success', message: t('knowledge.reindexQueued', { count: res.queued }) })
      await load(true)
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    } finally {
      setReindexing(false)
    }
  }

  const uploadFiles = async (files: File[]) => {
    if (files.length === 0) return
    setUploading(true)
    try {
      let uploaded = 0
      for (const file of files) {
        try {
          await knowledgeBasesApi.upload(baseId, file)
          uploaded += 1
        } catch (err) {
          addToast({ type: 'error', message: `${file.name}: ${errorText(err)}` })
        }
      }
      if (uploaded > 0) {
        addToast({ type: 'success', message: t('knowledge.uploadDone', { count: uploaded }) })
        await load(true)
      }
    } finally {
      setUploading(false)
    }
  }

  const pickUpload = async () => {
    const files = await chooseBrowserFiles('', true)
    await uploadFiles(files)
  }

  const addPaths = async () => {
    if (!canUseNativeDialogs()) return
    const paths = await pickFiles(t('knowledge.addPaths'))
    if (paths.length === 0) return
    setUploading(true)
    try {
      const res = await knowledgeBasesApi.addPaths(baseId, paths)
      if (res.documents.length > 0) {
        addToast({ type: 'success', message: t('knowledge.uploadDone', { count: res.documents.length }) })
      }
      for (const failure of res.errors) {
        addToast({ type: 'error', message: `${failure.path}: ${failure.error}` })
      }
      await load(true)
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    } finally {
      setUploading(false)
    }
  }

  const removeDocument = async () => {
    if (!pendingDocDelete) return
    const target = pendingDocDelete
    setPendingDocDelete(null)
    try {
      await knowledgeBasesApi.removeDocument(baseId, target.id)
      addToast({ type: 'success', message: t('knowledge.deletedDoc') })
      await load(true)
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    }
  }

  const reindexDocument = async (doc: KnowledgeDocument) => {
    try {
      await knowledgeBasesApi.reindexDocument(baseId, doc.id)
      await load(true)
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    }
  }

  const openChunks = async (doc: KnowledgeDocument) => {
    setChunksDoc(doc)
    setChunks(null)
    setChunksError(null)
    try {
      const res = await knowledgeBasesApi.documentChunks(baseId, doc.id, 60)
      setChunks(res.chunks)
    } catch (err) {
      setChunksError(errorText(err))
    }
  }

  const runSearch = async () => {
    const text = query.trim()
    if (!text) return
    setSearching(true)
    setSearchError(null)
    try {
      const res = await knowledgeBasesApi.search(text, [baseId], 8)
      setHits(res.hits)
      setElapsed(res.elapsedMs)
    } catch (err) {
      setSearchError(errorText(err))
      setHits(null)
    } finally {
      setSearching(false)
    }
  }

  if (loading && !detail) {
    return (
      <div className={`${styles.page} flex min-h-0 flex-1 flex-col`}>
        <PageHeader icon="menu_book" title={t('common.loading')} onBack={onBack} />
        <LoadingState />
      </div>
    )
  }

  if (error && !detail) {
    return (
      <div className={`${styles.page} flex min-h-0 flex-1 flex-col`}>
        <PageHeader icon="menu_book" title={t('knowledge.detailError')} onBack={onBack} />
        <div className="px-6">
          <ErrorBanner message={error} />
        </div>
      </div>
    )
  }

  if (!detail) return null
  const base = detail.knowledgeBase

  const removeBase = async () => {
    try {
      await knowledgeBasesApi.remove(baseId)
      useKnowledgeBaseStore.getState().drop(baseId)
      useLibraryVisits.getState().forget('knowledge-base', baseId)
      addToast({ type: 'success', message: t('knowledge.deleted') })
      setConfirmDelete(false)
      onBack()
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    }
  }

  return (
    <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-y-auto`}>
      <PageHeader
        icon="menu_book"
        title={base.name}
        subtitle={base.description || t('knowledge.noDescription')}
        onBack={onBack}
        actions={
          <>
            <LibraryStar kind="knowledge-base" id={base.id} />
            <ShareActions kind="knowledge-base" id={base.id} name={base.name} onPublished={onPublished} />
            <Button variant="ghost" size="sm" onClick={() => setConfirmDelete(true)}>
              {t('common.delete')}
            </Button>
            <Button variant="secondary" size="sm" onClick={() => setEditing(true)}>
              {t('common.edit')}
            </Button>
            <Button size="sm" loading={reindexing} onClick={() => void reindex()}>
              {t('knowledge.reindex')}
            </Button>
          </>
        }
      />
      <div className={`${styles.detailGrid} grid gap-4 px-6 pb-6`}>
        <div className="min-w-0 space-y-4">
          <section
            onDragOver={(e) => {
              e.preventDefault()
              setDragOver(true)
            }}
            onDragLeave={() => setDragOver(false)}
            onDrop={(e) => {
              e.preventDefault()
              setDragOver(false)
              void uploadFiles(Array.from(e.dataTransfer.files ?? []))
            }}
            className={`rounded-xl border border-dashed p-3 transition-colors ${
              dragOver ? 'border-[var(--color-brand)] bg-[var(--color-primary-fixed)]/40' : 'border-[var(--color-border)]'
            }`}
          >
            <div className="flex flex-wrap items-center gap-2">
              <span className="material-symbols-outlined text-[18px] text-[var(--color-text-tertiary)]">upload_file</span>
              <span className="min-w-0 flex-1 text-xs text-[var(--color-text-secondary)]">
                {t('knowledge.dropHint')}
              </span>
              <input
                ref={fileInputRef}
                type="file"
                multiple
                className="hidden"
                onChange={(e) => {
                  const files = Array.from(e.target.files ?? [])
                  e.target.value = ''
                  void uploadFiles(files)
                }}
              />
              <Button variant="secondary" size="sm" loading={uploading} onClick={() => void pickUpload()}>
                {t('knowledge.upload')}
              </Button>
              {canUseNativeDialogs() && (
                <Button variant="secondary" size="sm" loading={uploading} onClick={() => void addPaths()}>
                  {t('knowledge.addPaths')}
                </Button>
              )}
              <Button variant="secondary" size="sm" onClick={() => setLinkOpen(true)}>
                {t('knowledge.add.webLinks')}
              </Button>
            </div>
            <div className="mt-2 flex flex-wrap gap-3 text-[11px] text-[var(--color-text-tertiary)]">
              <span>{t('knowledge.indexStats', { count: base.chunkCount })}</span>
              <span>{formatBytes(base.totalBytes)}</span>
              {base.needsReindex && (
                <span className="text-[var(--color-warning)]">{t('knowledge.needsReindex')}</span>
              )}
            </div>
          </section>

          <section>
            <div className="mb-2 flex items-center justify-between">
              <h3 className="text-xs font-semibold text-[var(--color-text-primary)]">
                {t('knowledge.documents', { count: detail.documents.length })}
              </h3>
            </div>
            {detail.documents.length === 0 ? (
              <EmptyState icon="description" title={t('knowledge.noDocs')} hint={t('knowledge.noDocsHint')} />
            ) : (
              <div className="overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)]">
                {detail.documents.map((doc) => (
                  <div
                    key={doc.id}
                    className="flex flex-wrap items-center gap-3 border-b border-[var(--color-border)] px-3 py-2.5 last:border-b-0"
                  >
                    <span
                      className={`material-symbols-outlined text-[18px] ${
                        doc.status === 'ready'
                          ? 'text-[var(--color-success)]'
                          : doc.status === 'failed'
                            ? 'text-[var(--color-error)]'
                            : 'text-[var(--color-warning)]'
                      } ${doc.status === 'indexing' ? 'animate-spin' : ''}`}
                    >
                      {DOC_STATUS_ICON[doc.status] ?? 'description'}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-xs font-medium text-[var(--color-text-primary)]" title={doc.name}>
                        {doc.name}
                      </div>
                      <div className="mt-0.5 flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-[10px] text-[var(--color-text-tertiary)]">
                        <span>{t(docStatusKey(doc.status))}</span>
                        <span>{formatBytes(doc.size)}</span>
                        {doc.chunkCount > 0 && (
                          <button
                            type="button"
                            onClick={() => void openChunks(doc)}
                            className="text-[var(--color-brand)] hover:underline"
                          >
                            {t('knowledge.chunkCount', { count: doc.chunkCount })}
                          </button>
                        )}
                        {doc.embedded && <span>{t('knowledge.embedded')}</span>}
                        {doc.sourceUrl && (
                          <a
                            href={doc.sourceUrl}
                            target="_blank"
                            rel="noreferrer"
                            title={doc.sourceUrl}
                            className="max-w-[280px] truncate text-[var(--color-brand)] hover:underline"
                          >
                            {t('knowledge.doc.source')}: {doc.sourceUrl}
                          </a>
                        )}
                        {doc.error && <span className="text-[var(--color-error)]">{doc.error}</span>}
                      </div>
                    </div>
                    <div className="flex items-center gap-1">
                      <button
                        type="button"
                        onClick={() => void reindexDocument(doc)}
                        title={t('knowledge.reindexDoc')}
                        aria-label={t('knowledge.reindexDoc')}
                        className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
                      >
                        <span className="material-symbols-outlined text-[16px]">refresh</span>
                      </button>
                      <button
                        type="button"
                        onClick={() => setPendingDocDelete(doc)}
                        title={t('common.delete')}
                        aria-label={t('common.delete')}
                        className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-error)]"
                      >
                        <span className="material-symbols-outlined text-[16px]">delete</span>
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>

        <aside className="space-y-4">
          <SideCard title={t('knowledge.search.title')}>
            <div className="space-y-2">
              <SearchInput
                value={query}
                onChange={setQuery}
                placeholder={t('knowledge.search.placeholder')}
              />
              <div className="flex justify-end">
                <Button size="sm" loading={searching} disabled={!query.trim()} onClick={() => void runSearch()}>
                  {t('knowledge.search.run')}
                </Button>
              </div>
              {searchError && <ErrorBanner message={searchError} />}
              {hits !== null && (
                <div className="space-y-2">
                  <div className="text-[11px] text-[var(--color-text-tertiary)]">
                    {t('knowledge.search.summary', { count: hits.length, ms: elapsed })}
                  </div>
                  {hits.length === 0 ? (
                    <p className="text-xs text-[var(--color-text-tertiary)]">{t('knowledge.search.empty')}</p>
                  ) : (
                    hits.map((hit, index) => (
                      <div
                        key={`${hit.documentId}-${hit.chunkIndex}-${index}`}
                        className="rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-2.5"
                      >
                        <div className="flex items-center gap-1.5 text-[11px] font-medium text-[var(--color-text-primary)]">
                          <span className="min-w-0 flex-1 truncate">{hit.documentName}</span>
                          <span className="flex-shrink-0 text-[10px] text-[var(--color-text-tertiary)]">
                            {hit.score.toFixed(3)}
                          </span>
                        </div>
                        {hit.heading && (
                          <div className="mt-0.5 truncate text-[10px] text-[var(--color-text-secondary)]">{hit.heading}</div>
                        )}
                        <p className="mt-1 line-clamp-4 text-[11px] leading-relaxed text-[var(--color-text-secondary)]">
                          {hit.text}
                        </p>
                      </div>
                    ))
                  )}
                </div>
              )}
            </div>
          </SideCard>
          <SideCard title={t('knowledge.about')}>
            <dl className="space-y-1.5 text-[11px]">
              <InfoRow label={t('knowledge.field.vectorSearch')} value={base.vectorSearch ? t('common.enable') : t('common.disable')} />
              <InfoRow label={t('knowledge.field.chunkTokens')} value={String(base.chunkTokens)} />
              <InfoRow label={t('knowledge.embedding.dimensions')} value={String(useKnowledgeBaseStore.getState().embedding?.dimensions ?? '—')} />
              <InfoRow label={t('knowledge.detail.updated')} value={formatRelativeTime(base.updatedAt, undefined, 'minute')} />
            </dl>
          </SideCard>
        </aside>
      </div>

      {editing && (
        <KnowledgeBaseEditorModal
          base={base}
          onClose={() => setEditing(false)}
          onSaved={(next) => {
            setEditing(false)
            setDetail(next)
            useKnowledgeBaseStore.getState().upsert(next.knowledgeBase)
            addToast({ type: 'success', message: t('knowledge.saved') })
          }}
        />
      )}

      {linkOpen && (
        <KnowledgeQuickAddModal
          action={{ kind: 'links' }}
          fixedBaseId={baseId}
          onClose={() => setLinkOpen(false)}
          onDone={() => {
            setLinkOpen(false)
            void load(true)
          }}
        />
      )}

      <ConfirmDialog
        open={confirmDelete}
        onClose={() => setConfirmDelete(false)}
        onConfirm={removeBase}
        title={t('knowledge.deleteTitle')}
        body={t('knowledge.deleteBody', { name: base.name })}
        confirmLabel={t('common.delete')}
        cancelLabel={t('common.cancel')}
      />

      <ConfirmDialog
        open={pendingDocDelete !== null}
        onClose={() => setPendingDocDelete(null)}
        onConfirm={removeDocument}
        title={t('knowledge.doc.deleteTitle')}
        body={t('knowledge.doc.deleteBody', { name: pendingDocDelete?.name ?? '' })}
        confirmLabel={t('common.delete')}
        cancelLabel={t('common.cancel')}
      />

      {chunksDoc && (
        <Modal
          open
          onClose={() => setChunksDoc(null)}
          title={t('knowledge.doc.chunksTitle', { name: chunksDoc.name })}
          width={720}
          footer={
            <Button variant="secondary" onClick={() => setChunksDoc(null)}>
              {t('common.close')}
            </Button>
          }
        >
          <div className="space-y-2">
            {chunksError ? (
              <ErrorBanner message={chunksError} />
            ) : chunks === null ? (
              <LoadingState />
            ) : chunks.length === 0 ? (
              <p className="text-xs text-[var(--color-text-tertiary)]">{t('knowledge.doc.noChunks')}</p>
            ) : (
              chunks.map((chunk) => (
                <div
                  key={chunk.index}
                  className="rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-3"
                >
                  <div className="mb-1 flex items-center gap-2 text-[11px] text-[var(--color-text-tertiary)]">
                    <span>#{chunk.index + 1}</span>
                    {chunk.heading && <span className="truncate font-medium text-[var(--color-text-secondary)]">{chunk.heading}</span>}
                  </div>
                  <p className="whitespace-pre-wrap text-xs leading-relaxed text-[var(--color-text-primary)]">{chunk.text}</p>
                </div>
              ))
            )}
          </div>
        </Modal>
      )}
    </div>
  )
}

function InfoRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-start gap-2">
      <dt className="w-20 flex-shrink-0 text-[var(--color-text-tertiary)]">{label}</dt>
      <dd className="min-w-0 flex-1 text-[var(--color-text-primary)] [overflow-wrap:anywhere]">{value}</dd>
    </div>
  )
}

function KnowledgeQuickAddModal({
  action,
  fixedBaseId,
  onClose,
  onDone,
}: {
  action: QuickAddAction
  fixedBaseId?: string
  onClose: () => void
  onDone: (baseId: string) => void
}) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const bases = useKnowledgeBaseStore((s) => s.bases)
  const [target, setTarget] = useState(() => fixedBaseId ?? bases[0]?.id ?? '__new__')
  const [createdId, setCreatedId] = useState<string | null>(null)
  const [name, setName] = useState('')
  const [description, setDescription] = useState('')
  const [files, setFiles] = useState<File[]>([])
  const [paths, setPaths] = useState<string[]>([])
  const [linksText, setLinksText] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [failures, setFailures] = useState<string[]>([])
  const creatingNew = !fixedBaseId && target === '__new__'
  const fixedBase = fixedBaseId ? bases.find((base) => base.id === fixedBaseId) : undefined

  const pickUploadFiles = async () => {
    const selected = await chooseBrowserFiles(action.kind === 'upload' ? action.accept : '', true)
    if (selected.length > 0) setFiles(selected)
  }

  const pickLocalPaths = async () => {
    if (!canUseNativeDialogs()) return
    if (action.kind !== 'paths') return
    const selected = action.directory
      ? await pickFolder(t('knowledge.quickAdd.chooseFolder'))
      : await pickFiles(t('knowledge.quickAdd.chooseFiles'))
    if (!selected) return
    const list = Array.isArray(selected) ? selected : [selected]
    setPaths((current) => Array.from(new Set([...current, ...list])))
  }

  const submit = async () => {
    setError(null)
    setFailures([])
    const urls =
      action.kind === 'links'
        ? linksText
            .split(/[\n,，]+/)
            .map((value) => value.trim())
            .filter(Boolean)
        : []
    if (action.kind === 'upload' && files.length === 0) {
      setError(t('knowledge.quickAdd.filesRequired'))
      return
    }
    if (action.kind === 'paths' && paths.length === 0) {
      setError(t('knowledge.quickAdd.pathsRequired'))
      return
    }
    if (action.kind === 'links' && urls.length === 0) {
      setError(t('knowledge.quickAdd.linksRequired'))
      return
    }
    if (creatingNew && !createdId && !name.trim()) {
      setError(t('knowledge.nameRequired'))
      return
    }
    setBusy(true)
    try {
      let baseId = fixedBaseId ?? createdId ?? (creatingNew ? '' : target)
      if (!baseId) {
        const detail = await knowledgeBasesApi.create(name.trim(), description)
        baseId = detail.knowledgeBase.id
        setCreatedId(baseId)
        useKnowledgeBaseStore.getState().upsert(detail.knowledgeBase)
      }
      let added = 0
      const failed: string[] = []
      if (action.kind === 'upload') {
        for (const file of files) {
          try {
            await knowledgeBasesApi.upload(baseId, file)
            added += 1
          } catch (err) {
            failed.push(`${file.name}: ${errorText(err)}`)
          }
        }
      } else if (action.kind === 'paths') {
        const res = await knowledgeBasesApi.addPaths(baseId, paths)
        added = res.documents.length
        failed.push(...res.errors.map((entry) => `${entry.path}: ${entry.error}`))
      } else {
        const res = await knowledgeBasesApi.addLinks(baseId, urls)
        added = res.documents.length
        failed.push(...res.errors.map((entry) => `${entry.url}: ${entry.error}`))
      }
      await useKnowledgeBaseStore.getState().fetch(true)
      if (added === 0 && failed.length > 0) {
        setFailures(failed)
        setError(t('knowledge.quickAdd.failed'))
        return
      }
      addToast({
        type: 'success',
        message:
          failed.length > 0
            ? t('knowledge.quickAdd.addedPartial', { count: added, failed: failed.length })
            : t('knowledge.quickAdd.added', { count: added }),
      })
      for (const failure of failed) addToast({ type: 'error', message: failure })
      onDone(baseId)
    } catch (err) {
      setError(errorText(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal
      open
      onClose={busy ? () => {} : onClose}
      title={t('knowledge.quickAdd.title')}
      width={560}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={busy}>
            {t('common.cancel')}
          </Button>
          <Button onClick={() => void submit()} loading={busy}>
            {t('knowledge.quickAdd.submit')}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        {fixedBaseId ? (
          <FormField label={t('knowledge.quickAdd.target')}>
            <div className="rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2 text-xs text-[var(--color-text-primary)]">
              {fixedBase?.name ?? fixedBaseId}
            </div>
          </FormField>
        ) : (
          <FormField label={t('knowledge.quickAdd.target')}>
            <select
              className={INPUT_CLASS}
              value={target}
              onChange={(e) => {
                setTarget(e.target.value)
                setCreatedId(null)
              }}
            >
              {bases.map((base) => (
                <option key={base.id} value={base.id}>
                  {base.name}
                </option>
              ))}
              <option value="__new__">{t('knowledge.quickAdd.newTarget')}</option>
            </select>
          </FormField>
        )}

        {creatingNew && !createdId && (
          <>
            <FormField label={t('knowledge.field.name')}>
              <input
                className={INPUT_CLASS}
                value={name}
                maxLength={80}
                onChange={(e) => setName(e.target.value)}
                placeholder={t('knowledge.field.namePlaceholder')}
              />
            </FormField>
            <FormField label={t('knowledge.field.description')}>
              <textarea
                className={`${INPUT_CLASS} min-h-[64px]`}
                value={description}
                maxLength={500}
                onChange={(e) => setDescription(e.target.value)}
              />
            </FormField>
          </>
        )}

        {action.kind === 'upload' && (
          <div className="space-y-2">
            <p className="text-[11px] leading-relaxed text-[var(--color-text-tertiary)]">
              {t('knowledge.quickAdd.filesHint')}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <Button variant="secondary" size="sm" onClick={() => void pickUploadFiles()}>
                {t('knowledge.quickAdd.chooseFiles')}
              </Button>
              {files.length > 0 && (
                <span className="text-[11px] text-[var(--color-text-secondary)]">
                  {t('knowledge.quickAdd.filesSelected', { count: files.length })}
                </span>
              )}
            </div>
            {files.length > 0 && (
              <p className="max-h-20 overflow-y-auto break-all rounded-lg bg-[var(--color-surface-container-low)] px-2.5 py-2 text-[11px] text-[var(--color-text-tertiary)]">
                {files.map((file) => file.name).join('、')}
              </p>
            )}
          </div>
        )}

        {action.kind === 'paths' && (
          <div className="space-y-2">
            <p className="text-[11px] leading-relaxed text-[var(--color-text-tertiary)]">
              {t('knowledge.quickAdd.pathsHint')}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <Button variant="secondary" size="sm" onClick={() => void pickLocalPaths()}>
                {action.directory
                  ? t('knowledge.quickAdd.chooseFolder')
                  : t('knowledge.quickAdd.chooseFiles')}
              </Button>
              {paths.length > 0 && (
                <span className="text-[11px] text-[var(--color-text-secondary)]">
                  {t('knowledge.quickAdd.pathsSelected', { count: paths.length })}
                </span>
              )}
            </div>
            {paths.length > 0 && (
              <p className="max-h-20 overflow-y-auto break-all rounded-lg bg-[var(--color-surface-container-low)] px-2.5 py-2 text-[11px] text-[var(--color-text-tertiary)]">
                {paths.join('、')}
              </p>
            )}
          </div>
        )}

        {action.kind === 'links' && (
          <FormField label={t('knowledge.quickAdd.linksLabel')} hint={t('knowledge.quickAdd.linksHint')} group>
            <textarea
              className={`${INPUT_CLASS} min-h-[140px] font-mono`}
              value={linksText}
              onChange={(e) => setLinksText(e.target.value)}
              placeholder={t('knowledge.quickAdd.linksPlaceholder')}
            />
          </FormField>
        )}

        {error && <ErrorBanner message={error} />}
        {failures.length > 0 && (
          <div className="max-h-28 overflow-y-auto rounded-lg border border-[var(--color-error)]/30 bg-[var(--color-error)]/5 px-2.5 py-2 text-[11px] text-[var(--color-error)]">
            {failures.map((failure, index) => (
              <div key={`${failure}-${index}`} className="break-all">
                {failure}
              </div>
            ))}
          </div>
        )}
      </div>
    </Modal>
  )
}

function KnowledgeBaseEditorModal({
  base,
  onClose,
  onSaved,
}: {
  base: KnowledgeBaseSummary | null
  onClose: () => void
  onSaved: (detail: KnowledgeBaseDetail) => void
}) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const [name, setName] = useState(base?.name ?? '')
  const [description, setDescription] = useState(base?.description ?? '')
  const [vectorSearch, setVectorSearch] = useState(base?.vectorSearch ?? true)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const save = async () => {
    if (!name.trim()) {
      setError(t('knowledge.nameRequired'))
      return
    }
    setSaving(true)
    setError(null)
    try {
      const detail = base
        ? await knowledgeBasesApi.update(base.id, {
            name: name.trim(),
            description,
            vectorSearch,
          })
        : await knowledgeBasesApi.create(name.trim(), description)
      addToast({ type: 'success', message: t('knowledge.saved') })
      onSaved(detail)
    } catch (err) {
      setError(errorText(err))
    } finally {
      setSaving(false)
    }
  }

  return (
    <Modal
      open
      onClose={saving ? () => {} : onClose}
      title={base ? t('knowledge.editTitle') : t('knowledge.createTitle')}
      width={520}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={saving}>
            {t('common.cancel')}
          </Button>
          <Button onClick={() => void save()} loading={saving}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <FormField label={t('knowledge.field.name')}>
          <input
            className={INPUT_CLASS}
            value={name}
            maxLength={80}
            onChange={(e) => setName(e.target.value)}
            placeholder={t('knowledge.field.namePlaceholder')}
          />
        </FormField>
        <FormField label={t('knowledge.field.description')}>
          <textarea
            className={`${INPUT_CLASS} min-h-[80px]`}
            value={description}
            maxLength={500}
            onChange={(e) => setDescription(e.target.value)}
          />
        </FormField>
        {base && (
          <FormField label={t('knowledge.field.vectorSearch')} hint={t('knowledge.field.vectorSearchHint')} group>
            <label className="flex items-center gap-2 text-xs text-[var(--color-text-secondary)]">
              <input
                type="checkbox"
                checked={vectorSearch}
                onChange={(e) => setVectorSearch(e.target.checked)}
              />
              {t('knowledge.field.vectorSearchHint')}
            </label>
          </FormField>
        )}
        {error && <ErrorBanner message={error} />}
      </div>
    </Modal>
  )
}
