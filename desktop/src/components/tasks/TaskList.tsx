// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useState } from 'react'
import type { CronTask } from '../../types/task'
import { TaskRow } from './TaskRow'
import { useTranslation } from '../../i18n'
import { useTaskStore } from '../../stores/taskStore'
import { useUIStore } from '../../stores/uiStore'

export type TaskTab = 'all' | 'active' | 'paused'

type Props = {
  tasks: CronTask[]
  filteredTasks: CronTask[]
  tab: TaskTab
  onTabChange: (tab: TaskTab) => void
  searchQuery: string
  onSearchChange: (value: string) => void
  onOpenRecentRuns: () => void
  onClearFilters: () => void
}

export function TaskList({
  tasks,
  filteredTasks,
  tab,
  onTabChange,
  searchQuery,
  onSearchChange,
  onOpenRecentRuns,
  onClearFilters,
}: Props) {
  const t = useTranslation()
  const batchTasks = useTaskStore((s) => s.batchTasks)
  const batchBusy = useTaskStore((s) => s.batchBusy)
  const addToast = useUIStore((s) => s.addToast)
  const [expandedLogsId, setExpandedLogsId] = useState<string | null>(null)
  const [bulkMode, setBulkMode] = useState(false)
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set())
  const [pendingDelete, setPendingDelete] = useState(false)

  const counts = useMemo(() => {
    const active = tasks.filter((task) => task.enabled).length
    return { all: tasks.length, active, paused: tasks.length - active }
  }, [tasks])

  useEffect(() => {
    setSelectedIds((prev) => {
      const valid = new Set(tasks.map((task) => task.id))
      const next = new Set<string>()
      let changed = false
      for (const id of prev) {
        if (valid.has(id)) next.add(id)
        else changed = true
      }
      return changed ? next : prev
    })
  }, [tasks])

  useEffect(() => {
    if (!bulkMode) {
      setSelectedIds(new Set())
      setPendingDelete(false)
    }
  }, [bulkMode])

  const visibleIds = useMemo(() => filteredTasks.map((task) => task.id), [filteredTasks])
  const allVisibleSelected = visibleIds.length > 0 && visibleIds.every((id) => selectedIds.has(id))

  const toggleSelectAll = () => {
    if (allVisibleSelected) {
      setSelectedIds((prev) => {
        const next = new Set(prev)
        for (const id of visibleIds) next.delete(id)
        return next
      })
      return
    }
    setSelectedIds((prev) => {
      const next = new Set(prev)
      for (const id of visibleIds) next.add(id)
      return next
    })
  }

  const runBatch = async (action: 'enable' | 'pause' | 'delete') => {
    const ids = [...selectedIds]
    if (ids.length === 0) return
    setPendingDelete(false)
    try {
      const res = await batchTasks(action, ids)
      const failed = res.results.filter((item) => !item.ok).length
      if (failed > 0) {
        addToast({
          type: 'warning',
          message: t('tasks.batchPartial', { ok: res.results.length - failed, failed }),
        })
      } else {
        const key =
          action === 'delete'
            ? 'tasks.batchDeleted'
            : action === 'enable'
              ? 'tasks.batchEnabled'
              : 'tasks.batchPaused'
        addToast({ type: 'success', message: t(key, { n: ids.length }) })
      }
      setSelectedIds(new Set())
      if (action === 'delete') setBulkMode(false)
    } catch (err) {
      addToast({
        type: 'error',
        message: err instanceof Error ? err.message : String(err),
      })
    }
  }

  const tabs: Array<{ key: TaskTab; label: string; count: number }> = [
    { key: 'all', label: t('tasks.tabs.all'), count: counts.all },
    { key: 'active', label: t('tasks.tabs.active'), count: counts.active },
    { key: 'paused', label: t('tasks.tabs.paused'), count: counts.paused },
  ]

  return (
    <div>
      <div className="mb-4 flex flex-wrap items-center gap-2">
        <div className="flex items-center gap-1 rounded-xl bg-[var(--color-surface-container-low)] p-1">
          {tabs.map((item) => (
            <button
              key={item.key}
              type="button"
              onClick={() => onTabChange(item.key)}
              className={`inline-flex h-7 items-center gap-1 rounded-lg px-3 text-xs font-medium transition-colors ${
                tab === item.key
                  ? 'bg-[var(--color-surface)] text-[var(--color-text-primary)] shadow-sm'
                  : 'text-[var(--color-text-tertiary)] hover:text-[var(--color-text-secondary)]'
              }`}
            >
              {item.label} ({item.count})
            </button>
          ))}
        </div>

        <div className="ml-auto flex flex-wrap items-center gap-2">
          <div className="relative">
            <span className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">
              search
            </span>
            <input
              type="text"
              value={searchQuery}
              onChange={(event) => onSearchChange(event.target.value)}
              placeholder={t('tasks.searchPlaceholder')}
              className="h-8 w-48 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] pl-8 pr-2.5 text-xs text-[var(--color-text-primary)] outline-none placeholder:text-[var(--color-text-tertiary)] focus:border-[var(--color-border-focus)]"
            />
          </div>
          <button
            type="button"
            onClick={onOpenRecentRuns}
            className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)]"
          >
            <span className="material-symbols-outlined text-[15px]">history</span>
            {t('tasks.recentRuns')}
          </button>
          <button
            type="button"
            onClick={() => setBulkMode((value) => !value)}
            className={`inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-xs font-medium transition-colors ${
              bulkMode
                ? 'border-[var(--color-brand)] bg-[var(--color-brand)]/10 text-[var(--color-brand)]'
                : 'border-[var(--color-border)] bg-[var(--color-surface)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
            }`}
          >
            <span className="material-symbols-outlined text-[15px]">checklist</span>
            {bulkMode ? t('tasks.bulkDone') : t('tasks.bulkManage')}
          </button>
        </div>
      </div>

      {bulkMode && (
        <div className="mb-3 flex flex-wrap items-center gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2">
          <label className="flex items-center gap-2 text-xs text-[var(--color-text-primary)]">
            <input
              type="checkbox"
              checked={allVisibleSelected}
              onChange={toggleSelectAll}
              className="h-4 w-4 accent-[var(--color-brand)]"
            />
            {t('tasks.selectAll')}
          </label>
          <span className="text-xs text-[var(--color-text-tertiary)]">
            {t('tasks.selectedCount', { n: selectedIds.size })}
          </span>
          {pendingDelete ? (
            <div className="ml-auto flex flex-wrap items-center gap-2">
              <span className="text-xs text-[var(--color-error)]">
                {t('tasks.batchDeleteConfirm', { n: selectedIds.size })}
              </span>
              <button
                type="button"
                onClick={() => setPendingDelete(false)}
                className="h-7 rounded-lg border border-[var(--color-border)] px-2.5 text-xs text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
              >
                {t('common.cancel')}
              </button>
              <button
                type="button"
                disabled={batchBusy}
                onClick={() => void runBatch('delete')}
                className="h-7 rounded-lg bg-[var(--color-error)] px-2.5 text-xs font-medium text-[var(--color-on-error)] disabled:opacity-50"
              >
                {t('common.delete')}
              </button>
            </div>
          ) : (
            <div className="ml-auto flex flex-wrap items-center gap-2">
              <button
                type="button"
                disabled={selectedIds.size === 0 || batchBusy}
                onClick={() => void runBatch('enable')}
                className="h-7 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 text-xs text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-40"
              >
                {t('common.enable')}
              </button>
              <button
                type="button"
                disabled={selectedIds.size === 0 || batchBusy}
                onClick={() => void runBatch('pause')}
                className="h-7 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 text-xs text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-40"
              >
                {t('common.disable')}
              </button>
              <button
                type="button"
                disabled={selectedIds.size === 0 || batchBusy}
                onClick={() => setPendingDelete(true)}
                className="h-7 rounded-lg border border-[var(--color-error)]/30 px-2.5 text-xs text-[var(--color-error)] hover:bg-[var(--color-error)]/10 disabled:opacity-40"
              >
                {t('common.delete')}
              </button>
            </div>
          )}
        </div>
      )}

      {filteredTasks.length === 0 ? (
        <div className="rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface)] px-6 py-12 text-center">
          <div className="mx-auto mb-3 flex h-11 w-11 items-center justify-center rounded-full bg-[var(--color-surface-container-low)]">
            <span className="material-symbols-outlined text-[22px] text-[var(--color-text-tertiary)]">search_off</span>
          </div>
          <div className="text-sm font-medium text-[var(--color-text-primary)]">{t('tasks.noMatchTitle')}</div>
          <p className="mt-1 text-xs text-[var(--color-text-tertiary)]">{t('tasks.noMatchDesc')}</p>
          <button
            type="button"
            onClick={onClearFilters}
            className="mt-4 rounded-lg border border-[var(--color-border)] px-3 py-1.5 text-xs text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
          >
            {t('tasks.clearFilters')}
          </button>
        </div>
      ) : (
        <div className="grid gap-3">
          {filteredTasks.map((task) => (
            <TaskRow
              key={task.id}
              task={task}
              showLogs={expandedLogsId === task.id}
              onToggleLogs={() => setExpandedLogsId(expandedLogsId === task.id ? null : task.id)}
              bulkMode={bulkMode}
              selected={selectedIds.has(task.id)}
              onSelect={(checked) =>
                setSelectedIds((prev) => {
                  const next = new Set(prev)
                  if (checked) next.add(task.id)
                  else next.delete(task.id)
                  return next
                })
              }
            />
          ))}
        </div>
      )}
    </div>
  )
}
