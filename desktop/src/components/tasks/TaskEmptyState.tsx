// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { Button } from '../shared/Button'
import { useTranslation } from '../../i18n'
import { TASK_TEMPLATES, type TaskTemplate } from '../../lib/taskTemplates'

type Props = {
  onCreateTask: (template?: TaskTemplate) => void
}

export function TaskEmptyState({ onCreateTask }: Props) {
  const t = useTranslation()
  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-col items-center justify-center rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface)] px-6 py-12">
        <div className="mb-4 flex h-14 w-14 items-center justify-center rounded-full bg-[var(--color-surface-container)]">
          <span className="material-symbols-outlined text-[28px] text-[var(--color-text-tertiary)]">
            alarm
          </span>
        </div>
        <h3 className="mb-1 text-sm font-semibold text-[var(--color-text-primary)]">
          {t('tasks.emptyTitle')}
        </h3>
        <p className="mb-4 max-w-md text-center text-xs text-[var(--color-text-tertiary)]">
          {t('tasks.emptyDesc')}
        </p>
        <Button size="sm" onClick={() => onCreateTask()}>
          {t('tasks.newTask')}
        </Button>
      </div>

      <div>
        <div className="mb-3">
          <h3 className="text-sm font-semibold text-[var(--color-text-primary)]">
            {t('taskTemplates.sectionTitle')}
          </h3>
          <p className="mt-0.5 text-xs text-[var(--color-text-tertiary)]">
            {t('taskTemplates.sectionSubtitle')}
          </p>
        </div>
        <div className="grid gap-3 md:grid-cols-2">
          {TASK_TEMPLATES.map((template) => (
            <button
              key={template.id}
              type="button"
              onClick={() => onCreateTask(template)}
              className="group flex items-start gap-3 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4 text-left transition-all hover:border-[var(--color-border-focus)] hover:bg-[var(--color-surface-hover)] hover:shadow-sm"
            >
              <span className="mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-[var(--color-surface-container-low)] text-[var(--color-text-secondary)] transition-colors group-hover:text-[var(--color-brand)]">
                <span className="material-symbols-outlined text-[20px]">{template.icon}</span>
              </span>
              <span className="min-w-0 flex-1">
                <span className="flex items-center justify-between gap-2">
                  <span className="truncate text-[13px] font-semibold text-[var(--color-text-primary)]">
                    {t(template.nameKey)}
                  </span>
                  <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)] opacity-0 transition-opacity group-hover:opacity-100">
                    chevron_right
                  </span>
                </span>
                <span className="mt-1 line-clamp-2 block text-xs leading-relaxed text-[var(--color-text-tertiary)]">
                  {t(template.descriptionKey)}
                </span>
              </span>
            </button>
          ))}
        </div>
      </div>
    </div>
  )
}
