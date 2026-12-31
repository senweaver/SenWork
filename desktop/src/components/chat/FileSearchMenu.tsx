// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { forwardRef, useState, useEffect, useRef, useCallback, useImperativeHandle, useMemo } from 'react'
import { ApiError } from '../../api/client'
import { filesystemApi } from '../../api/filesystem'
import { sessionsApi } from '../../api/sessions'
import { useTranslation } from '../../i18n'
import type { TranslationKey } from '../../i18n'
import type { SessionListItem } from '../../types/session'
import { resolveSessionTitle } from '../../utils/sessionTitle'
import { useSpaceAbove } from '../../lib/useSpaceAbove'

type DirEntry = {
  name: string
  path: string
  isDirectory: boolean
}

export type FileSearchMenuHandle = {
  handleKeyDown: (e: KeyboardEvent) => void
}

type Props = {
  cwd: string
  filter?: string
  currentSessionId?: string | null
  onSelect: (path: string, relativePath: string, isDir: boolean) => void
  onSelectSession?: (sessionId: string, title: string) => void
  onNavigate?: (relativeDir: string) => void
}

const SESSION_MATCH_LIMIT = 5
const SEARCH_DEBOUNCE_MS = 120
const LIST_MAX_HEIGHT = 300
const MAX_BREADCRUMBS = 3

function pathSeparator(base: string): '\\' | '/' {
  return base.includes('\\') && !base.includes('/') ? '\\' : '/'
}

function trimTrailingSeparators(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, '')
  return trimmed || path
}

function isAbsolutePath(path: string): boolean {
  return /^[A-Za-z]:[\\/]?/.test(path) || path.startsWith('/') || path.startsWith('\\\\')
}

function joinPath(base: string, rel: string): string {
  const sep = pathSeparator(base)
  const cleanRel = rel.replace(/^[\\/]+/, '').replace(/[\\/]+/g, sep)
  if (!cleanRel) return base
  if (!base) return cleanRel
  return `${trimTrailingSeparators(base)}${sep}${cleanRel}`
}

function comparablePath(path: string): string {
  const unified = path.replace(/\\/g, '/').replace(/\/+$/, '')
  return /^[A-Za-z]:/.test(unified) ? unified.toLowerCase() : unified
}

function relativeTo(base: string, target: string): string | null {
  if (!base) return null
  const b = comparablePath(base)
  const t = comparablePath(target)
  if (t === b) return ''
  if (t.startsWith(`${b}/`)) {
    return target.replace(/\\/g, '/').replace(/\/+$/, '').slice(b.length + 1)
  }
  return null
}

function baseName(path: string): string {
  const parts = trimTrailingSeparators(path).split(/[\\/]/).filter(Boolean)
  return parts[parts.length - 1] ?? path
}

function parseFilter(rawFilter: string, base: string): { navigateTo: string; searchQuery: string } {
  const normalized = rawFilter.replace(/\\/g, '/')
  const lastSlash = normalized.lastIndexOf('/')
  if (lastSlash < 0) return { navigateTo: base, searchQuery: rawFilter }
  const dirPart = normalized.slice(0, lastSlash)
  const searchQuery = normalized.slice(lastSlash + 1)
  if (!dirPart) return { navigateTo: base, searchQuery }
  if (isAbsolutePath(dirPart)) {
    const sep = pathSeparator(base)
    return { navigateTo: sep === '\\' ? dirPart.replace(/\//g, '\\') : dirPart, searchQuery }
  }
  return { navigateTo: joinPath(base, dirPart), searchQuery }
}

function errorStateFor(error: unknown): { errorKey: TranslationKey | null; errorMessage: string | null } {
  if (error instanceof ApiError) {
    if (error.status === 403) {
      return { errorKey: 'fileSearch.accessDenied', errorMessage: null }
    }
    const apiMessage =
      typeof error.body === 'string'
        ? error.body
        : typeof error.body === 'object' &&
            error.body !== null &&
            'error' in error.body &&
            typeof error.body.error === 'string'
          ? error.body.error
          : null
    if (apiMessage) {
      return { errorKey: null, errorMessage: apiMessage }
    }
  }
  return { errorKey: 'fileSearch.loadFailed', errorMessage: null }
}

export const FileSearchMenu = forwardRef<FileSearchMenuHandle, Props>(
  ({ cwd, filter = '', currentSessionId = null, onSelect, onSelectSession, onNavigate }, ref) => {
  const t = useTranslation()
  const [entries, setEntries] = useState<DirEntry[]>([])
  const [errorMessage, setErrorMessage] = useState<string | null>(null)
  const [errorKey, setErrorKey] = useState<TranslationKey | null>(null)
  const [currentPath, setCurrentPath] = useState(cwd)
  const [navBase, setNavBase] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)
  const [selectedIndex, setSelectedIndex] = useState(0)
  const [sessions, setSessions] = useState<SessionListItem[]>([])
  const listRef = useRef<HTMLDivElement>(null)
  const menuRef = useRef<HTMLDivElement>(null)
  const requestSeqRef = useRef(0)
  const firstLoadRef = useRef(true)
  const spaceAbove = useSpaceAbove(menuRef)
  const menuMaxHeight = spaceAbove ?? undefined

  useEffect(() => {
    setNavBase(null)
  }, [cwd])

  useEffect(() => {
    const base = navBase ?? cwd
    const { navigateTo, searchQuery } = parseFilter(filter, base)
    const seq = ++requestSeqRef.current
    const delay = firstLoadRef.current ? 0 : SEARCH_DEBOUNCE_MS
    firstLoadRef.current = false
    setLoading(true)
    const timer = window.setTimeout(() => {
      const request = searchQuery
        ? filesystemApi.search(searchQuery, navigateTo)
        : filesystemApi.browse(navigateTo, { includeFiles: true })
      request
        .then((result) => {
          if (seq !== requestSeqRef.current) return
          setCurrentPath(navigateTo)
          setEntries(result.entries)
          setErrorKey(null)
          setErrorMessage(null)
          setSelectedIndex(0)
        })
        .catch((error: unknown) => {
          if (seq !== requestSeqRef.current) return
          setCurrentPath(navigateTo)
          setEntries([])
          const next = errorStateFor(error)
          setErrorKey(next.errorKey)
          setErrorMessage(next.errorMessage)
        })
        .finally(() => {
          if (seq === requestSeqRef.current) setLoading(false)
        })
    }, delay)
    return () => window.clearTimeout(timer)
  }, [cwd, filter, navBase])

  const sessionSourceEnabled = !!onSelectSession

  useEffect(() => {
    if (!sessionSourceEnabled) return
    let cancelled = false
    void sessionsApi
      .list({ limit: 100 })
      .then(({ sessions: items }) => {
        if (!cancelled) setSessions(items)
      })
      .catch(() => {
        if (!cancelled) setSessions([])
      })
    return () => {
      cancelled = true
    }
  }, [sessionSourceEnabled])

  const untitledLabel = t('sidebar.untitled')

  const visibleSessions = useMemo(() => {
    if (!sessionSourceEnabled) return []
    if (/[\\/]/.test(filter)) return []
    const pool = sessions.filter((s) => s.id !== currentSessionId)
    const needle = filter.trim().toLowerCase()
    if (!needle) return pool.slice(0, SESSION_MATCH_LIMIT)
    return pool
      .filter((s) =>
        resolveSessionTitle(s.title, untitledLabel).toLowerCase().includes(needle),
      )
      .slice(0, SESSION_MATCH_LIMIT)
  }, [sessionSourceEnabled, sessions, currentSessionId, filter, untitledLabel])

  const dirs = useMemo(() => entries.filter((e) => e.isDirectory), [entries])
  const files = useMemo(() => entries.filter((e) => !e.isDirectory), [entries])
  const orderedEntries = useMemo(() => [...dirs, ...files], [dirs, files])

  const sessionCount = visibleSessions.length
  const totalCount = sessionCount + orderedEntries.length

  const navigateInto = useCallback(
    (entry: DirEntry) => {
      if (onNavigate) {
        const rel = relativeTo(cwd, entry.path)
        const target = rel === null ? entry.path.replace(/\\/g, '/') : rel
        onNavigate(target ? `${target}/` : '')
        return
      }
      setNavBase(entry.path)
    },
    [cwd, onNavigate],
  )

  const handleKeyDown = useCallback((e: KeyboardEvent) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      setSelectedIndex((prev) => Math.min(prev + 1, Math.max(totalCount - 1, 0)))
      return
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault()
      setSelectedIndex((prev) => Math.max(prev - 1, 0))
      return
    }
    if (e.key === 'Enter' || e.key === 'Tab') {
      e.preventDefault()
      if (selectedIndex < sessionCount) {
        const session = visibleSessions[selectedIndex]
        if (session && onSelectSession) {
          onSelectSession(session.id, resolveSessionTitle(session.title, untitledLabel))
        }
        return
      }
      const entry = orderedEntries[selectedIndex - sessionCount]
      if (entry) {
        onSelect(entry.path, entry.name, entry.isDirectory)
      }
      return
    }
  }, [
    orderedEntries,
    visibleSessions,
    sessionCount,
    totalCount,
    selectedIndex,
    untitledLabel,
    onSelect,
    onSelectSession,
  ])

  useImperativeHandle(ref, () => ({ handleKeyDown }), [handleKeyDown])

  useEffect(() => {
    const el = listRef.current?.querySelector(`[data-index="${selectedIndex}"]`) as HTMLElement | null
    el?.scrollIntoView({ block: 'nearest' })
  }, [selectedIndex])

  const relativeCurrent = relativeTo(cwd, currentPath)
  const allCrumbs = relativeCurrent ? relativeCurrent.split('/').filter(Boolean) : []
  const hiddenCrumbs = Math.max(0, allCrumbs.length - MAX_BREADCRUMBS)
  const breadcrumbs = hiddenCrumbs > 0 ? allCrumbs.slice(hiddenCrumbs) : allCrumbs
  const insideSubfolder = relativeCurrent !== null && relativeCurrent !== ''
  const outsideCwd = relativeCurrent === null && !!currentPath
  const rootLabel = cwd ? baseName(cwd) : ''

  const formatSessionDate = (iso: string): string => {
    const ts = Date.parse(iso)
    if (Number.isNaN(ts)) return ''
    return new Date(ts).toLocaleDateString()
  }

  return (
    <div
      ref={menuRef}
      id="file-search-menu"
      className="sw-menu absolute bottom-full left-0 z-50 mb-2 flex w-full min-w-0 flex-col overflow-y-auto"
      style={{ maxHeight: menuMaxHeight }}
      onMouseDown={(e) => e.preventDefault()}
    >
      <div className="flex min-w-0 items-center gap-1.5 border-b border-[var(--color-border)] px-3 py-2 text-[11px]">
        <span className="material-symbols-outlined shrink-0 text-[14px] text-[var(--color-text-tertiary)]">folder_open</span>
        <div className="flex min-w-0 flex-1 items-center gap-1 overflow-hidden" title={currentPath}>
          {outsideCwd ? (
            <span className="min-w-0 truncate font-mono text-[var(--color-text-primary)]">
              {currentPath}
            </span>
          ) : (
            <>
              <span className="max-w-[40%] shrink-0 truncate font-mono text-[var(--color-text-tertiary)]">
                {rootLabel || cwd}
              </span>
              {hiddenCrumbs > 0 && (
                <span className="flex shrink-0 items-center gap-1 text-[var(--color-text-tertiary)]">
                  <span>/</span>
                  <span>…</span>
                </span>
              )}
              {breadcrumbs.map((seg, i) => (
                <span key={`${i}:${seg}`} className="flex min-w-0 items-center gap-1">
                  <span className="shrink-0 text-[var(--color-text-tertiary)]">/</span>
                  <span className="min-w-0 truncate font-mono text-[var(--color-text-primary)]">{seg}</span>
                </span>
              ))}
            </>
          )}
          {loading && (
            <span className="material-symbols-outlined ml-1 shrink-0 animate-spin text-[12px] text-[var(--color-text-tertiary)]">progress_activity</span>
          )}
        </div>
        {(insideSubfolder || outsideCwd) && (
          <button
            type="button"
            onClick={() => onSelect(currentPath, baseName(currentPath), true)}
            className="ml-auto flex shrink-0 items-center gap-1 rounded border border-[var(--color-border)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-secondary)] transition-colors hover:border-[var(--color-accent)] hover:bg-[var(--color-surface)] hover:text-[var(--color-text-primary)]"
            title={t('fileSearch.attachFolder')}
          >
            <span className="material-symbols-outlined text-[12px]">add</span>
            {t('fileSearch.attachFolder')}
          </button>
        )}
      </div>

      <div ref={listRef} className="min-h-12 overflow-y-auto p-1" style={{ maxHeight: LIST_MAX_HEIGHT }}>
        {sessionCount > 0 && (
          <>
            <div className="px-3 pb-1 pt-1.5 text-[10px] font-bold uppercase tracking-widest text-[var(--color-outline)]">
              {t('fileSearch.sessions')}
            </div>
            {visibleSessions.map((session, i) => {
              const title = resolveSessionTitle(session.title, untitledLabel)
              return (
                <button
                  key={session.id}
                  type="button"
                  data-index={i}
                  onClick={() => onSelectSession?.(session.id, title)}
                  onMouseEnter={() => setSelectedIndex(i)}
                  className={`sw-menu-item flex w-full items-center gap-2 px-2 py-1.5 text-left ${
                    selectedIndex === i ? 'bg-[var(--color-surface-hover)]' : 'hover:bg-[var(--color-surface-hover)]'
                  }`}
                >
                  <span className="material-symbols-outlined text-[16px] text-[var(--color-accent)]">forum</span>
                  <span className="min-w-0 flex-1 truncate text-sm text-[var(--color-text-primary)]">{title}</span>
                  <span className="shrink-0 text-[10px] text-[var(--color-text-tertiary)]">
                    {formatSessionDate(session.modifiedAt)}
                  </span>
                </button>
              )
            })}
            {(entries.length > 0 || errorKey || errorMessage) && (
              <div className="mx-3 my-1 border-t border-[var(--color-border)]/60" />
            )}
          </>
        )}
        {loading && entries.length === 0 ? (
          sessionCount === 0 ? (
            <div className="px-4 py-6 text-center text-xs text-[var(--color-text-tertiary)]">{t('fileSearch.searching')}</div>
          ) : null
        ) : (errorKey || errorMessage) ? (
          <div className="px-4 py-6 text-center text-xs text-[var(--color-error)] [overflow-wrap:anywhere]">
            {errorKey ? t(errorKey) : errorMessage}
          </div>
        ) : entries.length === 0 ? (
          sessionCount === 0 ? (
            <div className="px-4 py-6 text-center text-xs text-[var(--color-text-tertiary)]">
              {filter ? t('fileSearch.noMatch') : t('fileSearch.noFiles')}
            </div>
          ) : null
        ) : (
          <>
            {dirs.map((entry, i) => (
              <div
                key={entry.path}
                data-index={sessionCount + i}
                onMouseEnter={() => setSelectedIndex(sessionCount + i)}
                className={`sw-menu-item group flex w-full items-center gap-2 px-2 py-1.5 ${
                  selectedIndex === sessionCount + i ? 'bg-[var(--color-surface-hover)]' : 'hover:bg-[var(--color-surface-hover)]'
                }`}
              >
                <button
                  type="button"
                  onClick={() => navigateInto(entry)}
                  className="flex min-w-0 flex-1 items-center gap-3 text-left"
                  title={t('fileSearch.openFolder')}
                >
                  <span className="material-symbols-outlined text-[16px] text-[var(--color-brand)]">folder</span>
                  <span className="min-w-0 truncate text-sm text-[var(--color-text-primary)]">{entry.name}</span>
                </button>
                <button
                  type="button"
                  onClick={() => onSelect(entry.path, entry.name, true)}
                  className="flex shrink-0 items-center gap-1 rounded border border-[var(--color-border)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-secondary)] transition-colors hover:border-[var(--color-accent)] hover:bg-[var(--color-surface)] hover:text-[var(--color-text-primary)]"
                  title={t('fileSearch.attach')}
                >
                  <span className="material-symbols-outlined text-[12px]">add</span>
                  {t('fileSearch.attach')}
                </button>
              </div>
            ))}

            {files.map((entry, i) => {
              const idx = sessionCount + dirs.length + i
              return (
                <button
                  key={entry.path}
                  type="button"
                  data-index={idx}
                  onClick={() => onSelect(entry.path, entry.name, false)}
                  onMouseEnter={() => setSelectedIndex(idx)}
                  title={entry.path}
                  className={`sw-menu-item flex w-full items-center gap-2 px-2 py-1.5 text-left ${
                    selectedIndex === idx ? 'bg-[var(--color-surface-hover)]' : 'hover:bg-[var(--color-surface-hover)]'
                  }`}
                >
                  <span className="material-symbols-outlined text-[16px] text-[var(--color-text-secondary)]">description</span>
                  <span className="min-w-0 truncate text-sm text-[var(--color-text-primary)]">{entry.name}</span>
                </button>
              )
            })}
          </>
        )}
      </div>

      <div className="flex shrink-0 flex-wrap items-center gap-1.5 border-t border-[var(--color-border)] px-3 py-1.5 text-[11px] text-[var(--color-text-tertiary)]">
        <kbd className="rounded border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-1 py-0.5 font-mono">↑↓</kbd>
        <span>{t('fileSearch.navigate')}</span>
        <kbd className="ml-2 rounded border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-1 py-0.5 font-mono">Enter</kbd>
        <span>{t('fileSearch.attach')}</span>
        <kbd className="ml-2 rounded border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-1 py-0.5 font-mono">Esc</kbd>
        <span>{t('fileSearch.close')}</span>
      </div>
    </div>
  )
})

FileSearchMenu.displayName = 'FileSearchMenu'
