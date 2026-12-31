// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useMemo, useState } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from '../i18n'
import {
  absoluteLibraryUrl,
  libraryApi,
  type LibraryPreviewResponse,
} from '../api/library'
import { useUIStore } from '../stores/uiStore'
import { useTabStore } from '../stores/tabStore'
import { usePageFocus } from '../lib/navigation'
import { fillComposer } from '../lib/composerBus'
import { makeRefToken } from '../components/chat/composerRefs'
import { downloadBlob } from '../lib/nativeDialogs'
import { formatBytes } from '../lib/formatBytes'
import { formatRelativeTime } from '../lib/formatRelativeTime'
import { useDockSuspend } from '../hooks/useDockSuspend'
import { Button } from '../components/shared/Button'
import { ConfirmDialog } from '../components/shared/ConfirmDialog'
import { LibraryShares, ShareActions } from '../components/packages/LibraryShares'
import { LibraryStar, useLibraryVisits } from '../components/library/LibraryVisits'
import { useSettingsStore } from '../stores/settingsStore'
import { useKnowledgeBaseStore } from '../stores/knowledgeBaseStore'
import { KnowledgePage } from './KnowledgePage'
import type { PackageInstallOutcome } from '../api/packages'
import {
  EmptyState,
  ErrorBanner,
  INPUT_CLASS,
  LoadingState,
  PageHeader,
  SearchInput,
} from '../components/shared/PageChrome'
import { libraryKindIcon } from '../components/library/LibraryThumb'
import styles from './WorkspacePage.module.css'
import { LibraryPreviewBody } from '../components/library/LibraryPreview'

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

type Section = 'recent' | 'received' | 'favorites' | 'knowledge' | 'published'

export function LibraryPage({ initialPage = 'library' }: { initialPage?: 'knowledge' | 'library' }) {
  const t = useTranslation()
  const zh = useSettingsStore((s) => s.locale === 'zh')
  const addToast = useUIStore((s) => s.addToast)
  const [section, setSection] = useState<Section>(initialPage === 'knowledge' ? 'knowledge' : 'recent')
  const [baseId, setBaseId] = useState<string | null>(null)
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [revision, setRevision] = useState(0)
  const select = (next: Section) => {
    setSection(next)
    setSelectedId(null)
    setBaseId(null)
  }
  const openBase = (id: string) => {
    select('knowledge')
    setBaseId(id)
  }
  usePageFocus('knowledge', (id) => (id ? openBase(id) : select('knowledge')))
  usePageFocus('library', (id) => {
    if (id) setSelectedId(id)
  })
  const installed = (outcome: PackageInstallOutcome) => {
    if (outcome.kind === 'knowledge-base') {
      void useKnowledgeBaseStore.getState().fetch(true)
      openBase(outcome.id)
    } else if (outcome.kind === 'collection') {
      addToast({
        type: 'success',
        message: zh ? `已安装合集「${outcome.name}」。` : `Collection “${outcome.name}” installed.`,
      })
    }
  }
  const published = () => select('published')
  const sections = [
    ['recent', 'history', zh ? '最近访问' : 'Recently visited'],
    ['knowledge', 'menu_book', t('knowledge.title')],
    ['published', 'outbox', zh ? '已发布' : 'Published'],
    ['received', 'group', zh ? '与我共享' : 'Shared with me'],
    ['favorites', 'star', zh ? '我的收藏' : 'My favorites'],
  ] as const
  return (
    <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-hidden`}>
      <nav
        aria-label={t('library.title')}
        className="flex shrink-0 items-center gap-1 overflow-x-auto border-b border-[var(--color-border)] px-5 py-3"
      >
        <h1 className="mr-4 shrink-0 text-base font-semibold">{t('library.title')}</h1>
        {sections.map(([key, icon, label]) => (
          <button
            type="button"
            key={key}
            aria-current={section === key ? 'page' : undefined}
            onClick={() => {
              select(key)
              setRevision((value) => value + 1)
            }}
            className={`flex shrink-0 items-center gap-1.5 rounded-lg px-3 py-2 text-[13px] ${
              section === key
                ? 'bg-[var(--color-primary-fixed)] font-medium text-[var(--color-brand)]'
                : 'text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
            }`}
          >
            <span className="material-symbols-outlined text-[17px]">{icon}</span>
            {label}
          </button>
        ))}
      </nav>
      {section === 'knowledge' ? (
        <KnowledgePage
          selectedId={baseId}
          setSelectedId={setBaseId}
          onPublished={published}
          onInstalled={installed}
        />
      ) : section === 'received' || section === 'published' ? (
        <LibraryShares key={`${section}:${revision}`} direction={section} onInstalled={installed} />
      ) : (
        <KnowledgeActivity
          key={`${section}:${revision}`}
          section={section}
          onOpenBase={openBase}
          onPublished={published}
          onShowKnowledge={() => select('knowledge')}
        />
      )}
      {selectedId && (
        <LibraryItemDrawer
          key={selectedId}
          itemId={selectedId}
          onClose={() => setSelectedId(null)}
        />
      )}
    </div>
  )
}

function KnowledgeActivity({
  section,
  onOpenBase,
  onPublished,
  onShowKnowledge,
}: {
  section: 'recent' | 'favorites'
  onOpenBase: (id: string) => void
  onPublished: () => void
  onShowKnowledge: () => void
}) {
  const t = useTranslation()
  const zh = useSettingsStore((s) => s.locale === 'zh')
  const bases = useKnowledgeBaseStore((s) => s.bases)
  const loading = useKnowledgeBaseStore((s) => s.loading)
  const error = useKnowledgeBaseStore((s) => s.error)
  const fetchBases = useKnowledgeBaseStore((s) => s.fetch)
  const visits = useLibraryVisits((s) => s.recent)
  const stars = useLibraryVisits((s) => s.stars)
  const [query, setQuery] = useState('')
  const recent = section === 'recent'

  useEffect(() => {
    void fetchBases()
  }, [fetchBases])

  const entries = useMemo(() => {
    if (recent) {
      return visits
        .filter((entry) => entry.kind === 'knowledge-base')
        .map((entry) => ({ id: entry.id, at: entry.at }))
    }
    return stars
      .filter((key) => key.startsWith('knowledge-base:'))
      .map((key) => ({ id: key.slice('knowledge-base:'.length), at: 0 }))
  }, [recent, visits, stars])

  const needle = query.trim().toLocaleLowerCase()
  const rows = entries
    .map(({ id, at }) => {
      const base = bases.find((entry) => entry.id === id)
      if (!base) return null
      if (
        needle &&
        !base.name.toLocaleLowerCase().includes(needle) &&
        !base.description.toLocaleLowerCase().includes(needle)
      ) {
        return null
      }
      return (
        <div
          key={`${id}:${at}`}
          className="flex items-center gap-2 border-b border-[var(--color-border)] px-2 py-2 hover:bg-[var(--color-surface-hover)]"
        >
          <button
            type="button"
            onClick={() => onOpenBase(base.id)}
            className="flex min-w-0 flex-1 items-center gap-3 text-left"
          >
            <span className="material-symbols-outlined flex h-10 w-10 shrink-0 items-center justify-center rounded-lg bg-[var(--color-primary-fixed)] text-[var(--color-brand)]">
              menu_book
            </span>
            <span className="min-w-0 flex-1">
              <span className="block truncate text-[13px] font-medium">{base.name}</span>
              <span className="block truncate text-xs text-[var(--color-text-tertiary)]">
                {base.description || t('knowledge.docCount', { count: base.documentCount })}
              </span>
            </span>
            {at > 0 && (
              <time
                title={new Date(at).toLocaleString()}
                className="text-xs text-[var(--color-text-tertiary)]"
              >
                {formatRelativeTime(at)}
              </time>
            )}
          </button>
          <LibraryStar kind="knowledge-base" id={base.id} />
          <ShareActions kind="knowledge-base" id={base.id} name={base.name} onPublished={onPublished} />
        </div>
      )
    })
    .filter(Boolean)

  const title = recent ? (zh ? '最近访问' : 'Recently visited') : zh ? '我的收藏' : 'My favorites'
  const emptyTitle = needle
    ? t('library.noMatch')
    : recent
      ? zh
        ? '暂无访问记录'
        : 'No recent visits'
      : zh
        ? '暂无收藏'
        : 'No favorites yet'
  const emptyHint = recent
    ? zh
      ? '打开知识库后会显示在这里。'
      : 'Open a knowledge base to see it here.'
    : zh
      ? '点击星标收藏知识库。'
      : 'Star a knowledge base to keep it here.'

  return (
    <section className="flex min-h-0 flex-1 flex-col overflow-hidden">
      <PageHeader
        icon={recent ? 'history' : 'star'}
        title={title}
        actions={
          <SearchInput
            value={query}
            onChange={setQuery}
            placeholder={t('library.search')}
            className="w-56"
          />
        }
      />
      <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-8">
        {rows}
        {error && bases.length === 0 ? (
          <ErrorBanner message={error} />
        ) : loading && bases.length === 0 ? (
          <LoadingState />
        ) : rows.length === 0 ? (
          <EmptyState
            icon={recent ? 'history' : 'star'}
            title={emptyTitle}
            hint={emptyHint}
            action={
              needle ? undefined : (
                <Button size="sm" onClick={onShowKnowledge}>
                  {t('knowledge.title')}
                </Button>
              )
            }
          />
        ) : null}
      </div>
    </section>
  )
}

function LibraryItemDrawer({
  itemId,
  onClose,
}: {
  itemId: string
  onClose: () => void
}) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const [data, setData] = useState<LibraryPreviewResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const [tagsText, setTagsText] = useState('')
  const [savingTags, setSavingTags] = useState(false)
  useDockSuspend(true)

  const load = useCallback(async () => {
    setLoading(true)
    try {
      const next = await libraryApi.preview(itemId)
      setData(next)
      useLibraryVisits.getState().visit('item', next.item.id)
      setTagsText(next.item.tags.join(', '))
      setError(null)
    } catch (err) {
      setError(errorText(err))
    } finally {
      setLoading(false)
    }
  }, [itemId])

  useEffect(() => {
    void load()
  }, [load])

  const item = data?.item ?? null

  const quote = () => {
    if (!item) return
    const ref = item.path ? `${makeRefToken(item.title || item.fileName, item.path)} ` : `${item.title} `
    fillComposer(ref)
    addToast({ type: 'success', message: t('library.quoted') })
    useTabStore.getState().showHome()
    onClose()
  }

  const openWithSystem = async (reveal: boolean) => {
    if (!item) return
    try {
      await libraryApi.open(item.id, reveal)
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    }
  }

  const download = async () => {
    if (!item) return
    try {
      const { url } = await libraryApi.fileUrl(item.id)
      const absolute = absoluteLibraryUrl(url)
      if (!absolute) throw new Error(t('library.preview.unsupported'))
      const res = await fetch(absolute)
      if (!res.ok) throw new Error(`HTTP ${res.status}`)
      downloadBlob(await res.blob(), item.fileName || item.title || 'library-item')
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    }
  }

  const saveTags = async () => {
    if (!item) return
    setSavingTags(true)
    try {
      const tags = tagsText
        .split(/[,，]/)
        .map((entry) => entry.trim())
        .filter(Boolean)
      const { item: updated } = await libraryApi.update(item.id, { tags })
      setData((current) => (current ? { ...current, item: updated } : current))
      setTagsText(updated.tags.join(', '))
      addToast({ type: 'success', message: t('library.tagsSaved') })
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    } finally {
      setSavingTags(false)
    }
  }

  const removeItem = async () => {
    if (!item) return
    setDeleting(true)
    try {
      await libraryApi.remove(item.id)
      useLibraryVisits.getState().forget('item', item.id)
      setConfirmDelete(false)
      addToast({ type: 'success', message: t('library.deleted') })
      onClose()
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    } finally {
      setDeleting(false)
    }
  }

  return createPortal(
    <div className="fixed inset-0 z-[9000] flex justify-end">
      <div className="absolute inset-0 bg-black/35" onClick={onClose} />
      <div
        className={`${styles.surface} relative flex h-full w-full max-w-[760px] flex-col border-l border-[var(--color-border)] bg-[var(--color-surface)] shadow-2xl`}
      >
        <div className="flex flex-shrink-0 items-start gap-3 border-b border-[var(--color-border)] px-5 py-4">
          <span className="flex h-9 w-9 flex-shrink-0 items-center justify-center rounded-xl bg-[var(--color-surface-container-high)] text-[var(--color-text-secondary)]">
            <span className="material-symbols-outlined text-[20px]">
              {item ? libraryKindIcon(item.kind) : 'photo_library'}
            </span>
          </span>
          <div className="min-w-0 flex-1">
            <h2 className="truncate text-sm font-bold text-[var(--color-text-primary)]">
              {item?.title ?? t('common.loading')}
            </h2>
            <div className="mt-0.5 flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-[11px] text-[var(--color-text-tertiary)]">
              {item && <span>{t(`library.kind.${item.kind}`)}</span>}
              {item && <span>{formatBytes(item.size)}</span>}
              {item && (
                <span>
                  {item.origin === 'generated' ? t('library.origin.generated') : t('library.origin.upload')}
                </span>
              )}
              {item?.favorite && (
                <span className="text-[var(--color-warning)]">{t('library.favorite')}</span>
              )}
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={t('common.close')}
            className="flex h-8 w-8 flex-shrink-0 items-center justify-center rounded-full text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
          >
            <span className="material-symbols-outlined text-[18px]">close</span>
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-2 border-b border-[var(--color-border)] px-5 py-2.5">
          <Button size="sm" onClick={quote} disabled={!item}>
            {t('library.action.quote')}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void openWithSystem(false)}
            disabled={!item?.exists}
          >
            {t('library.action.open')}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void openWithSystem(true)}
            disabled={!item?.exists}
          >
            {t('library.action.reveal')}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void download()}
            disabled={!item?.exists}
          >
            {t('library.action.export')}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            className="ml-auto"
            onClick={() => setConfirmDelete(true)}
            disabled={!item}
          >
            {t('common.delete')}
          </Button>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
          {loading && !data ? (
            <LoadingState />
          ) : error ? (
            <ErrorBanner message={error} />
          ) : data ? (
            <div className="space-y-4">
              {item && !item.exists && (
                <div className="rounded-lg border border-[var(--color-warning)]/30 bg-[var(--color-warning)]/8 px-3 py-2 text-xs text-[var(--color-warning)]">
                  {t('library.missingHint')}
                </div>
              )}
              <div data-workspace-preview>
                <LibraryPreviewBody data={data} />
              </div>
              {item && (
                <>
                  <section className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-3">
                    <dl className="grid gap-2 text-xs sm:grid-cols-2">
                      <InfoPair label={t('library.field.fileName')} value={item.fileName} />
                      <InfoPair label={t('library.field.size')} value={formatBytes(item.size)} />
                      <InfoPair
                        label={t('library.field.created')}
                        value={formatRelativeTime(item.createdAt, undefined, 'minute')}
                      />
                      <InfoPair
                        label={t('library.field.updated')}
                        value={formatRelativeTime(item.updatedAt, undefined, 'minute')}
                      />
                      <InfoPair label={t('library.field.tool')} value={item.tool || '—'} />
                      <InfoPair label={t('library.field.path')} value={item.path} />
                    </dl>
                    {item.prompt && (
                      <div className="mt-2 rounded-lg bg-[var(--color-surface)] p-2.5">
                        <div className="mb-1 text-[10px] font-semibold uppercase tracking-widest text-[var(--color-outline)]">
                          {t('library.field.prompt')}
                        </div>
                        <p className="whitespace-pre-wrap text-[11px] leading-relaxed text-[var(--color-text-secondary)]">
                          {item.prompt}
                        </p>
                      </div>
                    )}
                  </section>

                  <section>
                    <div className="mb-1.5 text-[10px] font-bold uppercase tracking-widest text-[var(--color-outline)]">
                      {t('library.field.tags')}
                    </div>
                    <div className="flex items-center gap-2">
                      <input
                        className={INPUT_CLASS}
                        value={tagsText}
                        onChange={(e) => setTagsText(e.target.value)}
                        placeholder={t('library.tagsPlaceholder')}
                      />
                      <Button variant="secondary" size="sm" loading={savingTags} onClick={() => void saveTags()}>
                        {t('common.save')}
                      </Button>
                    </div>
                  </section>
                </>
              )}
            </div>
          ) : null}
        </div>
      </div>
      <ConfirmDialog
        open={confirmDelete}
        onClose={() => setConfirmDelete(false)}
        onConfirm={removeItem}
        title={t('library.deleteTitle')}
        body={t('library.deleteBody', { name: item?.title ?? '' })}
        confirmLabel={t('common.delete')}
        cancelLabel={t('common.cancel')}
        loading={deleting}
      />
    </div>,
    document.body,
  )
}

function InfoPair({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex min-w-0 items-start gap-2">
      <dt className="w-16 flex-shrink-0 text-[var(--color-text-tertiary)]">{label}</dt>
      <dd className="min-w-0 flex-1 text-[var(--color-text-primary)] [overflow-wrap:anywhere]">{value}</dd>
    </div>
  )
}
