// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useMemo, useState } from 'react'
import { useTranslation } from '../i18n'
import {
  projectsApi,
  type Project,
  type ProjectDetail,
  type ProjectInput,
} from '../api/projects'
import { localized } from '../api/experts'
import { filesystemApi } from '../api/filesystem'
import { knowledgeBasesApi, type KnowledgeBaseSummary } from '../api/knowledgeBases'
import { libraryApi, type LibraryItem } from '../api/library'
import { useProjectStore } from '../stores/projectStore'
import { useExpertStore } from '../stores/expertStore'
import { useKnowledgeBaseStore } from '../stores/knowledgeBaseStore'
import { useSessionStore } from '../stores/sessionStore'
import { useSettingsStore } from '../stores/settingsStore'
import { useTabStore } from '../stores/tabStore'
import { useUIStore } from '../stores/uiStore'
import { focusSession } from '../lib/focusSession'
import { openPage, usePageFocus } from '../lib/navigation'
import { canUseNativeDialogs, pickFolder } from '../lib/nativeDialogs'
import { formatRelativeTime } from '../lib/formatRelativeTime'
import { Button } from '../components/shared/Button'
import { Modal } from '../components/shared/Modal'
import { ConfirmDialog } from '../components/shared/ConfirmDialog'
import { DirectoryPicker } from '../components/shared/DirectoryPicker'
import { ExpertAvatar } from '../components/experts/ExpertAvatar'
import {
  EmptyState,
  ErrorBanner,
  FormField,
  INPUT_CLASS,
  LoadingState,
  PageHeader,
  SectionTitle,
  SideCard,
  ToggleChip,
} from '../components/shared/PageChrome'

import styles from './WorkspacePage.module.css'

const PROJECT_COLORS = ['#2563EB', '#7C3AED', '#DB2777', '#EA580C', '#16A34A', '#0D9488', '#E11D48', '#F59E0B']

export function ProjectsPage() {
  const t = useTranslation()
  const entries = useProjectStore((s) => s.entries)
  const loaded = useProjectStore((s) => s.loaded)
  const loading = useProjectStore((s) => s.loading)
  const error = useProjectStore((s) => s.error)
  const fetchProjects = useProjectStore((s) => s.fetch)
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [editing, setEditing] = useState<Project | 'new' | null>(null)
  const [showArchived, setShowArchived] = useState(false)
  const [detailVersion, setDetailVersion] = useState(0)

  useEffect(() => {
    void fetchProjects()
  }, [fetchProjects])

  usePageFocus('projects', (id) => setSelectedId(id))

  const visible = useMemo(
    () => entries.filter((entry) => showArchived || !entry.project.archived),
    [entries, showArchived],
  )

  const editor = editing && (
    <ProjectEditor
      project={editing === 'new' ? null : editing}
      onClose={() => setEditing(null)}
      onSaved={(project) => {
        setEditing(null)
        void fetchProjects()
        setDetailVersion((v) => v + 1)
        setSelectedId(project.id)
      }}
    />
  )

  if (selectedId) {
    return (
      <>
        <ProjectDetailView
          projectId={selectedId}
          version={detailVersion}
          onBack={() => setSelectedId(null)}
          onEdit={(project) => setEditing(project)}
        />
        {editor}
      </>
    )
  }

  return (
    <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-y-auto`}>
      <PageHeader
        icon="folder_special"
        title={t('projects.title')}
        subtitle={t('projects.subtitle')}
        actions={
          <>
            <label className="flex items-center gap-1.5 text-xs text-[var(--color-text-secondary)]">
              <input type="checkbox" checked={showArchived} onChange={(e) => setShowArchived(e.target.checked)} />
              {t('projects.showArchived')}
            </label>
            <Button
              size="sm"
              icon={<span className="material-symbols-outlined text-[15px]">add</span>}
              onClick={() => setEditing('new')}
            >
              {t('projects.new')}
            </Button>
          </>
        }
      />
      <div className="px-6 pb-8">
        {!loaded && loading ? (
          <LoadingState />
        ) : error ? (
          <ErrorBanner message={error} />
        ) : visible.length === 0 ? (
          <EmptyState icon="folder_special" title={t('projects.empty')} hint={t('projects.emptyHint')} />
        ) : (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,16rem),1fr))] gap-3">
            {visible.map((entry) => (
              <button
                key={entry.project.id}
                type="button"
                onClick={() => setSelectedId(entry.project.id)}
                className="group flex flex-col gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4 text-left transition-shadow hover:shadow-md"
              >
                <div className="flex items-center gap-2.5">
                  <span
                    className="flex h-9 w-9 flex-shrink-0 items-center justify-center rounded-lg text-white"
                    style={{ backgroundColor: entry.project.color || '#2563EB' }}
                  >
                    <span className="material-symbols-outlined text-[20px]">folder_special</span>
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                      <span className="truncate text-sm font-semibold text-[var(--color-text-primary)]">
                        {entry.project.name}
                      </span>
                      {entry.project.archived && (
                        <span className="rounded bg-[var(--color-surface-container-high)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-tertiary)]">
                          {t('projects.archived')}
                        </span>
                      )}
                    </div>
                    <div className="truncate font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]" title={entry.project.workDir}>
                      {entry.project.workDir}
                    </div>
                  </div>
                </div>
                <p className="line-clamp-2 min-h-[2.4em] text-xs text-[var(--color-text-secondary)]">
                  {entry.project.description || t('projects.noDescription')}
                </p>
                <div className="flex items-center gap-3 text-[11px] text-[var(--color-text-tertiary)]">
                  <span className="flex items-center gap-1">
                    <span className="material-symbols-outlined text-[13px]">chat</span>
                    {t('projects.sessionCount', { count: entry.sessionCount })}
                  </span>
                  {entry.project.knowledgeBaseIds.length > 0 && (
                    <span className="flex items-center gap-1">
                      <span className="material-symbols-outlined text-[13px]">menu_book</span>
                      {entry.project.knowledgeBaseIds.length}
                    </span>
                  )}
                  {entry.lastActivity && (
                    <span className="ml-auto">{formatRelativeTime(entry.lastActivity, undefined, 'minute')}</span>
                  )}
                </div>
              </button>
            ))}
          </div>
        )}
      </div>
      {editor}
    </div>
  )
}

function ProjectDetailView({
  projectId,
  version,
  onBack,
  onEdit,
}: {
  projectId: string
  version: number
  onBack: () => void
  onEdit: (project: Project) => void
}) {
  const t = useTranslation()
  const locale = useSettingsStore((s) => s.locale)
  const addToast = useUIStore((s) => s.addToast)
  const fetchProjects = useProjectStore((s) => s.fetch)
  const [detail, setDetail] = useState<ProjectDetail | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [creating, setCreating] = useState(false)

  const load = useCallback(async () => {
    try {
      setDetail(await projectsApi.get(projectId))
      setError(null)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    }
  }, [projectId])

  useEffect(() => {
    void load()
  }, [load, version])

  const startSession = async () => {
    if (!detail) return
    setCreating(true)
    try {
      const sessionId = await useSessionStore.getState().createSession(detail.project.workDir)
      useTabStore.getState().openTab(sessionId, t('sidebar.newSession'))
      focusSession(sessionId)
    } catch (err) {
      addToast({ type: 'error', message: err instanceof Error ? err.message : String(err) })
    } finally {
      setCreating(false)
    }
  }

  const toggleArchive = async () => {
    if (!detail) return
    try {
      await projectsApi.update(detail.project.id, { archived: !detail.project.archived })
      await load()
      void fetchProjects()
    } catch (err) {
      addToast({ type: 'error', message: err instanceof Error ? err.message : String(err) })
    }
  }

  const remove = async () => {
    try {
      await projectsApi.remove(projectId)
      setConfirmDelete(false)
      void fetchProjects()
      onBack()
    } catch (err) {
      addToast({ type: 'error', message: err instanceof Error ? err.message : String(err) })
    }
  }

  if (error) {
    return (
      <div className="flex flex-1 flex-col items-center justify-center gap-3 text-xs text-[var(--color-text-tertiary)]">
        <span className="text-[var(--color-error)]">{error}</span>
        <Button variant="secondary" size="sm" onClick={onBack}>{t('common.back')}</Button>
      </div>
    )
  }
  if (!detail) return <LoadingState />

  const { project } = detail
  return (
    <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-y-auto`}>
      <PageHeader
        icon="folder_special"
        iconColor={project.color || undefined}
        title={project.name}
        subtitle={project.workDir}
        onBack={onBack}
        actions={
          <>
            <Button variant="ghost" size="sm" onClick={() => void toggleArchive()}>
              {project.archived ? t('projects.unarchive') : t('projects.archive')}
            </Button>
            <Button variant="ghost" size="sm" onClick={() => setConfirmDelete(true)}>
              {t('common.delete')}
            </Button>
            <Button variant="secondary" size="sm" onClick={() => onEdit(project)}>
              {t('common.edit')}
            </Button>
            <Button size="sm" loading={creating} onClick={() => void startSession()}>
              {t('projects.newSession')}
            </Button>
          </>
        }
      />
      <div className={`${styles.detailGrid} grid gap-4 px-6 pb-6`}>
        <div className="space-y-5">
          {project.description && (
            <p className="text-sm leading-relaxed text-[var(--color-text-secondary)]">{project.description}</p>
          )}
          <section>
            <SectionTitle>{t('projects.sessions')}</SectionTitle>
            {detail.sessions.length === 0 ? (
              <div className="rounded-lg border border-dashed border-[var(--color-border)] px-4 py-6 text-center text-xs text-[var(--color-text-tertiary)]">
                {t('projects.noSessions')}
              </div>
            ) : (
              <div className="divide-y divide-[var(--color-border)] rounded-lg border border-[var(--color-border)]">
                {detail.sessions.map((session) => (
                  <button
                    key={session.id}
                    type="button"
                    onClick={() => {
                      useTabStore.getState().openTab(session.id, session.name || t('sidebar.untitled'))
                      focusSession(session.id)
                    }}
                    className="flex w-full items-center gap-2 px-3 py-2.5 text-left hover:bg-[var(--color-surface-hover)]"
                  >
                    <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">chat</span>
                    <span className="min-w-0 flex-1 truncate text-xs text-[var(--color-text-primary)]">
                      {session.name || t('sidebar.untitled')}
                    </span>
                    <span className="text-[10px] text-[var(--color-text-tertiary)]">
                      {t('session.messages', { count: session.messageCount })}
                    </span>
                    <span className="w-20 text-right text-[10px] text-[var(--color-text-tertiary)]">
                      {formatRelativeTime(session.lastActivity, undefined, 'minute')}
                    </span>
                  </button>
                ))}
              </div>
            )}
          </section>
          {project.instructions.trim() && (
            <section>
              <SectionTitle>{t('projects.instructions')}</SectionTitle>
              <pre className="whitespace-pre-wrap rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-3 text-xs leading-relaxed text-[var(--color-text-primary)]">
                {project.instructions}
              </pre>
            </section>
          )}
          <section>
            <SectionTitle>{t('projects.files')}</SectionTitle>
            <ProjectFilesPanel
              workDir={project.workDir}
              projectId={project.id}
              knowledgeBases={detail.knowledgeBases}
            />
          </section>
        </div>
        <aside className="space-y-4">
          <SideCard title={t('projects.defaultExpert')}>
            {detail.expert ? (
              <button
                type="button"
                onClick={() => openPage('experts', detail.expert!.id)}
                className="flex w-full items-center gap-2 rounded-lg p-1 text-left hover:bg-[var(--color-surface-hover)]"
              >
                <ExpertAvatar expert={detail.expert} size={28} rounded="rounded-lg" />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-xs font-semibold text-[var(--color-text-primary)]">
                    {localized(detail.expert.name, locale)}
                  </span>
                  <span className="block truncate text-[11px] text-[var(--color-text-tertiary)]">
                    {localized(detail.expert.profession, locale)}
                  </span>
                </span>
              </button>
            ) : (
              <span className="text-xs text-[var(--color-text-tertiary)]">{t('projects.none')}</span>
            )}
          </SideCard>
          <SideCard title={t('projects.knowledgeBases')}>
            {detail.knowledgeBases.length === 0 ? (
              <span className="text-xs text-[var(--color-text-tertiary)]">{t('projects.none')}</span>
            ) : (
              <div className="space-y-1">
                {detail.knowledgeBases.map((base) => (
                  <button
                    key={base.id}
                    type="button"
                    onClick={() => openPage('knowledge', base.id)}
                    className="flex w-full items-center gap-2 rounded-lg px-1.5 py-1 text-left hover:bg-[var(--color-surface-hover)]"
                  >
                    <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">menu_book</span>
                    <span className="min-w-0 flex-1 truncate text-xs text-[var(--color-text-primary)]">{base.name}</span>
                    <span className="text-[10px] text-[var(--color-text-tertiary)]">
                      {t('knowledge.docCount', { count: base.documentCount })}
                    </span>
                  </button>
                ))}
              </div>
            )}
          </SideCard>
          <SideCard title={t('projects.pinnedItems')}>
            {detail.pinnedItems.length === 0 ? (
              <span className="text-xs text-[var(--color-text-tertiary)]">{t('projects.none')}</span>
            ) : (
              <div className="space-y-1">
                {detail.pinnedItems.map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => openPage('library', item.id)}
                    className="flex w-full items-center gap-2 rounded-lg px-1.5 py-1 text-left hover:bg-[var(--color-surface-hover)]"
                  >
                    <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">description</span>
                    <span className="min-w-0 flex-1 truncate text-xs text-[var(--color-text-primary)]">{item.title}</span>
                  </button>
                ))}
              </div>
            )}
          </SideCard>
        </aside>
      </div>
      <ConfirmDialog
        open={confirmDelete}
        onClose={() => setConfirmDelete(false)}
        onConfirm={remove}
        title={t('projects.deleteTitle')}
        body={t('projects.deleteBody', { name: project.name })}
        confirmLabel={t('common.delete')}
        cancelLabel={t('common.cancel')}
      />
    </div>
  )
}

function ProjectFilesPanel({
  workDir,
  projectId,
  knowledgeBases,
}: {
  workDir: string
  projectId: string
  knowledgeBases: KnowledgeBaseSummary[]
}) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const [currentPath, setCurrentPath] = useState(workDir)
  const [parentPath, setParentPath] = useState('')
  const [entries, setEntries] = useState<Array<{ name: string; path: string; isDirectory: boolean }>>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [busyPath, setBusyPath] = useState<string | null>(null)
  const [kbId, setKbId] = useState(knowledgeBases[0]?.id ?? '')

  useEffect(() => {
    setKbId(knowledgeBases[0]?.id ?? '')
  }, [knowledgeBases])

  const load = useCallback(async (target: string) => {
    setLoading(true)
    try {
      const res = await filesystemApi.browse(target, { includeFiles: true })
      setCurrentPath(res.currentPath || target)
      setParentPath(res.parentPath || '')
      setEntries(res.entries)
      setError(null)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    void load(workDir)
  }, [load, workDir])

  const importToLibrary = async (path: string) => {
    setBusyPath(path)
    try {
      await libraryApi.importPaths([path], { projectId })
      addToast({ type: 'success', message: t('projects.fileAddedLibrary') })
    } catch (err) {
      addToast({ type: 'error', message: err instanceof Error ? err.message : String(err) })
    } finally {
      setBusyPath(null)
    }
  }

  const addToKnowledge = async (path: string) => {
    if (!kbId) return
    setBusyPath(path)
    try {
      const res = await knowledgeBasesApi.addPaths(kbId, [path])
      if (res.documents.length > 0) {
        addToast({ type: 'success', message: t('projects.fileAddedKnowledge') })
      }
      for (const failure of res.errors) {
        addToast({ type: 'error', message: `${failure.path}: ${failure.error}` })
      }
    } catch (err) {
      addToast({ type: 'error', message: err instanceof Error ? err.message : String(err) })
    } finally {
      setBusyPath(null)
    }
  }

  return (
    <div className="overflow-hidden rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)]">
      <div className="flex items-center gap-2 border-b border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-2.5 py-1.5">
        <button
          type="button"
          disabled={!parentPath}
          onClick={() => parentPath && void load(parentPath)}
          className="flex h-6 w-6 items-center justify-center rounded text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-30"
          aria-label={t('projects.up')}
          title={t('projects.up')}
        >
          <span className="material-symbols-outlined text-[16px]">arrow_upward</span>
        </button>
        <span className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]" title={currentPath}>
          {currentPath}
        </span>
        {knowledgeBases.length > 0 && (
          <select
            className="h-6 max-w-[160px] rounded border border-[var(--color-border)] bg-[var(--color-surface)] px-1.5 text-[10px] text-[var(--color-text-secondary)] outline-none"
            value={kbId}
            onChange={(e) => setKbId(e.target.value)}
            aria-label={t('projects.field.knowledgeBase')}
          >
            {knowledgeBases.map((base) => (
              <option key={base.id} value={base.id}>
                {base.name}
              </option>
            ))}
          </select>
        )}
      </div>
      {loading ? (
        <div className="flex justify-center py-6">
          <div className="h-4 w-4 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
        </div>
      ) : error ? (
        <div className="px-3 py-3 text-xs text-[var(--color-error)]">{error}</div>
      ) : entries.length === 0 ? (
        <div className="px-3 py-5 text-center text-xs text-[var(--color-text-tertiary)]">{t('projects.filesEmpty')}</div>
      ) : (
        <div className="max-h-72 overflow-y-auto">
          {entries.map((entry) => (
            <div
              key={entry.path}
              className="flex items-center gap-2 border-b border-[var(--color-border)] px-2.5 py-1.5 last:border-b-0 hover:bg-[var(--color-surface-hover)]"
            >
              <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">
                {entry.isDirectory ? 'folder' : 'description'}
              </span>
              {entry.isDirectory ? (
                <button
                  type="button"
                  onClick={() => void load(entry.path)}
                  className="min-w-0 flex-1 truncate text-left text-xs text-[var(--color-text-primary)] hover:text-[var(--color-brand)]"
                >
                  {entry.name}
                </button>
              ) : (
                <>
                  <span className="min-w-0 flex-1 truncate text-xs text-[var(--color-text-primary)]" title={entry.path}>
                    {entry.name}
                  </span>
                  <button
                    type="button"
                    disabled={busyPath === entry.path}
                    onClick={() => void importToLibrary(entry.path)}
                    title={t('projects.addToLibrary')}
                    aria-label={t('projects.addToLibrary')}
                    className="flex h-6 w-6 flex-shrink-0 items-center justify-center rounded text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-brand)] disabled:opacity-40"
                  >
                    <span className="material-symbols-outlined text-[15px]">photo_library</span>
                  </button>
                  {knowledgeBases.length > 0 && (
                    <button
                      type="button"
                      disabled={busyPath === entry.path}
                      onClick={() => void addToKnowledge(entry.path)}
                      title={t('projects.addToKnowledge')}
                      aria-label={t('projects.addToKnowledge')}
                      className="flex h-6 w-6 flex-shrink-0 items-center justify-center rounded text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-brand)] disabled:opacity-40"
                    >
                      <span className="material-symbols-outlined text-[15px]">menu_book</span>
                    </button>
                  )}
                </>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

function ProjectEditor({
  project,
  onClose,
  onSaved,
}: {
  project: Project | null
  onClose: () => void
  onSaved: (project: Project) => void
}) {
  const t = useTranslation()
  const locale = useSettingsStore((s) => s.locale)
  const addToast = useUIStore((s) => s.addToast)
  const experts = useExpertStore((s) => s.experts)
  const fetchExperts = useExpertStore((s) => s.fetch)
  const bases = useKnowledgeBaseStore((s) => s.bases)
  const fetchBases = useKnowledgeBaseStore((s) => s.fetch)
  const [name, setName] = useState(project?.name ?? '')
  const [description, setDescription] = useState(project?.description ?? '')
  const [workDir, setWorkDir] = useState(project?.workDir ?? '')
  const [instructions, setInstructions] = useState(project?.instructions ?? '')
  const [expertId, setExpertId] = useState(project?.defaultExpertId ?? '')
  const [kbIds, setKbIds] = useState<string[]>(project?.knowledgeBaseIds ?? [])
  const [pinnedIds, setPinnedIds] = useState<string[]>(project?.pinnedItemIds ?? [])
  const [libraryItems, setLibraryItems] = useState<LibraryItem[]>([])
  const [color, setColor] = useState(project?.color ?? PROJECT_COLORS[0]!)
  const [saving, setSaving] = useState(false)

  useEffect(() => {
    void fetchExperts()
    void fetchBases()
    void libraryApi
      .items({ sort: 'recent', limit: 60 })
      .then((res) => setLibraryItems(res.items))
      .catch(() => setLibraryItems([]))
  }, [fetchExperts, fetchBases])

  const browse = async () => {
    const picked = await pickFolder(t('projects.chooseFolder'))
    if (picked) setWorkDir(picked)
  }

  const save = async () => {
    if (!workDir.trim()) return
    setSaving(true)
    const input: ProjectInput = {
      name: name.trim() || undefined,
      description,
      workDir: workDir.trim(),
      instructions,
      knowledgeBaseIds: kbIds,
      pinnedItemIds: pinnedIds,
      color,
      ...(expertId ? { defaultExpertId: expertId } : { clearDefaultExpert: true }),
    }
    try {
      const saved = project
        ? await projectsApi.update(project.id, input)
        : await projectsApi.create(input)
      addToast({ type: 'success', message: t('projects.saved') })
      onSaved(saved.project)
    } catch (err) {
      addToast({ type: 'error', message: err instanceof Error ? err.message : String(err) })
    } finally {
      setSaving(false)
    }
  }

  return (
    <Modal
      open
      onClose={saving ? () => {} : onClose}
      title={project ? t('projects.editTitle') : t('projects.newTitle')}
      width={600}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={saving}>{t('common.cancel')}</Button>
          <Button onClick={() => void save()} loading={saving} disabled={!workDir.trim()}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <FormField label={t('projects.field.folder')} group>
          <div className="flex items-center gap-2">
            <input
              className={INPUT_CLASS}
              value={workDir}
              onChange={(e) => setWorkDir(e.target.value)}
              placeholder="D:\\work\\my-project"
              aria-label={t('projects.field.folder')}
            />
            {canUseNativeDialogs() ? (
              <Button variant="secondary" size="sm" onClick={() => void browse()}>{t('common.browse')}</Button>
            ) : (
              <DirectoryPicker value={workDir} onChange={setWorkDir} />
            )}
          </div>
        </FormField>
        <FormField label={t('projects.field.name')}>
          <input className={INPUT_CLASS} value={name} onChange={(e) => setName(e.target.value)} placeholder={t('projects.field.namePlaceholder')} />
        </FormField>
        <FormField label={t('projects.field.description')}>
          <textarea className={`${INPUT_CLASS} min-h-[56px]`} value={description} onChange={(e) => setDescription(e.target.value)} />
        </FormField>
        <FormField label={t('projects.field.instructions')} hint={t('projects.field.instructionsHint')}>
          <textarea className={`${INPUT_CLASS} min-h-[96px] font-[var(--font-mono)]`} value={instructions} onChange={(e) => setInstructions(e.target.value)} />
        </FormField>
        <FormField label={t('projects.defaultExpert')}>
          <select className={INPUT_CLASS} value={expertId} onChange={(e) => setExpertId(e.target.value)}>
            <option value="">{t('projects.none')}</option>
            {experts.map((expert) => (
              <option key={expert.id} value={expert.id}>{localized(expert.name, locale)}</option>
            ))}
          </select>
        </FormField>
        <FormField label={t('projects.knowledgeBases')} group>
          {bases.length === 0 ? (
            <span className="text-xs text-[var(--color-text-tertiary)]">{t('composer.knowledge.empty')}</span>
          ) : (
            <div className="flex flex-wrap gap-1.5">
              {bases.map((base) => {
                const on = kbIds.includes(base.id)
                return (
                  <ToggleChip
                    key={base.id}
                    active={on}
                    onClick={() => setKbIds(on ? kbIds.filter((id) => id !== base.id) : [...kbIds, base.id])}
                  >
                    {base.name}
                  </ToggleChip>
                )
              })}
            </div>
          )}
        </FormField>
        <FormField label={t('projects.pinnedItems')} hint={t('projects.pinnedHint')} group>
          {libraryItems.length === 0 ? (
            <span className="text-xs text-[var(--color-text-tertiary)]">{t('projects.pinnedEmpty')}</span>
          ) : (
            <div className="flex max-h-24 flex-wrap gap-1.5 overflow-y-auto">
              {libraryItems.map((item) => {
                const on = pinnedIds.includes(item.id)
                return (
                  <ToggleChip
                    key={item.id}
                    active={on}
                    onClick={() =>
                      setPinnedIds(on ? pinnedIds.filter((id) => id !== item.id) : [...pinnedIds, item.id])
                    }
                  >
                    {item.title}
                  </ToggleChip>
                )
              })}
            </div>
          )}
        </FormField>
        <FormField label={t('projects.field.color')} group>
          <div className="flex gap-2">
            {PROJECT_COLORS.map((value) => (
              <button
                key={value}
                type="button"
                onClick={() => setColor(value)}
                aria-label={value}
                aria-pressed={color === value}
                className={`h-6 w-6 rounded-full ${color === value ? 'ring-2 ring-offset-2 ring-[var(--color-border-focus)]' : ''}`}
                style={{ backgroundColor: value }}
              />
            ))}
          </div>
        </FormField>
      </div>
    </Modal>
  )
}
