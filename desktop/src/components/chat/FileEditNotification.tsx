// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo, useState } from 'react'
import { useTranslation } from '../../i18n'
import { isWorkspaceRootPath } from '../../utils/toolFormatters'
import { directoryChangeOfDiff, parseUnifiedDiff } from '../../lib/diffParse'
import { DiffViewer } from './DiffViewer'
import { FileRefLink } from '../shared/FileRefLink'
import { DiffCountChips, PathText } from './tools/ToolPrimitives'

type Props = {
  path: string
  additions: number
  deletions: number
  diff?: string | null
  editBatchId?: string | null
}

export function FileEditNotification({
  path,
  additions,
  deletions,
  diff,
  editBatchId,
}: Props) {
  const t = useTranslation()
  const workspaceRoot = isWorkspaceRootPath(path)
  const directoryChange = useMemo(() => directoryChangeOfDiff(diff), [diff])
  const hasDiff = !directoryChange && typeof diff === 'string' && diff.trim().length > 0
  const [open, setOpen] = useState(false)
  const files = useMemo(() => (open && hasDiff ? parseUnifiedDiff(diff!) : []), [open, hasDiff, diff])
  const icon = directoryChange === 'created' ? 'create_new_folder' : directoryChange === 'removed' ? 'folder_delete' : 'save'

  return (
    <div className="mb-1.5 min-w-0 pl-1" title={path}>
      <div className="flex min-w-0 items-center gap-1.5 text-[11px] text-[var(--color-text-tertiary)]">
        <span className="material-symbols-outlined shrink-0 text-[13px] text-[var(--color-outline)]">
          subdirectory_arrow_right
        </span>
        <span className="material-symbols-outlined shrink-0 text-[13px] text-[var(--color-outline)]">{icon}</span>
        {workspaceRoot ? (
          <span className="min-w-0 truncate font-[var(--font-mono)] italic">{t('tool.list.workspaceRoot')}</span>
        ) : directoryChange ? (
          <span className="flex min-w-0" title={path}>
            <PathText path={path} className="text-[11px]" tailClassName="text-[var(--color-text-secondary)]" />
          </span>
        ) : (
          <FileRefLink fileRef={{ path }} className="flex min-w-0" title={path}>
            <PathText path={path} className="text-[11px]" tailClassName="text-[var(--color-text-secondary)]" />
          </FileRefLink>
        )}
        {directoryChange ? (
          <span className="shrink-0 text-[10px] text-[var(--color-text-tertiary)]">
            {directoryChange === 'created' ? t('diff.directoryCreated') : t('diff.directoryRemoved')}
          </span>
        ) : (
          <DiffCountChips additions={additions} deletions={deletions} compact />
        )}
        {editBatchId && (
          <span
            className="shrink-0 font-[var(--font-mono)] text-[9px] text-[var(--color-text-tertiary)] opacity-70"
            title={`${t('tool.batchId')}: ${editBatchId}`}
          >
            #{editBatchId.slice(0, 6)}
          </span>
        )}
        {hasDiff && (
          <button
            type="button"
            onClick={() => setOpen((value) => !value)}
            className="shrink-0 rounded px-1 text-[10px] text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--color-surface-container-high)] hover:text-[var(--color-text-primary)]"
            aria-expanded={open}
          >
            {open ? t('tool.edit.hideDiff') : t('tool.edit.showDiff')}
          </button>
        )}
      </div>
      {open && hasDiff && (
        <div className="mt-1 space-y-1.5 pl-5">
          {files.length > 0 ? (
            files.map((file, idx) => (
              <DiffViewer key={`${file.path}-${idx}`} filePath={file.path || path} hunks={file.hunks} />
            ))
          ) : (
            <pre className="max-h-[260px] overflow-auto rounded-md bg-[var(--color-code-bg)] px-3 py-2 font-[var(--font-mono)] text-[11px] text-[var(--color-code-fg)] whitespace-pre-wrap [overflow-wrap:anywhere]">
              {diff}
            </pre>
          )}
        </div>
      )}
    </div>
  )
}
