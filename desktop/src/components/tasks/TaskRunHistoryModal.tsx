// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useState } from 'react'
import { Modal } from '../shared/Modal'
import { Button } from '../shared/Button'
import { useTaskStore } from '../../stores/taskStore'
import { useTranslation } from '../../i18n'
import type { TaskRun } from '../../types/task'
import { TaskRunItem } from './TaskRunsPanel'

type Props = {
  open: boolean
  onClose: () => void
}

export function TaskRunHistoryModal({ open, onClose }: Props) {
  const t = useTranslation()
  const fetchAllRuns = useTaskStore((s) => s.fetchAllRuns)
  const [runs, setRuns] = useState<TaskRun[]>([])
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [refreshKey, setRefreshKey] = useState(0)

  useEffect(() => {
    if (!open) return
    let alive = true
    setLoading(true)
    void fetchAllRuns(80)
      .then((result) => {
        if (!alive) return
        setRuns(result)
        setError(null)
      })
      .catch((err) => {
        if (!alive) return
        setError(err instanceof Error ? err.message : String(err))
      })
      .finally(() => {
        if (alive) setLoading(false)
      })
    return () => {
      alive = false
    }
  }, [open, fetchAllRuns, refreshKey])

  const hasRunning = runs.some((run) => run.status === 'running')
  useEffect(() => {
    if (!open || !hasRunning) return
    const timer = globalThis.setInterval(() => setRefreshKey((value) => value + 1), 2500)
    return () => globalThis.clearInterval(timer)
  }, [open, hasRunning])

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={t('tasks.recentRunsTitle')}
      titleClassName="text-sm font-semibold text-[var(--color-text-primary)]"
      width={720}
      footer={
        <>
          <Button size="sm" variant="secondary" onClick={() => setRefreshKey((value) => value + 1)} loading={loading}>
            {t('tasks.refresh')}
          </Button>
          <Button size="sm" onClick={onClose}>{t('tasks.close')}</Button>
        </>
      }
    >
      <div className="overflow-hidden rounded-xl border border-[var(--color-border)]">
        {loading && runs.length === 0 ? (
          <div className="flex items-center justify-center py-10">
            <div className="h-5 w-5 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
          </div>
        ) : error ? (
          <div className="px-4 py-8 text-center text-xs text-[var(--color-error)]">{error}</div>
        ) : runs.length === 0 ? (
          <div className="px-4 py-8 text-center text-xs text-[var(--color-text-tertiary)]">
            {t('tasks.noRecentRuns')}
          </div>
        ) : (
          <div className="max-h-[55vh] divide-y divide-[var(--color-border)] overflow-y-auto">
            {runs.map((run) => (
              <TaskRunItem key={`${run.taskId}-${run.id}`} run={run} showTaskName onAfterOpen={onClose} />
            ))}
          </div>
        )}
      </div>
    </Modal>
  )
}
