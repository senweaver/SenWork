// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useState } from 'react'
import { createPortal } from 'react-dom'
import styles from './WorkspacePage.module.css'
import { useTaskStore } from '../stores/taskStore'
import { useUIStore } from '../stores/uiStore'
import { useTranslation } from '../i18n'
import { Button } from '../components/shared/Button'
import { TaskList, type TaskTab } from '../components/tasks/TaskList'
import { TaskEmptyState } from '../components/tasks/TaskEmptyState'
import { NewTaskModal } from '../components/tasks/NewTaskModal'
import { TaskRunHistoryModal } from '../components/tasks/TaskRunHistoryModal'
import { useAnchoredDropdown } from '../hooks/useAnchoredDropdown'
import { TASK_TEMPLATES, type TaskTemplate } from '../lib/taskTemplates'
import { systemSettingsApi } from '../api/systemSettings'

export function Automations() {
  const tasks = useTaskStore((s) => s.tasks)
  const fetchTasks = useTaskStore((s) => s.fetchTasks)
  const isLoading = useTaskStore((s) => s.isLoading)
  const error = useTaskStore((s) => s.error)
  const clearError = useTaskStore((s) => s.clearError)
  const openSettingsOverlay = useUIStore((s) => s.openSettingsOverlay)
  const t = useTranslation()
  const [initialized, setInitialized] = useState(false)
  const [tab, setTab] = useState<TaskTab>('all')
  const [searchQuery, setSearchQuery] = useState('')
  const [createOpen, setCreateOpen] = useState(false)
  const [pendingTemplate, setPendingTemplate] = useState<TaskTemplate | null>(null)
  const [runsOpen, setRunsOpen] = useState(false)
  const [schedulerEnabled, setSchedulerEnabled] = useState<boolean | null>(null)
  const [newMenuOpen, setNewMenuOpen] = useState(false)

  const newMenu = useAnchoredDropdown<HTMLButtonElement>(
    newMenuOpen,
    () => setNewMenuOpen(false),
    { align: 'right', estimatedHeight: 430 },
  )

  useEffect(() => {
    fetchTasks().then(() => setInitialized(true))
  }, [fetchTasks])

  useEffect(() => {
    let alive = true
    void systemSettingsApi
      .getCronSettings()
      .then((res) => {
        if (alive) setSchedulerEnabled(res.enabled)
      })
      .catch(() => {
        if (alive) setSchedulerEnabled(null)
      })
    return () => {
      alive = false
    }
  }, [])

  useEffect(() => {
    const timer = globalThis.setInterval(() => {
      if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return
      void fetchTasks()
    }, 15000)
    return () => globalThis.clearInterval(timer)
  }, [fetchTasks])

  const filteredTasks = useMemo(() => {
    const query = searchQuery.trim().toLowerCase()
    return tasks.filter((task) => {
      if (tab === 'active' && !task.enabled) return false
      if (tab === 'paused' && task.enabled) return false
      if (!query) return true
      const haystack = [
        task.name,
        task.description || '',
        task.prompt || '',
        task.command || '',
        task.computer?.recording || '',
        task.computer?.task || '',
      ]
        .join(' ')
        .toLowerCase()
      return haystack.includes(query)
    })
  }, [tasks, tab, searchQuery])

  const openCreate = (template: TaskTemplate | null = null) => {
    setNewMenuOpen(false)
    setPendingTemplate(template)
    setCreateOpen(true)
  }

  const clearFilters = () => {
    setTab('all')
    setSearchQuery('')
  }

  return (
    <div className={`${styles.page} flex-1 overflow-y-auto`}>
      <div className="mx-auto w-full max-w-[1080px] px-6 py-5">
        <div className="mb-4 flex flex-wrap items-start justify-between gap-3">
          <div>
            <h1 className="text-lg font-semibold text-[var(--color-text-primary)]">
              {t('automations.page.title')}
            </h1>
            <p className="mt-0.5 text-xs text-[var(--color-text-tertiary)]">
              {t('automations.page.subtitle')}
            </p>
          </div>
          <div className="flex items-center gap-2">
            {tasks.length > 0 && (
              <Button size="sm" variant="secondary" onClick={() => setRunsOpen(true)}>
                <span className="material-symbols-outlined text-[15px]">history</span>
                {t('tasks.recentRuns')}
              </Button>
            )}
            <div className="relative">
              <button
                ref={newMenu.triggerRef}
                type="button"
                onClick={() => setNewMenuOpen((value) => !value)}
                className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[var(--color-brand)] px-3 text-[13px] font-medium text-[var(--color-on-primary)] transition-opacity hover:opacity-90"
              >
                <span className="material-symbols-outlined text-[16px]">add</span>
                {t('tasks.newTask')}
                <span className="material-symbols-outlined text-[14px]">expand_more</span>
              </button>
              {newMenuOpen && newMenu.style && createPortal(
                <div
                  ref={newMenu.menuRef}
                  style={newMenu.style}
                  className={`${styles.surface} w-72 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] py-1 shadow-xl`}
                >
                  <button
                    type="button"
                    onClick={() => openCreate(null)}
                    className="flex w-full items-center gap-2.5 px-3 py-2 text-left text-xs text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]"
                  >
                    <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">add_circle</span>
                    {t('tasks.blankTask')}
                  </button>
                  <div className="my-1 h-px bg-[var(--color-border)]" />
                  <div className="px-3 py-1 text-[10px] font-semibold uppercase tracking-wide text-[var(--color-text-tertiary)]">
                    {t('taskTemplates.sectionTitle')}
                  </div>
                  <div className="max-h-[300px] overflow-y-auto">
                    {TASK_TEMPLATES.map((template) => (
                      <button
                        key={template.id}
                        type="button"
                        onClick={() => openCreate(template)}
                        className="flex w-full items-start gap-2.5 px-3 py-2 text-left hover:bg-[var(--color-surface-hover)]"
                      >
                        <span className="material-symbols-outlined mt-0.5 text-[16px] text-[var(--color-text-tertiary)]">
                          {template.icon}
                        </span>
                        <span className="min-w-0 flex-1">
                          <span className="block truncate text-xs font-medium text-[var(--color-text-primary)]">
                            {t(template.nameKey)}
                          </span>
                          <span className="mt-0.5 line-clamp-1 block text-[11px] text-[var(--color-text-tertiary)]">
                            {t(template.descriptionKey)}
                          </span>
                        </span>
                      </button>
                    ))}
                  </div>
                </div>,
                newMenu.portalTarget,
              )}
            </div>
          </div>
        </div>

        <div className={`mb-4 flex flex-wrap items-center gap-2 rounded-xl border px-3 py-2 text-xs ${
          schedulerEnabled === false
            ? 'border-[var(--color-warning)]/35 bg-[var(--color-warning)]/10 text-[var(--color-warning)]'
            : 'border-[var(--color-border)] bg-[var(--color-surface-container-low)] text-[var(--color-text-tertiary)]'
        }`}>
          <span className="material-symbols-outlined text-[16px]">
            {schedulerEnabled === false ? 'warning' : 'schedule'}
          </span>
          <span className="min-w-0 flex-1">
            {schedulerEnabled === false
              ? t('automations.page.schedulerDisabled')
              : t('automations.page.desktopNotice')}
          </span>
          {schedulerEnabled === false && (
            <button
              type="button"
              onClick={() => openSettingsOverlay()}
              className="rounded-md border border-current/30 px-2 py-0.5 text-xs font-medium hover:bg-current/10"
            >
              {t('automations.page.openSettings')}
            </button>
          )}
        </div>

        {error && (
          <div className="mb-4 flex items-start gap-2 rounded-xl border border-[var(--color-error)]/30 bg-[var(--color-error)]/10 px-3 py-2.5 text-xs text-[var(--color-error)]">
            <span className="material-symbols-outlined text-[16px]">error</span>
            <div className="min-w-0 flex-1 whitespace-pre-wrap">{error}</div>
            <button
              type="button"
              onClick={() => {
                clearError()
                void fetchTasks()
              }}
              className="shrink-0 rounded-md border border-current/30 px-2 py-0.5 text-xs font-medium hover:bg-current/10"
            >
              {t('common.retry')}
            </button>
            <button
              type="button"
              onClick={clearError}
              className="material-symbols-outlined shrink-0 text-[16px] opacity-70 hover:opacity-100"
            >
              close
            </button>
          </div>
        )}

        {!initialized && isLoading ? (
          <div className="flex items-center justify-center py-20">
            <div className="h-6 w-6 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
          </div>
        ) : tasks.length === 0 ? (
          <TaskEmptyState onCreateTask={(template) => openCreate(template ?? null)} />
        ) : (
          <TaskList
            tasks={tasks}
            filteredTasks={filteredTasks}
            tab={tab}
            onTabChange={setTab}
            searchQuery={searchQuery}
            onSearchChange={setSearchQuery}
            onOpenRecentRuns={() => setRunsOpen(true)}
            onClearFilters={clearFilters}
          />
        )}
      </div>

      {createOpen && (
        <NewTaskModal
          open
          template={pendingTemplate}
          onClose={() => {
            setCreateOpen(false)
            setPendingTemplate(null)
          }}
        />
      )}

      <TaskRunHistoryModal open={runsOpen} onClose={() => setRunsOpen(false)} />
    </div>
  )
}
