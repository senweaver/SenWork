// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from '../i18n'
import { skillsApi, type SkillMarketIconMeta, type SkillMarketItem, type SkillStageReport } from '../api/skills'
import { packagesApi, type ConflictMode, type SkillAudit } from '../api/packages'
import { useSkillStore } from '../stores/skillStore'
import { useSessionStore } from '../stores/sessionStore'
import { useTabStore } from '../stores/tabStore'
import { useChatStore } from '../stores/chatStore'
import { useUIStore } from '../stores/uiStore'
import { usePageFocus } from '../lib/navigation'
import {
  canUseNativeDialogs,
  chooseBrowserFiles,
  pickFiles,
  pickFolder,
} from '../lib/nativeDialogs'
import { useDockSuspend } from '../hooks/useDockSuspend'
import { normalizeSkillIdentity } from '../utils/skillIdentity'
import { Button } from '../components/shared/Button'
import { Modal } from '../components/shared/Modal'
import { SkillDetail } from '../components/skills/SkillDetail'
import { SkillList } from '../components/skills/SkillList'
import { SkillMarket } from '../components/skills/SkillMarket'
import { exportPackage, PackageImportButton } from '../components/packages/PackageDialogs'
import {
  ErrorBanner,
  FormField,
  INPUT_CLASS,
  PageHeader,
  SearchInput,
  Segmented,
} from '../components/shared/PageChrome'
import styles from './WorkspacePage.module.css'
type InstallSource = 'folder' | 'archive' | 'url'
type SkillView = 'market' | 'installed'
const SKILL_NAME_RE = /^[A-Za-z0-9][A-Za-z0-9\-_]*$/

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

function marketItemKey(item: Pick<SkillMarketItem, 'slug' | 'ownerHandle' | 'owner'>) {
  return `${item.ownerHandle || item.owner || ''}:${item.slug}`
}

function needsIconMeta(item: SkillMarketItem) {
  return !item.iconProxy && !item.iconName && !item.ownerImageProxy
}

export function SkillsPage({ embedded = false }: { embedded?: boolean } = {}) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const skills = useSkillStore((s) => s.skills)
  const selectedSkill = useSkillStore((s) => s.selectedSkill)
  const clearSelection = useSkillStore((s) => s.clearSelection)
  const promptInjectionMode = useSkillStore((s) => s.promptInjectionMode)
  const setPromptInjectionMode = useSkillStore((s) => s.setPromptInjectionMode)
  const sessions = useSessionStore((s) => s.sessions)
  const fetchSessions = useSessionStore((s) => s.fetchSessions)
  const createSession = useSessionStore((s) => s.createSession)
  const connectToSession = useChatStore((s) => s.connectToSession)
  const activeTabId = useTabStore((s) => s.activeTabId)
  const [query, setQuery] = useState('')
  const [view, setView] = useState<SkillView>('market')
  const [marketCategory, setMarketCategory] = useState('')
  const [marketSort, setMarketSort] = useState('recommended')
  const [marketCategories, setMarketCategories] = useState<Array<{ slug: string; name?: string }>>([])
  const [marketItems, setMarketItems] = useState<SkillMarketItem[]>([])
  const [marketLoading, setMarketLoading] = useState(false)
  const [marketError, setMarketError] = useState<string | null>(null)
  const [marketCursor, setMarketCursor] = useState<string | null>(null)
  const [marketHasLoaded, setMarketHasLoaded] = useState(false)
  const [marketStageReport, setMarketStageReport] = useState<SkillStageReport | null>(null)
  const [marketMenuOpen, setMarketMenuOpen] = useState(false)
  const marketRequestRef = useRef(0)
  const marketCursorRef = useRef<string | null>(null)
  const marketItemsRef = useRef<SkillMarketItem[]>([])
  const marketIconCacheRef = useRef<Map<string, SkillMarketIconMeta>>(new Map())
  const marketIconPendingRef = useRef<Set<string>>(new Set())
  const [installOpen, setInstallOpen] = useState(false)
  const [installSeedPath, setInstallSeedPath] = useState<string | null>(null)
  const [draftOpen, setDraftOpen] = useState(false)
  const [editor, setEditor] = useState<{ name: string; content: string; editing: boolean } | null>(null)
  const [showSettings, setShowSettings] = useState(false)
  const [savingMode, setSavingMode] = useState(false)

  const activeSession = sessions.find((session) => session.id === activeTabId)
  const currentWorkDir = activeSession?.workDir || undefined
  const installedSlugs = useMemo(() => {
    const keys = new Set<string>()
    for (const skill of skills) {
      if (skill.source === 'mcp') continue
      for (const value of [skill.name, skill.displayName]) {
        const key = normalizeSkillIdentity(value)
        if (key) keys.add(key)
      }
    }
    return keys
  }, [skills])

  useEffect(() => {
    if (sessions.length === 0) void fetchSessions()
  }, [sessions.length, fetchSessions])

  useEffect(() => {
    if (view !== 'market') return
    void useSkillStore.getState().fetchSkills(currentWorkDir)
  }, [view, currentWorkDir])

  const enrichMarketIcons = useCallback(async (list: SkillMarketItem[]) => {
    const targets = new Map<string, { slug: string; ownerHandle?: string }>()
    for (const item of list) {
      if (!needsIconMeta(item)) continue
      const key = marketItemKey(item)
      if (marketIconCacheRef.current.has(key) || marketIconPendingRef.current.has(key)) continue
      targets.set(key, {
        slug: item.slug,
        ownerHandle: item.ownerHandle || item.owner || undefined,
      })
    }
    if (targets.size === 0) return
    const entries = [...targets.entries()]
    for (let index = 0; index < entries.length; index += 20) {
      const chunk = entries.slice(index, index + 20)
      for (const [key] of chunk) marketIconPendingRef.current.add(key)
      try {
        const response = await skillsApi.marketIcons(chunk.map(([, value]) => value))
        const updates = new Map<string, SkillMarketIconMeta>()
        for (const [key, meta] of Object.entries(response.icons ?? {})) {
          marketIconCacheRef.current.set(key, meta)
          updates.set(key, meta)
        }
        if (updates.size > 0) {
          const merged = marketItemsRef.current.map((item) => {
            const meta = updates.get(marketItemKey(item))
            return meta ? { ...item, ...meta } : item
          })
          marketItemsRef.current = merged
          setMarketItems(merged)
        }
      } catch {
      } finally {
        for (const [key] of chunk) marketIconPendingRef.current.delete(key)
      }
    }
  }, [])

  const fetchMarket = useCallback(async (reset = true) => {
    const requestId = ++marketRequestRef.current
    setMarketLoading(true)
    setMarketError(null)
    try {
      const response = await skillsApi.market({ query, category: marketCategory || undefined, sort: marketSort, limit: 24, cursor: reset ? undefined : marketCursorRef.current ?? undefined })
      if (requestId !== marketRequestRef.current) return
      const base = reset ? [] : marketItemsRef.current
      const incoming = [...base, ...response.items].map((item) => {
        const cached = marketIconCacheRef.current.get(marketItemKey(item))
        return cached ? { ...item, ...cached } : item
      })
      const seen = new Set<string>()
      const next = incoming.filter((item) => {
        const key = marketItemKey(item)
        if (seen.has(key)) return false
        seen.add(key)
        return true
      })
      marketItemsRef.current = next
      setMarketItems(next)
      const nextCursor = response.nextCursor ?? null
      marketCursorRef.current = nextCursor
      setMarketCursor(nextCursor)
      setMarketHasLoaded(true)
      void enrichMarketIcons(next)
    } catch (err) {
      if (requestId === marketRequestRef.current) setMarketError(errorText(err))
    } finally {
      if (requestId === marketRequestRef.current) setMarketLoading(false)
    }
  }, [enrichMarketIcons, marketCategory, marketSort, query])

  useEffect(() => {
    if (view !== 'market') return
    const timer = window.setTimeout(() => void fetchMarket(true), 280)
    return () => window.clearTimeout(timer)
  }, [fetchMarket, view])

  useEffect(() => {
    let cancelled = false
    void skillsApi.marketCategories().then(({ categories }) => {
      if (!cancelled) setMarketCategories(categories)
    }).catch(() => {
      if (!cancelled) setMarketCategories([])
    })
    return () => { cancelled = true }
  }, [])

  useEffect(() => {
    return () => {
      clearSelection()
    }
  }, [clearSelection])

  usePageFocus('skills', (id) => {
    const open = async () => {
      const store = useSkillStore.getState()
      if (store.skills.length === 0) await store.fetchSkills()
      const target = useSkillStore.getState().skills.find((skill) => skill.name === id)
      if (target) {
        await store.fetchSkillDetail(target.source, target.name, currentWorkDir)
      }
    }
    void open()
  }, !embedded)

  const editSelected = useCallback(async () => {
    if (!selectedSkill) return
    const content = await useSkillStore.getState().fetchUserSkillContent(selectedSkill.meta.name)
    if (content === null) {
      addToast({ type: 'error', message: useSkillStore.getState().error || t('common.retry') })
      return
    }
    setEditor({ name: selectedSkill.meta.name, content, editing: true })
  }, [selectedSkill, addToast, t])

  const openAssistant = async ({ title, request, hiddenPrompt, skillTag }: { title: string; request: string; hiddenPrompt: string; skillTag?: string }) => {
    try {
      const sessionId = await createSession(currentWorkDir)
      useTabStore.getState().openTab(sessionId, title)
      connectToSession(sessionId)
      useChatStore.getState().queueComposerPrefill(sessionId, { text: request, hiddenPrompt, skillTag })
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    }
  }

  const changeMode = async (mode: 'full' | 'compact') => {
    setSavingMode(true)
    try {
      await setPromptInjectionMode(mode)
      addToast({ type: 'success', message: t('settings.skills.promptModeSavedToast') })
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    } finally {
      setSavingMode(false)
    }
  }

  if (selectedSkill) {
    const meta = selectedSkill.meta
    const displayName = meta.displayName || meta.name
    return (
      <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-hidden`}>
        <PageHeader
          icon="auto_awesome"
          title={displayName}
          subtitle={meta.description}
          onBack={clearSelection}
          actions={
            <>
              <Button
                variant="ghost"
                size="sm"
                icon={<span className="material-symbols-outlined text-[15px]">ios_share</span>}
                onClick={() => void exportPackage('skill', meta.name, displayName)}
              >
                {t('packages.export.button')}
              </Button>
              {meta.source === 'user' && meta.hasDirectory && (
                <Button variant="secondary" size="sm" onClick={() => void editSelected()}>
                  {t('common.edit')}
                </Button>
              )}
            </>
          }
        />
        <div className="flex min-h-0 flex-1 flex-col overflow-y-auto px-6 pb-8">
          <SkillDetail hideBack />
        </div>
        {editor && (
          <SkillEditorModal
            initialName={editor.name}
            initialContent={editor.content}
            editing={editor.editing}
            onClose={() => setEditor(null)}
            onSaved={(name) => {
              setEditor(null)
              void useSkillStore.getState().fetchSkills(currentWorkDir)
              const current = useSkillStore.getState().skills.find((skill) => skill.name === name)
              if (current) void useSkillStore.getState().fetchSkillDetail(current.source, current.name, currentWorkDir)
            }}
          />
        )}
      </div>
    )
  }

  return (
    <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-hidden`}>
      {!embedded && (
        <PageHeader
          icon="auto_awesome"
          title={t('skills.title')}
          subtitle={t('skills.subtitle')}
          actions={
            <>
              <PackageImportButton
                onInstalled={(outcome) => {
                  void useSkillStore.getState().fetchSkills(currentWorkDir)
                  if (outcome.kind === 'skill') {
                    const target = useSkillStore.getState().skills.find((skill) => skill.name === outcome.name)
                    if (target) {
                      void useSkillStore
                        .getState()
                        .fetchSkillDetail(target.source, target.name, currentWorkDir)
                    }
                  }
                }}
              />
              <div className="relative">
                <Button
                  size="sm"
                  icon={<span className="material-symbols-outlined text-[15px]">add</span>}
                  onClick={() => setMarketMenuOpen((value) => !value)}
                  aria-expanded={marketMenuOpen}
                >
                  {t('skills.add')}
                </Button>
                {marketMenuOpen && (
                  <div className="absolute right-0 top-10 z-30 min-w-44 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-1.5 shadow-xl">
                    <button type="button" className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-left text-xs hover:bg-[var(--color-surface-hover)]" onClick={() => { setMarketMenuOpen(false); setView('market'); void openAssistant({ title: t('skills.find'), request: t('skills.assistant.findVisible'), hiddenPrompt: t('skills.assistant.findPrompt') }) }}>
                      <span className="material-symbols-outlined text-[16px]">search</span>{t('skills.find')}
                    </button>
                    <button type="button" className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-left text-xs hover:bg-[var(--color-surface-hover)]" onClick={() => { setMarketMenuOpen(false); setInstallSeedPath(null); setInstallOpen(true) }}>
                      <span className="material-symbols-outlined text-[16px]">upload_file</span>{t('skills.upload')}
                    </button>
                    <button type="button" className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-left text-xs hover:bg-[var(--color-surface-hover)]" onClick={() => { setMarketMenuOpen(false); void openAssistant({ title: t('skills.createWithAssistant'), request: t('skills.assistant.createVisible'), hiddenPrompt: t('skills.assistant.createPrompt'), skillTag: 'skill-creator' }) }}>
                      <span className="material-symbols-outlined text-[16px]">auto_awesome</span>{t('skills.createWithAssistant')}
                    </button>
                  </div>
                )}
              </div>
            </>
          }
        />
      )}
      <div className="flex flex-col gap-3 px-6 pb-3">
        <div className="flex flex-wrap items-center gap-3">
          <Segmented
            value={view}
            label={t('skills.view.label')}
            onChange={setView}
            options={[
              { id: 'market', label: t('skills.view.market'), icon: 'storefront' },
              { id: 'installed', label: t('skills.view.installed'), icon: 'inventory_2' },
            ]}
          />
          {view === 'installed' && (
            <SearchInput value={query} onChange={setQuery} placeholder={t('skills.search')} className="w-64" />
          )}
          <button
            type="button"
            onClick={() => setShowSettings((value) => !value)}
            className="ml-auto inline-flex items-center gap-1 rounded-md px-2 py-1 text-[11px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
          >
            <span className="material-symbols-outlined text-[14px]">tune</span>
            {t('skills.settings.title')}
          </button>
        </div>
        {showSettings && (
          <section className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-3">
            <div className="flex flex-wrap items-center gap-3">
              <div className="min-w-0 flex-1">
                <p className="text-xs font-semibold text-[var(--color-text-primary)]">
                  {t('settings.skills.promptModeTitle')}
                </p>
                <p className="text-xs leading-relaxed text-[var(--color-text-tertiary)]">
                  {t('settings.skills.promptModeHint')}
                </p>
              </div>
              <Segmented
                value={promptInjectionMode}
                label={t('settings.skills.promptModeTitle')}
                onChange={(mode) => {
                  if (!savingMode) void changeMode(mode)
                }}
                options={[
                  { id: 'compact', label: t('settings.skills.promptMode.compactTitle') },
                  { id: 'full', label: t('settings.skills.promptMode.fullTitle') },
                ]}
              />
            </div>
          </section>
        )}
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-8">
        {view === 'market' ? (
          <SkillMarket
            query={query}
            onQueryChange={(value) => { setQuery(value); setMarketHasLoaded(false) }}
            category={marketCategory}
            categories={marketCategories}
            onCategoryChange={(value) => { setMarketCategory(value); setMarketHasLoaded(false) }}
            sort={marketSort}
            onSortChange={(value) => { setMarketSort(value); setMarketHasLoaded(false) }}
            items={marketHasLoaded ? marketItems : []}
            installedSlugs={installedSlugs}
            loading={marketLoading}
            error={marketError}
            nextCursor={marketCursor}
            onRetry={() => { setMarketHasLoaded(false); void fetchMarket(true) }}
            onLoadMore={() => void fetchMarket(false)}
            onStage={(report) => {
              setInstallSeedPath(null)
              setInstallOpen(true)
              setMarketStageReport(report)
            }}
          />
        ) : (
          <SkillList
            query={query}
            onStagePaths={(paths) => {
              if (paths.length === 0) return
              setInstallSeedPath(paths[0]!)
              setInstallOpen(true)
            }}
          />
        )}
      </div>

      {installOpen && (
        <SkillInstallDialog
          seedPath={installSeedPath}
          initialReport={marketStageReport}
          onReportConsumed={() => setMarketStageReport(null)}
          onClose={() => {
            setInstallOpen(false)
            setInstallSeedPath(null)
            setMarketStageReport(null)
          }}
          onInstalled={() => {
            void useSkillStore.getState().fetchSkills(currentWorkDir)
            setView('installed')
          }}
        />
      )}

      {draftOpen && (
        <DraftFromConversationModal
          onClose={() => setDraftOpen(false)}
          onDraft={(draft) => {
            setDraftOpen(false)
            setEditor({ name: draft.name, content: draft.content, editing: false })
          }}
        />
      )}

      {editor && (
        <SkillEditorModal
          initialName={editor.name}
          initialContent={editor.content}
          editing={editor.editing}
          onClose={() => setEditor(null)}
          onSaved={(name) => {
            setEditor(null)
            void useSkillStore.getState().fetchSkills(currentWorkDir)
            const current = useSkillStore.getState().skills.find((skill) => skill.name === name)
            if (current) {
              void useSkillStore
                .getState()
                .fetchSkillDetail(current.source, current.name, currentWorkDir)
            }
          }}
        />
      )}
    </div>
  )
}

function SkillInstallDialog({
  seedPath,
  initialReport,
  onReportConsumed,
  onClose,
  onInstalled,
}: {
  seedPath: string | null
  initialReport?: SkillStageReport | null
  onReportConsumed?: () => void
  onClose: () => void
  onInstalled: () => void
}) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const [sourceType, setSourceType] = useState<InstallSource>('folder')
  const [folder, setFolder] = useState('')
  const [url, setUrl] = useState('')
  const [report, setReport] = useState<SkillStageReport | null>(null)
  const [selected, setSelected] = useState<string[]>([])
  const [conflict, setConflict] = useState<ConflictMode>('abort')
  const [staging, setStaging] = useState(false)
  const [installing, setInstalling] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const seededRef = useState(() => ({ done: false }))[0]
  useDockSuspend(true)

  useEffect(() => {
    if (initialReport && !report) {
      applyReport(initialReport)
      onReportConsumed?.()
    }
  }, [initialReport, report, onReportConsumed])

  const applyReport = (next: SkillStageReport) => {
    setReport(next)
    setSelected(next.audits.map((audit) => audit.relativePath))
    setConflict(next.audits.some((audit) => audit.exists) ? 'rename' : 'abort')
  }

  const stagePath = useCallback(async (path: string) => {
    const value = path.trim()
    if (!value) return
    setStaging(true)
    setError(null)
    try {
      applyReport(await skillsApi.stage({ path: value }))
    } catch (err) {
      setError(errorText(err))
    } finally {
      setStaging(false)
    }
  }, [])

  useEffect(() => {
    if (seededRef.done || !seedPath) return
    seededRef.done = true
    setSourceType('folder')
    setFolder(seedPath)
    void stagePath(seedPath)
  }, [seedPath, seededRef, stagePath])

  const discard = () => {
    if (report) void packagesApi.discard(report.stagingId).catch(() => {})
  }

  const close = () => {
    discard()
    onClose()
  }

  const browseFolder = async () => {
    if (!canUseNativeDialogs()) return
    const picked = await pickFolder(t('skills.install.chooseFolder'))
    if (picked) {
      setFolder(picked)
      void stagePath(picked)
    }
  }

  const chooseArchive = async () => {
    if (canUseNativeDialogs()) {
      const [picked] = await pickFiles(t('skills.install.chooseArchive'), [
        { name: 'Skill archive', extensions: ['zip', 'md'] },
      ])
      if (!picked) return
      setStaging(true)
      setError(null)
      try {
        applyReport(await skillsApi.stage({ path: picked }))
      } catch (err) {
        setError(errorText(err))
      } finally {
        setStaging(false)
      }
      return
    }
    const [file] = await chooseBrowserFiles('.zip,.md', false)
    if (!file) return
    setStaging(true)
    setError(null)
    try {
      applyReport(await skillsApi.stageArchive(file))
    } catch (err) {
      setError(errorText(err))
    } finally {
      setStaging(false)
    }
  }

  const stageUrl = async () => {
    const value = url.trim()
    if (!value) return
    setStaging(true)
    setError(null)
    try {
      applyReport(await skillsApi.stage({ url: value }))
    } catch (err) {
      setError(errorText(err))
    } finally {
      setStaging(false)
    }
  }

  const toggleSelected = (relativePath: string) => {
    setSelected((current) =>
      current.includes(relativePath)
        ? current.filter((entry) => entry !== relativePath)
        : [...current, relativePath],
    )
  }

  const install = async () => {
    if (!report || selected.length === 0) return
    setInstalling(true)
    setError(null)
    try {
      const { results } = await skillsApi.installStaged(report.stagingId, selected, conflict)
      const installed = results.filter((entry) =>
        entry.status === 'installed' || entry.status === 'overwritten' || entry.status === 'renamed',
      )
      const renamed = results.filter((entry) => entry.status === 'renamed')
      const failed = results.filter((entry) => entry.status === 'error' || entry.status === 'exists')
      if (installed.length > 0) {
        addToast({ type: 'success', message: t('settings.skills.installSummary', { count: String(installed.length) }) })
      }
      for (const entry of renamed) {
        addToast({ type: 'info', message: t('settings.skills.renamedToast', { name: entry.name }) })
      }
      for (const entry of failed) {
        addToast({
          type: 'error',
          message: entry.error || (entry.status === 'exists' ? t('skills.install.existsToast', { name: entry.name }) : entry.name),
        })
      }
      setReport(null)
      onInstalled()
      if (failed.length === 0) onClose()
      else setStaging(false)
    } catch (err) {
      setError(errorText(err))
    } finally {
      setInstalling(false)
    }
  }

  const anyExists = report?.audits.some((audit) => audit.exists) ?? false

  return (
    <Modal
      open
      onClose={installing ? () => {} : close}
      title={t('skills.install.title')}
      width={620}
      footer={
        <>
          <Button variant="secondary" onClick={close} disabled={installing}>
            {t('common.cancel')}
          </Button>
          {report ? (
            <>
              <Button
                variant="secondary"
                onClick={() => {
                  discard()
                  setReport(null)
                  setError(null)
                }}
                disabled={installing}
              >
                {t('skills.install.otherSource')}
              </Button>
              <Button onClick={() => void install()} loading={installing} disabled={selected.length === 0}>
                {t('skills.install.confirm')}
              </Button>
            </>
          ) : null}
        </>
      }
    >
      <div className="space-y-4">
        {!report && (
          <>
            <Segmented
              value={sourceType}
              label={t('skills.install.title')}
              onChange={(value) => {
                setSourceType(value)
                setError(null)
              }}
              options={[
                { id: 'folder', label: t('skills.install.folder') },
                { id: 'archive', label: t('skills.install.archive') },
                { id: 'url', label: t('skills.install.url') },
              ]}
            />
            {sourceType === 'folder' && (
              <FormField label={t('skills.install.folderLabel')} hint={t('skills.install.folderHint')} group>
                <div className="flex items-center gap-2">
                  <input
                    className={INPUT_CLASS}
                    value={folder}
                    onChange={(e) => setFolder(e.target.value)}
                    placeholder="D:\\skills\\my-skill"
                    aria-label={t('skills.install.folderLabel')}
                  />
                  {canUseNativeDialogs() && (
                    <Button variant="secondary" size="sm" onClick={() => void browseFolder()} loading={staging}>
                      {t('common.browse')}
                    </Button>
                  )}
                </div>
              </FormField>
            )}
            {sourceType === 'archive' && (
              <div className="rounded-lg border border-dashed border-[var(--color-border)] px-4 py-6 text-center">
                <p className="text-xs text-[var(--color-text-secondary)]">{t('skills.install.archiveHint')}</p>
                <Button variant="secondary" size="sm" className="mt-3" loading={staging} onClick={() => void chooseArchive()}>
                  {t('skills.install.chooseArchive')}
                </Button>
              </div>
            )}
            {sourceType === 'url' && (
              <FormField label={t('skills.install.urlLabel')} hint={t('skills.install.urlHint')} group>
                <div className="flex items-center gap-2">
                  <input
                    className={INPUT_CLASS}
                    value={url}
                    onChange={(e) => setUrl(e.target.value)}
                    placeholder="https://example.com/skill.zip"
                    aria-label={t('skills.install.urlLabel')}
                  />
                  <Button variant="secondary" size="sm" loading={staging} disabled={!url.trim()} onClick={() => void stageUrl()}>
                    {t('skills.install.fetch')}
                  </Button>
                </div>
              </FormField>
            )}
            {sourceType === 'folder' && (
              <div className="flex justify-end">
                <Button
                  variant="secondary"
                  size="sm"
                  loading={staging}
                  disabled={!folder.trim()}
                  onClick={() => void stagePath(folder)}
                >
                  {t('skills.install.scan')}
                </Button>
              </div>
            )}
            {staging && (
              <div className="flex items-center gap-2 text-xs text-[var(--color-text-secondary)]">
                <div className="h-4 w-4 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
                {t('skills.install.scanning')}
              </div>
            )}
          </>
        )}

        {report && (
          <>
            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <p className="text-xs font-semibold text-[var(--color-text-primary)]">{t('skills.install.auditTitle')}</p>
                <span className="text-[11px] text-[var(--color-text-tertiary)]">
                  {t('skills.install.selectedCount', { count: selected.length, total: report.audits.length })}
                </span>
              </div>
              <div className="max-h-72 space-y-2 overflow-y-auto">
                {report.audits.map((audit) => (
                  <AuditRow
                    key={audit.relativePath || audit.name}
                    audit={audit}
                    checked={selected.includes(audit.relativePath)}
                    onToggle={() => toggleSelected(audit.relativePath)}
                  />
                ))}
              </div>
            </div>
            <FormField label={t('skills.install.conflictLabel')} hint={anyExists ? t('skills.install.existsHint') : undefined} group>
              <div className="flex flex-wrap gap-3">
                {(['abort', 'overwrite', 'rename'] as ConflictMode[]).map((mode) => (
                  <label key={mode} className="flex items-center gap-1.5 text-xs text-[var(--color-text-secondary)]">
                    <input
                      type="radio"
                      name="skill-install-conflict"
                      checked={conflict === mode}
                      onChange={() => setConflict(mode)}
                    />
                    {t(`packages.conflict.${mode}`)}
                  </label>
                ))}
              </div>
            </FormField>
          </>
        )}

        {error && <ErrorBanner message={error} />}
      </div>
    </Modal>
  )
}

function AuditRow({
  audit,
  checked,
  onToggle,
}: {
  audit: SkillAudit
  checked: boolean
  onToggle: () => void
}) {
  const t = useTranslation()
  return (
    <div
      className={`rounded-lg border p-3 ${
        audit.clean
          ? 'border-[var(--color-border)] bg-[var(--color-surface-container-low)]'
          : 'border-[var(--color-error)]/30 bg-[var(--color-error)]/5'
      }`}
    >
      <div className="flex items-start gap-2.5">
        <input
          type="checkbox"
          className="mt-0.5"
          checked={checked}
          onChange={onToggle}
          aria-label={audit.name}
        />
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-xs font-semibold text-[var(--color-text-primary)] break-all">{audit.name}</span>
            {audit.exists && (
              <span className="rounded-full bg-[var(--color-warning-container)] px-2 py-0.5 text-[10px] font-medium text-[var(--color-warning)]">
                {t('skills.install.existsBadge')}
              </span>
            )}
            <span
              className={`inline-flex items-center gap-1 text-[10px] font-medium ${
                audit.clean ? 'text-[var(--color-success)]' : 'text-[var(--color-error)]'
              }`}
            >
              <span className="material-symbols-outlined text-[13px]">
                {audit.clean ? 'verified' : 'gpp_maybe'}
              </span>
              {audit.clean
                ? t('skills.install.auditClean', { count: audit.filesScanned })
                : t('skills.install.auditFlagged', { count: audit.findings.length })}
            </span>
          </div>
          {audit.description && (
            <p className="mt-1 text-[11px] leading-relaxed text-[var(--color-text-secondary)]">{audit.description}</p>
          )}
          {audit.findings.length > 0 && (
            <ul className="mt-1.5 list-disc space-y-0.5 pl-4 text-[11px] text-[var(--color-error)]">
              {audit.findings.map((finding, index) => (
                <li key={index} className="[overflow-wrap:anywhere]">{finding}</li>
              ))}
            </ul>
          )}
        </div>
      </div>
    </div>
  )
}

function DraftFromConversationModal({
  onClose,
  onDraft,
}: {
  onClose: () => void
  onDraft: (draft: { name: string; content: string }) => void
}) {
  const t = useTranslation()
  const sessions = useSessionStore((s) => s.sessions)
  const fetchSessions = useSessionStore((s) => s.fetchSessions)
  const activeTabId = useTabStore((s) => s.activeTabId)
  const addToast = useUIStore((s) => s.addToast)
  const candidates = useMemo(
    () =>
      [...sessions]
        .filter((session) => /^[0-9a-fA-F-]{8,}$/.test(session.id))
        .sort((a, b) => new Date(b.modifiedAt).getTime() - new Date(a.modifiedAt).getTime()),
    [sessions],
  )
  const defaultId =
    activeTabId && candidates.some((session) => session.id === activeTabId)
      ? activeTabId
      : candidates[0]?.id ?? ''
  const [sessionId, setSessionId] = useState(defaultId)
  const [focus, setFocus] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  useDockSuspend(true)

  useEffect(() => {
    if (sessions.length === 0) void fetchSessions()
  }, [sessions.length, fetchSessions])

  const generate = async () => {
    if (!sessionId) return
    setBusy(true)
    setError(null)
    try {
      const { draft } = await skillsApi.draftFromSession(sessionId, focus)
      onDraft({
        name: draft.name,
        content: draft.content,
      })
    } catch (err) {
      const message = errorText(err)
      setError(message)
      addToast({ type: 'error', message })
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal
      open
      onClose={busy ? () => {} : onClose}
      title={t('skills.draft.title')}
      width={520}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={busy}>
            {t('common.cancel')}
          </Button>
          <Button onClick={() => void generate()} loading={busy} disabled={!sessionId}>
            {t('skills.draft.generate')}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <p className="text-xs leading-relaxed text-[var(--color-text-secondary)]">{t('skills.draft.hint')}</p>
        <FormField label={t('skills.draft.session')}>
          <select className={INPUT_CLASS} value={sessionId} onChange={(e) => setSessionId(e.target.value)}>
            <option value="">{t('skills.draft.sessionPlaceholder')}</option>
            {candidates.map((session) => (
              <option key={session.id} value={session.id}>
                {session.title || t('sidebar.untitled')} · {t('session.messages', { count: session.messageCount ?? 0 })}
              </option>
            ))}
          </select>
        </FormField>
        <FormField label={t('skills.draft.focus')} hint={t('skills.draft.focusHint')}>
          <input
            className={INPUT_CLASS}
            value={focus}
            onChange={(e) => setFocus(e.target.value)}
            placeholder={t('skills.draft.focusPlaceholder')}
          />
        </FormField>
        {error && <ErrorBanner message={error} />}
      </div>
    </Modal>
  )
}

function SkillEditorModal({
  initialName,
  initialContent,
  editing,
  onClose,
  onSaved,
}: {
  initialName: string
  initialContent: string
  editing: boolean
  onClose: () => void
  onSaved: (name: string) => void
}) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const upsert = useSkillStore((s) => s.upsertUserSkill)
  const [name, setName] = useState(initialName)
  const [content, setContent] = useState(initialContent)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  useDockSuspend(true)

  const trimmed = name.trim()
  const invalid = !trimmed || !SKILL_NAME_RE.test(trimmed) || trimmed.length > 100

  const save = async () => {
    if (invalid) {
      setError(t('settings.skills.nameInvalid'))
      return
    }
    setSaving(true)
    setError(null)
    try {
      await upsert(trimmed, content)
      addToast({
        type: 'success',
        message: editing ? t('skills.editor.saved') : t('settings.skills.createdToast'),
      })
      onSaved(trimmed)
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
      title={editing ? t('skills.editor.editTitle') : t('skills.editor.createTitle')}
      width={760}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={saving}>
            {t('common.cancel')}
          </Button>
          <Button onClick={() => void save()} loading={saving} disabled={invalid}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <FormField label={t('settings.skills.fieldName')} hint={t('settings.skills.nameHint')}>
          <input
            className={`${INPUT_CLASS} font-[var(--font-mono)]`}
            value={name}
            disabled={editing}
            onChange={(e) => {
              setName(e.target.value)
              setError(null)
            }}
            placeholder={t('settings.skills.namePlaceholder')}
          />
        </FormField>
        <FormField label={t('settings.skills.fieldContent')}>
          <textarea
            className={`${INPUT_CLASS} min-h-[320px] max-h-[460px] font-[var(--font-mono)] leading-relaxed`}
            value={content}
            spellCheck={false}
            onChange={(e) => setContent(e.target.value)}
          />
        </FormField>
        {error && <ErrorBanner message={error} />}
      </div>
    </Modal>
  )
}
