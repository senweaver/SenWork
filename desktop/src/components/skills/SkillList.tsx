// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useRef, useState } from 'react'
import { useSkillStore } from '../../stores/skillStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useTabStore } from '../../stores/tabStore'
import { useUIStore } from '../../stores/uiStore'
import { useTranslation } from '../../i18n'
import { revealInExplorer } from '../../lib/revealInExplorer'
import type { SkillMeta } from '../../types/skill'
import { ConfirmDialog } from '../shared/ConfirmDialog'
import { EmptyState } from '../shared/PageChrome'

function estimateTokens(contentLength: number) {
  return Number.isFinite(contentLength) ? Math.ceil(contentLength / 4) : 0
}

function isPointInsideElement(el: HTMLElement, x: number, y: number) {
  const rect = el.getBoundingClientRect()
  const dpr = typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1
  const px = x / dpr
  const py = y / dpr
  return px >= rect.left && px <= rect.right && py >= rect.top && py <= rect.bottom
}

export function SkillList({
  query = '',
  onStagePaths,
}: {
  query?: string
  onStagePaths?: (paths: string[]) => void
}) {
  const { skills, isLoading, error, fetchSkills, fetchSkillDetail } = useSkillStore()
  const userSkillsDir = useSkillStore((s) => s.userSkillsDir)
  const deleteUserSkill = useSkillStore((s) => s.deleteUserSkill)
  const disabledSkills = useSkillStore((s) => s.disabledSkills)
  const toggleSkillEnabled = useSkillStore((s) => s.toggleSkillEnabled)
  const sessions = useSessionStore((s) => s.sessions)
  const activeSessionId = useTabStore((s) => s.activeTabId)
  const addToast = useUIStore((s) => s.addToast)
  const t = useTranslation()
  const activeSession = sessions.find((session) => session.id === activeSessionId)
  const currentWorkDir = activeSession?.workDir || undefined

  const [pendingDelete, setPendingDelete] = useState<SkillMeta | null>(null)
  const [deleting, setDeleting] = useState(false)
  const [isDragOver, setIsDragOver] = useState(false)
  const dropZoneRef = useRef<HTMLDivElement | null>(null)
  const stagePathsRef = useRef(onStagePaths)

  useEffect(() => {
    stagePathsRef.current = onStagePaths
  }, [onStagePaths])

  useEffect(() => {
    fetchSkills(currentWorkDir)
  }, [fetchSkills, currentWorkDir])

  useEffect(() => {
    let unlisten: (() => void) | null = null
    let cancelled = false
    if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window || '__TAURI__' in window)) {
      return
    }
    void import('@tauri-apps/api/webview').then(async ({ getCurrentWebview }) => {
      try {
        const webview = getCurrentWebview()
        const off = await webview.onDragDropEvent((event) => {
          const payload = event.payload as
            | { type: 'enter'; paths: string[]; position: { x: number; y: number } }
            | { type: 'over'; position: { x: number; y: number } }
            | { type: 'drop'; paths: string[]; position: { x: number; y: number } }
            | { type: 'leave' }
          const dropZone = dropZoneRef.current
          if (!dropZone) return
          if (payload.type === 'enter' || payload.type === 'over') {
            setIsDragOver(isPointInsideElement(dropZone, payload.position.x, payload.position.y))
          } else if (payload.type === 'leave') {
            setIsDragOver(false)
          } else if (payload.type === 'drop') {
            const inside = isPointInsideElement(dropZone, payload.position.x, payload.position.y)
            setIsDragOver(false)
            if (inside && payload.paths && payload.paths.length > 0) stagePathsRef.current?.(payload.paths)
          }
        })
        if (cancelled) off()
        else unlisten = off
      } catch {
      }
    })
    return () => {
      cancelled = true
      if (unlisten) unlisten()
    }
  }, [])

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase()
    return skills.filter((skill) => {
      if (skill.source === 'mcp') return false
      if (!needle) return true
      return [skill.name, skill.displayName ?? '', skill.description]
        .some((text) => text.toLowerCase().includes(needle))
    })
  }, [skills, query])

  const handleOpenSkillsFolder = async () => {
    if (!userSkillsDir) return
    try {
      await revealInExplorer(userSkillsDir)
    } catch (err) {
      addToast({
        type: 'error',
        message: `${t('settings.skills.openFailed')}: ${err instanceof Error ? err.message : String(err)}`,
      })
    }
  }

  const handleToggle = async (skill: SkillMeta, enabled: boolean) => {
    try {
      await toggleSkillEnabled(skill.name, enabled)
    } catch (err) {
      addToast({ type: 'error', message: err instanceof Error ? err.message : String(err) })
    }
  }

  const handleConfirmDeleteSkill = async () => {
    if (!pendingDelete) return
    const target = pendingDelete
    setDeleting(true)
    try {
      await deleteUserSkill(target.name)
      setPendingDelete(null)
      addToast({ type: 'success', message: t('settings.skills.deletedToast') })
    } catch (err) {
      addToast({
        type: 'error',
        message: `${t('settings.skills.deleteFailed')}: ${err instanceof Error ? err.message : String(err)}`,
      })
    } finally {
      setDeleting(false)
    }
  }

  const empty = (title: string, hint: string) => (
    <div ref={dropZoneRef} className="relative">
      <EmptyState
        icon="auto_awesome"
        title={title}
        hint={hint}
        action={userSkillsDir ? (
          <button
            type="button"
            onClick={() => void handleOpenSkillsFolder()}
            className="inline-flex h-7 items-center gap-1.5 rounded-[var(--radius-md)] border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 text-xs text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
          >
            <span className="material-symbols-outlined text-[14px]">folder_open</span>
            {t('settings.skills.openDirectory')}
          </button>
        ) : undefined}
      />
      {userSkillsDir && <p className="mt-1 break-all text-center font-mono text-xs text-[var(--color-text-tertiary)]">{userSkillsDir}</p>}
      <DropOverlay visible={isDragOver} title={t('settings.skills.dropOverlayTitle')} hint={t('settings.skills.dropOverlayHint')} />
    </div>
  )

  if (isLoading && skills.length === 0) {
    return <div className="flex justify-center py-12"><div className="h-5 w-5 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" /></div>
  }

  if (error && skills.length === 0) return <div className="py-4 text-xs text-[var(--color-error)]">{error}</div>
  if (filtered.length === 0) return empty(query.trim() ? t('skills.noMatch') : t('settings.skills.empty'), query.trim() ? t('skills.noMatchHint') : t('settings.skills.emptyHint'))

  return (
    <div ref={dropZoneRef} className="relative flex min-w-0 flex-col gap-2">
      {filtered.map((skill) => {
        const disabled = disabledSkills.includes(skill.name)
        const sourceLabel = t(`settings.skills.source.${skill.source}`)
        return (
          <div
            key={`${skill.source}-${skill.name}`}
            role="button"
            tabIndex={skill.hasDirectory ? 0 : -1}
            onClick={() => skill.hasDirectory && void fetchSkillDetail(skill.source, skill.name, currentWorkDir)}
            onKeyDown={(event) => {
              if (skill.hasDirectory && (event.key === 'Enter' || event.key === ' ')) {
                event.preventDefault()
                void fetchSkillDetail(skill.source, skill.name, currentWorkDir)
              }
            }}
            aria-disabled={!skill.hasDirectory}
            className={`group rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] px-3 py-3 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-brand)] ${skill.hasDirectory ? 'cursor-pointer hover:bg-[var(--color-surface-hover)]' : 'cursor-default opacity-60'} ${disabled ? 'opacity-55' : ''}`}
          >
            <div className="flex items-start gap-3">
              <span className="mt-0.5 material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">auto_awesome</span>
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="break-all text-xs font-semibold text-[var(--color-text-primary)]">{skill.displayName || skill.name}</span>
                  {skill.version && <span className="rounded-full bg-[var(--color-surface-container-high)] px-2 py-0.5 text-[10px] text-[var(--color-text-tertiary)]">v{skill.version}</span>}
                  {disabled && <span className="rounded-full bg-[var(--color-surface-container-high)] px-2 py-0.5 text-[10px] text-[var(--color-text-tertiary)]">{t('skills.disabledBadge')}</span>}
                  {skill.always_apply && <span title={t('settings.skills.alwaysApplyHint')} className="rounded-full bg-[var(--color-success-container)] px-2 py-0.5 text-[10px] font-medium text-[var(--color-success)]">{t('settings.skills.alwaysApplyBadge')}</span>}
                </div>
                <p className="mt-1 break-words text-xs leading-5 text-[var(--color-text-secondary)]">{skill.description}</p>
                <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-[var(--color-text-tertiary)]">
                  <span>{sourceLabel}</span>
                  <span>{t('settings.skills.tokenEstimateShort', { count: String(estimateTokens(skill.contentLength)) })}</span>
                  <span>{skill.hasDirectory ? t('settings.skills.ready') : t('settings.skills.unavailable')}</span>
                </div>
              </div>
              <div className="flex shrink-0 items-center gap-1">
                <button
                  type="button"
                  onClick={(event) => { event.stopPropagation(); void handleToggle(skill, disabled) }}
                  title={disabled ? t('skills.enable') : t('skills.disable')}
                  aria-label={disabled ? t('skills.enable') : t('skills.disable')}
                  aria-pressed={!disabled}
                  className={`inline-flex h-7 w-7 items-center justify-center rounded-md transition-colors ${disabled ? 'text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)]' : 'text-[var(--color-brand)] hover:bg-[var(--color-surface-hover)]'}`}
                >
                  <span className="material-symbols-outlined text-[18px]">{disabled ? 'toggle_off' : 'toggle_on'}</span>
                </button>
                {skill.source === 'user' && (
                  <button
                    type="button"
                    onClick={(event) => { event.stopPropagation(); setPendingDelete(skill) }}
                    title={t('common.delete')}
                    className="inline-flex h-7 w-7 items-center justify-center rounded-md text-[var(--color-text-tertiary)] opacity-0 transition-opacity hover:bg-[var(--color-error-container)] hover:text-[var(--color-error)] group-hover:opacity-100"
                  >
                    <span className="material-symbols-outlined text-[14px]">delete</span>
                  </button>
                )}
                <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)] opacity-60">chevron_right</span>
              </div>
            </div>
          </div>
        )
      })}
      <ConfirmDialog
        open={pendingDelete !== null}
        onClose={() => setPendingDelete(null)}
        onConfirm={handleConfirmDeleteSkill}
        title={t('settings.skills.deleteConfirmTitle')}
        body={t('settings.skills.deleteConfirmBody', { name: pendingDelete?.name ?? '' })}
        confirmLabel={t('common.delete')}
        cancelLabel={t('common.cancel')}
        loading={deleting}
      />
      <DropOverlay visible={isDragOver} title={t('settings.skills.dropOverlayTitle')} hint={t('settings.skills.dropOverlayHint')} />
    </div>
  )
}

function DropOverlay({ visible, title, hint }: { visible: boolean; title: string; hint: string }) {
  if (!visible) return null
  return (
    <div className="pointer-events-none absolute inset-0 z-40 flex items-center justify-center rounded-2xl border-2 border-dashed border-[var(--color-brand)] bg-[var(--color-brand)]/10 backdrop-blur-sm">
      <div className="flex flex-col items-center gap-2 px-6 text-center">
        <span className="material-symbols-outlined text-[32px] text-[var(--color-brand)]">upload_file</span>
        <p className="text-xs font-semibold text-[var(--color-brand)]">{title}</p>
        <p className="text-xs text-[var(--color-text-secondary)]">{hint}</p>
      </div>
    </div>
  )
}
