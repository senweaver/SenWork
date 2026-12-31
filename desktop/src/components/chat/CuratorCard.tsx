// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { memo, useEffect, useMemo, useRef, useState } from 'react'
import { create } from 'zustand'
import { useChatStore } from '../../stores/chatStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useWorkspaceFilesStore } from '../../stores/workspaceFilesStore'
import { useUIStore } from '../../stores/uiStore'
import { useTranslation } from '../../i18n'
import { Modal } from '../shared/Modal'
import { ConfirmDialog } from '../shared/ConfirmDialog'
import { MarkdownRenderer } from '../markdown/MarkdownRenderer'
import { isTauriRuntime } from '../../lib/desktopRuntime'
import { revealInExplorer } from '../../lib/revealInExplorer'
import { stripWinLongPathPrefix, workspaceAbsToRel } from '../../lib/workspacePath'
import {
  curatorDocxStatus,
  readCuratorDocument,
  regenerateCuratorDocx,
  useCuratorDocxTasks,
} from '../../lib/mermaidToImage'
import {
  buildCuratorPreview,
  curatorPathKey,
  extractCuratorTitle,
  splitCuratorDocument,
} from '../../utils/parseCuratorMd'
import {
  selectCuratorCardExecutionStateCached,
  type CuratorExecutionState,
} from '../../utils/activeCuratorSelector'

type DocumentState =
  | { status: 'loading' }
  | { status: 'ready'; text: string }
  | { status: 'unavailable' }

type ViewerDocument = {
  title: string
  finalMdPath: string
  workDir: string | null
  fallbackBody: string
  fallbackTruncated: boolean
}

type ViewerState = {
  document: ViewerDocument | null
  open: (document: ViewerDocument) => void
  close: () => void
}

const DOCUMENT_CACHE_LIMIT = 24
const PREVIEW_LIMITS = { maxBlocks: 6, maxChars: 1600 }
const VIEWER_INITIAL_SEGMENTS = 3
const VIEWER_SEGMENT_STEP = 3

const documentCache = new Map<string, string>()

function rememberDocument(key: string, text: string): void {
  documentCache.delete(key)
  documentCache.set(key, text)
  while (documentCache.size > DOCUMENT_CACHE_LIMIT) {
    const oldest = documentCache.keys().next().value
    if (oldest === undefined) break
    documentCache.delete(oldest)
  }
}

async function loadDocument(workDir: string | null, finalMdPath: string): Promise<string | null> {
  if (!finalMdPath) return null
  const text = await readCuratorDocument([workDir], finalMdPath)
  if (text !== null) rememberDocument(curatorPathKey(finalMdPath), text)
  return text
}

function useCuratorDocument(finalMdPath: string, workDir: string | null): DocumentState {
  const key = curatorPathKey(finalMdPath)
  const cached = key ? documentCache.get(key) : undefined
  const [state, setState] = useState<DocumentState>(() =>
    cached !== undefined ? { status: 'ready', text: cached } : { status: 'loading' },
  )
  useEffect(() => {
    if (!key) {
      setState({ status: 'unavailable' })
      return
    }
    let cancelled = false
    void loadDocument(workDir, finalMdPath).then((text) => {
      if (cancelled) return
      setState(text === null ? { status: 'unavailable' } : { status: 'ready', text })
    })
    return () => {
      cancelled = true
    }
  }, [key, finalMdPath, workDir])
  return state
}

function useSessionWorkDir(sessionId: string | null | undefined): string | null {
  return useSessionStore((s) => {
    if (!sessionId) return null
    return s.sessions.find((item) => item.id === sessionId)?.workDir?.trim() || null
  })
}

export const useCuratorViewer = create<ViewerState>((set) => ({
  document: null,
  open: (document) => set({ document }),
  close: () => set({ document: null }),
}))

function ViewerBody({ doc }: { doc: ViewerDocument }) {
  const t = useTranslation()
  const [state, setState] = useState<DocumentState>({ status: 'loading' })
  const [visible, setVisible] = useState(VIEWER_INITIAL_SEGMENTS)
  const sentinelRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    let cancelled = false
    setState({ status: 'loading' })
    setVisible(VIEWER_INITIAL_SEGMENTS)
    void loadDocument(doc.workDir, doc.finalMdPath).then((text) => {
      if (cancelled) return
      setState(text === null ? { status: 'unavailable' } : { status: 'ready', text })
    })
    return () => {
      cancelled = true
    }
  }, [doc.workDir, doc.finalMdPath])

  const text =
    state.status === 'ready' ? state.text : state.status === 'unavailable' ? doc.fallbackBody : ''
  const segments = useMemo(() => splitCuratorDocument(text), [text])
  const hasMore = visible < segments.length

  useEffect(() => {
    const sentinel = sentinelRef.current
    if (!sentinel || !hasMore) return
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setVisible((current) => Math.min(segments.length, current + VIEWER_SEGMENT_STEP))
        }
      },
      { rootMargin: '600px 0px' },
    )
    observer.observe(sentinel)
    return () => observer.disconnect()
  }, [hasMore, segments.length, visible])

  if (state.status === 'loading') {
    return (
      <div className="flex items-center gap-2 py-6 text-[12px] text-[var(--color-text-tertiary)]">
        <span className="material-symbols-outlined animate-spin text-[16px]">progress_activity</span>
        {t('curator.loadingDocument')}
      </div>
    )
  }

  return (
    <div className="min-w-0">
      {state.status === 'unavailable' && (
        <div className="mb-3 rounded-md border border-[var(--color-warning)]/40 bg-[var(--color-warning)]/10 px-3 py-2 text-[12px] leading-relaxed text-[var(--color-text-secondary)]">
          {t('curator.fallbackNotice')}
          {doc.fallbackTruncated && <div className="mt-1">{t('curator.fallbackTruncated')}</div>}
        </div>
      )}
      {segments.length === 0 ? (
        <div className="py-6 text-[12px] text-[var(--color-text-tertiary)]">{t('curator.documentUnavailable')}</div>
      ) : (
        segments.slice(0, visible).map((segment, idx) => (
          <MarkdownRenderer key={`${doc.finalMdPath}-${idx}`} content={segment} />
        ))
      )}
      {hasMore && (
        <div
          ref={sentinelRef}
          className="flex items-center justify-center gap-2 py-4 text-[11px] text-[var(--color-text-tertiary)]"
        >
          <span className="material-symbols-outlined animate-spin text-[14px]">progress_activity</span>
          {t('curator.loadingMore')}
        </div>
      )}
    </div>
  )
}

export function CuratorDocumentViewer() {
  const doc = useCuratorViewer((s) => s.document)
  const close = useCuratorViewer((s) => s.close)
  return (
    <Modal open={doc !== null} onClose={close} title={doc?.title} width={960}>
      {doc && <ViewerBody doc={doc} />}
    </Modal>
  )
}

type Props = {
  messageId: string
  sessionId?: string | null
  slug: string
  template: string
  templateId?: string
  finalMdPath: string
  implBlueprintPath: string
  docxPath?: string
  title: string
  summary?: string
  finalChars?: number
  fallbackBody: string
  fallbackTruncated?: boolean
}

function CuratorCardImpl({
  messageId,
  sessionId,
  slug,
  template,
  templateId,
  finalMdPath,
  implBlueprintPath,
  docxPath,
  title,
  summary,
  finalChars,
  fallbackBody,
  fallbackTruncated = false,
}: Props) {
  const t = useTranslation()
  const [pathCopied, setPathCopied] = useState(false)
  const [confirmOverwrite, setConfirmOverwrite] = useState(false)
  const requestModeSwitch = useChatStore((s) => s.requestCuratorModeSwitch)
  const resumeCuratorExecution = useChatStore((s) => s.resumeCuratorExecution)
  const openViewer = useCuratorViewer((s) => s.open)
  const workDir = useSessionWorkDir(sessionId)
  const docState = useCuratorDocument(finalMdPath, workDir)
  const docxKey = curatorPathKey(finalMdPath)
  const docxTask = useCuratorDocxTasks((s) => (docxKey ? s.tasks[docxKey] : undefined))

  const execState = useChatStore((s): CuratorExecutionState => {
    if (!sessionId) return 'idle'
    const session = s.sessions[sessionId]
    if (!session) return 'idle'
    return selectCuratorCardExecutionStateCached(
      session.messages,
      messageId,
      session.chatState ?? 'idle',
    )
  })
  const sessionIsLive = useChatStore((s) => {
    if (!sessionId) return false
    return (s.sessions[sessionId]?.chatState ?? 'idle') !== 'idle'
  })

  const docText =
    docState.status === 'ready'
      ? docState.text
      : docState.status === 'unavailable' || fallbackBody.length > 0
        ? fallbackBody
        : ''
  const usingFallback = docState.status === 'unavailable'
  const preview = useMemo(() => buildCuratorPreview(docText, PREVIEW_LIMITS), [docText])
  const displayTitle =
    title || extractCuratorTitle(docText) || slug || t('curator.untitled')
  const finalMdDisplay = stripWinLongPathPrefix(finalMdPath)
  const implBlueprintDisplay = stripWinLongPathPrefix(implBlueprintPath)
  const effectiveDocxPath =
    docxTask?.phase === 'done' ? docxTask.docxPath : docxPath ? stripWinLongPathPrefix(docxPath) : ''
  const headerName =
    (finalMdDisplay || implBlueprintDisplay).split(/[\\/]/).slice(-1)[0] || 'final.md'
  const templateLabel = templateId || template
  const docxRendering = docxTask?.phase === 'rendering'
  const canRegenerate = isTauriRuntime() && !!finalMdPath

  const isPendingSwitch = execState === 'pending_switch'
  const isStarting = execState === 'starting'
  const isExecuting = execState === 'executing'
  const isIncomplete = execState === 'incomplete_run'
  const isBuilt = execState === 'completed_run'
  const buildDisabled =
    !sessionId || !implBlueprintPath || sessionIsLive || execState !== 'idle'

  function toastError(message: string) {
    useUIStore.getState().addToast({ type: 'error', message, duration: 5000 })
  }

  function handleBuild() {
    if (buildDisabled || !sessionId) return
    requestModeSwitch(sessionId, implBlueprintPath, { slug, template, finalMdPath })
  }

  function handleResume() {
    if (!sessionId || sessionIsLive) return
    resumeCuratorExecution(sessionId, implBlueprintPath || finalMdPath)
  }

  function handleView() {
    openViewer({
      title: displayTitle,
      finalMdPath,
      workDir,
      fallbackBody,
      fallbackTruncated,
    })
  }

  async function handleRevealDocx() {
    if (!effectiveDocxPath) return
    try {
      await revealInExplorer(effectiveDocxPath)
    } catch (err) {
      toastError(
        t('files.preview.revealFailed', {
          message: err instanceof Error ? err.message : String(err),
        }),
      )
    }
  }

  async function handleCopyPath() {
    const target = finalMdDisplay || implBlueprintDisplay
    if (!target) return
    try {
      await navigator.clipboard.writeText(target)
      setPathCopied(true)
      window.setTimeout(() => setPathCopied(false), 1600)
    } catch {
      setPathCopied(false)
    }
  }

  async function handleOpenFinalMd() {
    if (!finalMdDisplay) return
    if (!workDir) {
      toastError(t('files.workspaceMissing'))
      return
    }
    const relPath = workspaceAbsToRel(workDir, finalMdDisplay)
    if (!relPath) {
      toastError(t('files.outsideWorkspace'))
      return
    }
    try {
      const files = useWorkspaceFilesStore.getState()
      if (curatorPathKey(files.root) !== curatorPathKey(workDir)) {
        files.setRoot(workDir)
      }
      useUIStore.getState().setRightSidebarOpen(true)
      await files.selectFile(relPath)
      const after = useWorkspaceFilesStore.getState()
      const buf = after.files[`${after.root ?? ''}::${relPath}`]
      if (buf?.error) {
        toastError(t('files.errorLoading', { message: buf.error }))
      }
    } catch (err) {
      toastError(
        t('files.errorLoading', {
          message: err instanceof Error ? err.message : String(err),
        }),
      )
    }
  }

  async function runRegenerate() {
    const markdown = await loadDocument(workDir, finalMdPath)
    if (markdown === null) {
      toastError(t('curator.documentUnavailable'))
      return
    }
    const outcome = await regenerateCuratorDocx({ finalMdPath, template, markdown })
    if (outcome.ok) {
      useUIStore.getState().addToast({
        type: 'success',
        message: t('curator.docxRegenerated'),
        duration: 3000,
      })
    } else {
      toastError(t('curator.docxFailed', { message: outcome.message }))
    }
  }

  async function handleRegenerate() {
    if (!canRegenerate || docxRendering) return
    const status = await curatorDocxStatus(finalMdPath)
    if (status === 'edited') {
      setConfirmOverwrite(true)
      return
    }
    await runRegenerate()
  }

  const secondaryBtn =
    'inline-flex items-center gap-1 rounded-md px-2 py-1 text-[11px] text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)] disabled:cursor-not-allowed disabled:opacity-50'
  const primaryBtn =
    'inline-flex items-center gap-1 rounded-md bg-[var(--color-curator-accent)] px-2.5 py-1 text-[11px] font-semibold text-[var(--color-on-curator-accent)] transition-colors hover:bg-[var(--color-curator-accent-hover)] disabled:cursor-not-allowed disabled:opacity-50'
  const statusChip =
    'inline-flex items-center gap-1 rounded-md px-2.5 py-1 text-[11px] font-semibold select-none'

  return (
    <div className="mb-3">
      <div className="overflow-hidden rounded-[var(--radius-lg)] border border-[var(--color-curator-accent)]/55 bg-[var(--color-surface-container-lowest)] shadow-[0_2px_18px_-8px_var(--color-curator-accent)] ring-1 ring-[var(--color-curator-accent)]/25">
        <div className="flex min-w-0 items-center gap-2 border-b border-[var(--color-outline-variant)]/30 bg-[var(--color-surface-container-low)] px-3 py-1.5">
          <span className="material-symbols-outlined shrink-0 text-[14px] text-[var(--color-curator-accent)]">
            auto_stories
          </span>
          <button
            type="button"
            onClick={() => void handleOpenFinalMd()}
            disabled={!finalMdDisplay}
            className="min-w-0 truncate border-0 bg-transparent p-0 text-left font-[var(--font-mono)] text-[11px] text-[var(--color-text-secondary)] hover:text-[var(--color-curator-accent)] hover:underline disabled:cursor-default disabled:hover:no-underline"
            title={finalMdDisplay || implBlueprintDisplay}
          >
            {headerName}
          </button>
          <span className="shrink-0 rounded-full bg-[var(--color-curator-accent-container)] px-1.5 py-0.5 text-[10px] uppercase tracking-wider text-[var(--color-on-curator-accent-container)]">
            {t('curator.badge')}
          </span>
          {typeof finalChars === 'number' && finalChars > 0 && (
            <span className="ml-auto shrink-0 font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]">
              {t('curator.characters', { count: finalChars.toLocaleString() })}
            </span>
          )}
        </div>
        <div className="px-3 py-3">
          <div
            className="truncate text-sm font-semibold text-[var(--color-text-primary)]"
            title={displayTitle}
          >
            {displayTitle}
          </div>
          <div className="mt-0.5 flex min-w-0 items-center gap-1.5 text-[11px] text-[var(--color-text-tertiary)]">
            {templateLabel && (
              <span
                className="max-w-[45%] shrink-0 truncate rounded bg-[var(--color-surface-container)] px-1 font-[var(--font-mono)] text-[10px]"
                title={templateLabel}
              >
                {templateLabel}
              </span>
            )}
            {slug && (
              <span className="min-w-0 truncate font-[var(--font-mono)]" title={slug}>
                {slug}
              </span>
            )}
          </div>
          {summary && (
            <p className="mt-2 line-clamp-2 text-[12px] leading-relaxed text-[var(--color-text-secondary)]" title={summary}>
              {summary}
            </p>
          )}
          {preview.text ? (
            <div className="relative mt-2 max-h-[16rem] overflow-hidden rounded-md border border-[var(--color-outline-variant)]/25 bg-[var(--color-surface)]/40 px-2.5 py-2 text-[12px] leading-relaxed text-[var(--color-text-secondary)]">
              <MarkdownRenderer content={preview.text} />
              {preview.clipped && (
                <div className="pointer-events-none absolute inset-x-0 bottom-0 h-10 bg-gradient-to-t from-[var(--color-surface-container-lowest)] to-transparent" />
              )}
            </div>
          ) : docState.status === 'loading' ? (
            <div className="mt-2 flex items-center gap-2 text-[11px] text-[var(--color-text-tertiary)]">
              <span className="material-symbols-outlined animate-spin text-[14px]">progress_activity</span>
              {t('curator.loadingDocument')}
            </div>
          ) : null}
          {usingFallback && docText && (
            <div className="mt-1.5 text-[10.5px] leading-relaxed text-[var(--color-text-tertiary)]">
              {t('curator.fallbackNotice')}
              {fallbackTruncated && ` ${t('curator.fallbackTruncated')}`}
            </div>
          )}
          {docxTask?.phase === 'failed' && (
            <div className="mt-1.5 text-[10.5px] leading-relaxed text-[var(--color-error)] [overflow-wrap:anywhere]">
              {t('curator.docxFailed', { message: docxTask.message })}
            </div>
          )}
        </div>
        <div className="flex flex-wrap items-center justify-end gap-1.5 border-t border-[var(--color-outline-variant)]/30 bg-[var(--color-surface-container-low)] px-3 py-2">
          <button type="button" onClick={handleView} className={secondaryBtn}>
            <span className="material-symbols-outlined text-[14px]">article</span>
            {t('curator.viewDocument')}
          </button>
          <button type="button" onClick={() => void handleCopyPath()} className={secondaryBtn}>
            <span className="material-symbols-outlined text-[14px]">{pathCopied ? 'check' : 'content_copy'}</span>
            {pathCopied ? t('plan.copyPathDone') : t('curator.copyPath')}
          </button>
          {effectiveDocxPath && (
            <button
              type="button"
              onClick={() => void handleRevealDocx()}
              title={effectiveDocxPath}
              className={`${secondaryBtn} text-[var(--color-curator-accent)]`}
            >
              <span className="material-symbols-outlined text-[14px]">folder_open</span>
              {t('curator.revealDocx')}
            </button>
          )}
          {canRegenerate && (
            <button
              type="button"
              onClick={() => void handleRegenerate()}
              disabled={docxRendering}
              title={docxRendering ? t('curator.renderingDiagrams') : t('curator.docxRegenerate')}
              className={secondaryBtn}
            >
              <span className={`material-symbols-outlined text-[14px]${docxRendering ? ' animate-spin' : ''}`}>
                {docxRendering ? 'progress_activity' : 'refresh'}
              </span>
              {docxRendering ? t('curator.renderingDiagrams') : t('curator.docxRegenerate')}
            </button>
          )}
          {isIncomplete ? (
            <button type="button" onClick={handleResume} disabled={!sessionId || sessionIsLive} className={primaryBtn}>
              <span className="material-symbols-outlined text-[14px]">play_arrow</span>
              {t('plan.resume')}
            </button>
          ) : isStarting || isExecuting ? (
            <span className={`${statusChip} bg-[var(--color-surface-container)] text-[var(--color-text-tertiary)]`}>
              <span className="material-symbols-outlined animate-spin text-[14px]">progress_activity</span>
              {isStarting ? t('curator.starting') : t('plan.executing')}
            </span>
          ) : isBuilt ? (
            <span className={`${statusChip} bg-[var(--color-success)]/15 text-[var(--color-success)]`}>
              <span className="material-symbols-outlined text-[14px]">check_circle</span>
              {t('plan.completed')}
            </span>
          ) : (
            <button
              type="button"
              onClick={handleBuild}
              disabled={buildDisabled}
              title={isPendingSwitch ? t('curator.modeSwitchTitle') : undefined}
              className={primaryBtn}
            >
              {t('curator.actions.buildSwitch')}
            </button>
          )}
        </div>
      </div>
      <ConfirmDialog
        open={confirmOverwrite}
        onClose={() => setConfirmOverwrite(false)}
        onConfirm={async () => {
          setConfirmOverwrite(false)
          await runRegenerate()
        }}
        title={t('curator.docxEditedTitle')}
        body={t('curator.docxEditedBody')}
        confirmLabel={t('curator.docxOverwrite')}
        cancelLabel={t('common.cancel')}
      />
    </div>
  )
}

export const CuratorCard = memo(CuratorCardImpl)
