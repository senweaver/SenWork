// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useState } from 'react'
import type { RefObject } from 'react'
import { createPortal } from 'react-dom'
import styles from '../../pages/WorkspacePage.module.css'
import type { CronTask } from '../../types/task'
import { useTaskStore } from '../../stores/taskStore'
import { useChatStore } from '../../stores/chatStore'
import { useTabStore } from '../../stores/tabStore'
import { useUIStore } from '../../stores/uiStore'
import { useTranslation } from '../../i18n'
import { useAnchoredDropdown } from '../../hooks/useAnchoredDropdown'
import { describeTrigger } from '../../lib/cronDescribe'
import { Button } from '../shared/Button'
import { TaskRunsPanel } from './TaskRunsPanel'
import { NewTaskModal } from './NewTaskModal'

type Props = {
  task: CronTask
  showLogs: boolean
  onToggleLogs: () => void
  bulkMode?: boolean
  selected?: boolean
  onSelect?: (checked: boolean) => void
}

type ConfirmAction = 'delete' | null

function taskSummary(task: CronTask): string {
  if (task.description?.trim()) return task.description.trim()
  if (task.type === 'computer' && task.computer) {
    return task.computer.mode === 'replay'
      ? `${task.computer.recording || ''}`
      : task.computer.task || ''
  }
  if (task.type === 'shell') return task.command || ''
  return task.prompt || ''
}

function nextRunText(task: CronTask, t: (key: any, params?: Record<string, string | number>) => string): string {
  if (!task.enabled) return t('tasks.pausedLabel')
  if (!task.nextRunAt) return t('tasks.noNextRun')
  const diff = task.nextRunAt - Date.now()
  if (diff <= 0) return t('tasks.nextRunNow')
  const minutes = Math.ceil(diff / 60_000)
  if (minutes < 60) return t('tasks.nextRunMinutes', { n: minutes })
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return t('tasks.nextRunHours', { n: hours })
  return t('tasks.nextRunDays', { n: Math.floor(hours / 24) })
}

export function TaskRow({
  task,
  showLogs,
  onToggleLogs,
  bulkMode = false,
  selected = false,
  onSelect,
}: Props) {
  const deleteTask = useTaskStore((s) => s.deleteTask)
  const updateTask = useTaskStore((s) => s.updateTask)
  const runTask = useTaskStore((s) => s.runTask)
  const fetchTaskRuns = useTaskStore((s) => s.fetchTaskRuns)
  const fetchTasks = useTaskStore((s) => s.fetchTasks)
  const busy = useTaskStore((s) => !!s.busyIds[task.id])
  const connectToSession = useChatStore((s) => s.connectToSession)
  const openTab = useTabStore((s) => s.openTab)
  const addToast = useUIStore((s) => s.addToast)
  const t = useTranslation()
  const [showEdit, setShowEdit] = useState(false)
  const [showMenu, setShowMenu] = useState(false)
  const [isRunning, setIsRunning] = useState(false)
  const [opening, setOpening] = useState(false)
  const [confirmAction, setConfirmAction] = useState<ConfirmAction>(null)
  const [logsRefreshKey, setLogsRefreshKey] = useState(0)
  const menu = useAnchoredDropdown<HTMLButtonElement>(
    showMenu && !confirmAction,
    () => setShowMenu(false),
    { align: 'right', estimatedHeight: 210 },
  )

  const taskType = task.type ?? (task.computer ? 'computer' : 'agent')
  const typeLabel = t(`tasks.type.${taskType}` as any)
  const typeIcon = taskType === 'computer' ? 'computer' : taskType === 'shell' ? 'terminal' : 'smart_toy'
  const runningNow = busy || isRunning
  const summary = taskSummary(task)

  const handleRunNow = async () => {
    if (runningNow || !task.enabled) return
    setIsRunning(true)
    if (!showLogs) onToggleLogs()
    try {
      await runTask(task.id)
      setLogsRefreshKey((k) => k + 1)
      globalThis.setTimeout(() => setLogsRefreshKey((k) => k + 1), 800)
      addToast({ type: 'success', message: t('tasks.startedToast', { name: task.name }) })
    } catch (err) {
      addToast({
        type: 'error',
        message: err instanceof Error ? err.message : String(err),
      })
    } finally {
      setIsRunning(false)
    }
  }

  const handleToggle = async () => {
    try {
      await updateTask(task.id, { enabled: !task.enabled })
    } catch (err) {
      addToast({
        type: 'error',
        message: err instanceof Error ? err.message : String(err),
      })
    }
  }

  const handleDelete = async () => {
    setConfirmAction(null)
    setShowMenu(false)
    try {
      await deleteTask(task.id)
      addToast({ type: 'success', message: t('tasks.deletedToast') })
    } catch (err) {
      addToast({
        type: 'error',
        message: err instanceof Error ? err.message : String(err),
      })
    }
  }

  const handleOpenTask = async () => {
    setShowMenu(false)
    if (opening) return
    setOpening(true)
    try {
      const runs = await fetchTaskRuns(task.id)
      const latest = runs.find((item) => !!item.sessionId)
      if (latest?.sessionId) {
        openTab(latest.sessionId, task.name || latest.taskName)
        connectToSession(latest.sessionId)
        return
      }
      if (!showLogs) onToggleLogs()
      addToast({ type: 'info', message: t('tasks.noSessionYet') })
    } catch (err) {
      addToast({
        type: 'error',
        message: err instanceof Error ? err.message : String(err),
      })
    } finally {
      setOpening(false)
    }
  }

  const iconBtn = 'inline-flex h-8 w-8 items-center justify-center rounded-lg transition-colors'
  const menuItem = 'flex items-center gap-2.5 w-full px-3 py-2 text-xs text-left rounded-lg transition-colors'

  return (
    <div>
      <div className="group rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4 transition-all hover:border-[var(--color-border-focus)] hover:shadow-sm">
        <div className="flex items-start gap-3">
          {bulkMode && (
            <input
              type="checkbox"
              checked={selected}
              onChange={(e) => onSelect?.(e.target.checked)}
              className="mt-1 h-4 w-4 shrink-0 accent-[var(--color-brand)]"
            />
          )}
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <div className="truncate text-sm font-semibold text-[var(--color-text-primary)]">
                {task.name}
              </div>
              <span className="inline-flex items-center gap-1 rounded-md bg-[var(--color-surface-container-low)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--color-text-tertiary)]">
                <span className="material-symbols-outlined text-[12px]">{typeIcon}</span>
                {typeLabel}
              </span>
              {task.lastResult === 'error' && (
                <span className="inline-flex items-center gap-1 rounded-md bg-[var(--color-error)]/10 px-1.5 py-0.5 text-[10px] font-medium text-[var(--color-error)]">
                  <span className="material-symbols-outlined text-[12px]">error</span>
                  {t('tasks.lastRunFailed')}
                </span>
              )}
              {task.lastResult === 'ok' && (
                <span className="inline-flex items-center gap-1 rounded-md bg-[var(--color-success)]/10 px-1.5 py-0.5 text-[10px] font-medium text-[var(--color-success)]">
                  <span className="material-symbols-outlined text-[12px]">check_circle</span>
                  {t('tasks.lastRunOk')}
                </span>
              )}
            </div>
            <p className={`mt-1 line-clamp-2 min-h-[32px] text-xs leading-relaxed ${summary ? 'text-[var(--color-text-secondary)]' : 'italic text-[var(--color-text-tertiary)]'}`}>
              {summary || t('tasks.noDescription')}
            </p>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            <button
              type="button"
              role="switch"
              aria-checked={task.enabled}
              onClick={() => void handleToggle()}
              className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors ${
                task.enabled ? 'bg-[var(--color-brand)]' : 'bg-[var(--color-surface-hover)] border border-[var(--color-border)]'
              }`}
              title={task.enabled ? t('common.disable') : t('common.enable')}
            >
              <span
                className={`inline-block h-4 w-4 transform rounded-full bg-white shadow transition-transform ${
                  task.enabled ? 'translate-x-[18px]' : 'translate-x-0.5'
                }`}
              />
            </button>
          </div>
        </div>

        <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-[var(--color-border)] pt-3">
          <span className="inline-flex min-w-0 items-center gap-1.5 text-xs text-[var(--color-text-tertiary)]" title={describeTrigger(task, t)}>
            <span className="material-symbols-outlined text-[14px]">schedule</span>
            <span className="truncate">{describeTrigger(task, t)}</span>
          </span>

          <span className="ml-auto inline-flex items-center gap-1 text-xs text-[var(--color-text-tertiary)]">
            <span className="material-symbols-outlined text-[14px]">avg_pace</span>
            {nextRunText(task, t)}
          </span>

          <div className="flex items-center gap-0.5">
            <button
              type="button"
              onClick={() => void handleRunNow()}
              disabled={runningNow || !task.enabled}
              className={`${iconBtn} ${task.enabled ? 'text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-brand)]' : 'cursor-not-allowed text-[var(--color-text-tertiary)] opacity-40'}`}
              title={task.enabled ? t('tasks.runNow') : t('tasks.pausedLabel')}
            >
              <span className={`material-symbols-outlined text-[17px] ${runningNow ? 'animate-spin' : ''}`}>
                {runningNow ? 'sync' : 'play_arrow'}
              </span>
            </button>
            <button
              type="button"
              onClick={onToggleLogs}
              className={`${iconBtn} ${showLogs ? 'bg-[var(--color-surface-selected)] text-[var(--color-brand)]' : 'text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)]'}`}
              title={t('tasks.viewLogs')}
            >
              <span className="material-symbols-outlined text-[17px]">receipt_long</span>
            </button>
            <button
              type="button"
              onClick={() => setShowEdit(true)}
              className={`${iconBtn} text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)]`}
              title={t('tasks.edit')}
            >
              <span className="material-symbols-outlined text-[17px]">edit</span>
            </button>
            <div className="relative">
              <button
                ref={menu.triggerRef}
                type="button"
                onClick={() => { setShowMenu(!showMenu); setConfirmAction(null) }}
                className={`${iconBtn} text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)]`}
              >
                <span className="material-symbols-outlined text-[17px]">more_horiz</span>
              </button>

              {showMenu && !confirmAction && menu.style && createPortal(
                <div
                  ref={menu.menuRef}
                  style={menu.style}
                  className={`${styles.surface} w-48 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] shadow-lg py-1`}
                >
                  <button
                    type="button"
                    onClick={() => { setShowMenu(false); onToggleLogs() }}
                    className={`${menuItem} text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]`}
                  >
                    <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">receipt_long</span>
                    {t('tasks.viewLogs')}
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleOpenTask()}
                    disabled={opening}
                    className={`${menuItem} text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-50`}
                  >
                    <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">
                      {opening ? 'sync' : 'open_in_new'}
                    </span>
                    {t('tasks.openTask')}
                  </button>
                  <button
                    type="button"
                    onClick={() => { setShowMenu(false); setShowEdit(true) }}
                    className={`${menuItem} text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]`}
                  >
                    <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">edit</span>
                    {t('tasks.edit')}
                  </button>
                  <div className="my-1 h-px bg-[var(--color-border)]" />
                  <button
                    type="button"
                    onClick={() => setConfirmAction('delete')}
                    className={`${menuItem} text-[var(--color-error)] hover:bg-[var(--color-error-container)]/18`}
                  >
                    <span className="material-symbols-outlined text-[16px]">delete</span>
                    {t('common.delete')}
                  </button>
                </div>,
                menu.portalTarget,
              )}

              {confirmAction === 'delete' && (
                <ConfirmPopover
                  anchorRef={menu.triggerRef}
                  message={t('tasks.confirmDelete')}
                  confirmLabel={t('common.delete')}
                  onConfirm={() => void handleDelete()}
                  onCancel={() => { setConfirmAction(null); setShowMenu(false) }}
                  cancelLabel={t('common.cancel')}
                  variant="error"
                />
              )}
            </div>
          </div>
        </div>
      </div>

      {showLogs && (
        <div className="mt-2">
          <TaskRunsPanel
            taskId={task.id}
            onClose={onToggleLogs}
            refreshKey={logsRefreshKey}
            onRunFinished={() => void fetchTasks()}
          />
        </div>
      )}

      {showEdit && (
        <NewTaskModal open editTask={task} onClose={() => setShowEdit(false)} />
      )}
    </div>
  )
}

function ConfirmPopover({
  anchorRef,
  message,
  confirmLabel,
  onConfirm,
  onCancel,
  cancelLabel,
  variant = 'brand',
}: {
  anchorRef: RefObject<HTMLElement | null>
  message: string
  confirmLabel: string
  onConfirm: () => void
  onCancel: () => void
  cancelLabel: string
  variant?: 'brand' | 'error'
}) {
  const { menuRef, style, portalTarget } = useAnchoredDropdown(true, onCancel, {
    anchorRef,
    align: 'right',
    estimatedHeight: 120,
    gap: 6,
  })
  if (!style) return null
  return createPortal(
    <div
      ref={menuRef}
      style={style}
      className={`${styles.surface} w-52 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] shadow-lg p-3`}
    >
      <p className="mb-2.5 text-xs text-[var(--color-text-tertiary)]">{message}</p>
      <div className="flex flex-wrap justify-end gap-1.5">
        <Button size="sm" variant="secondary" onClick={onCancel}>{cancelLabel}</Button>
        <Button size="sm" variant={variant === 'error' ? 'danger' : 'primary'} onClick={onConfirm}>
          {confirmLabel}
        </Button>
      </div>
    </div>,
    portalTarget,
  )
}
