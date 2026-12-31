// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from '../../i18n'
import { CodingModeSelector } from '../controls/CodingModeSelector'
import { ModelSelector } from '../controls/ModelSelector'
import { AttachmentGallery } from './AttachmentGallery'
import { TokenUsageRing } from './TokenUsageRing'
import { useSettingsStore } from '../../stores/settingsStore'
import { useChatStore } from '../../stores/chatStore'
import { CODING_MODE_ACCENT } from '../../types/codingMode'
import type { AttachmentRef, UIAttachment } from '../../types/chat'

type Props = {

  sessionId: string

  initialContent: string

  draftContent?: string

  initialAttachments?: UIAttachment[]

  autoFocus?: boolean

  onAutoFocused?: () => void

  onDraftChange?: (text: string) => void

  onCancel: () => void

  onSubmit: (content: string, attachments: AttachmentRef[]) => void
}

export function InlineUserMessageEditor({
  sessionId,
  initialContent,
  draftContent,
  initialAttachments,
  autoFocus = true,
  onAutoFocused,
  onDraftChange,
  onCancel,
  onSubmit,
}: Props) {
  const t = useTranslation()
  const [text, setText] = useState(() => draftContent ?? initialContent)
  const [sendButtonHover, setSendButtonHover] = useState(false)
  const [confirmingDiscard, setConfirmingDiscard] = useState(false)

  const attachments = initialAttachments ?? []
  const textareaRef = useRef<HTMLTextAreaElement>(null)
  const composingRef = useRef(false)
  const onDraftChangeRef = useRef(onDraftChange)
  onDraftChangeRef.current = onDraftChange
  const onAutoFocusedRef = useRef(onAutoFocused)
  onAutoFocusedRef.current = onAutoFocused
  const globalCodingMode = useSettingsStore((s) => s.codingMode)
  const sessionCodingMode = useChatStore((s) => s.sessionCodingMode[sessionId])
  const codingMode = sessionCodingMode ?? globalCodingMode
  const modeAccent = CODING_MODE_ACCENT[codingMode]
  const dirty = text !== initialContent

  useEffect(() => {
    if (!autoFocus) return
    const el = textareaRef.current
    if (!el) return
    const frame = requestAnimationFrame(() => {
      el.focus({ preventScroll: true })
      const cursor = el.value.length
      el.setSelectionRange(cursor, cursor)
      onAutoFocusedRef.current?.()
    })
    return () => cancelAnimationFrame(frame)
  }, [autoFocus])

  useLayoutEffect(() => {
    const el = textareaRef.current
    if (!el) return
    el.style.height = 'auto'
    el.style.height = `${Math.min(el.scrollHeight, 240)}px`
  }, [text])

  useEffect(() => {
    onDraftChangeRef.current?.(text)
  }, [text])

  const requestCancel = () => {
    if (dirty) {
      setConfirmingDiscard(true)
      return
    }
    onCancel()
  }

  const handleSubmit = () => {
    const trimmed = text.trim()
    if (!trimmed && attachments.length === 0) return
    const refs: AttachmentRef[] = attachments.map((a) => ({
      type: a.type,
      name: a.name,
      path: a.path,
      data: a.data,
      mimeType: a.mimeType,
    }))
    onSubmit(trimmed, refs)
  }

  const handleKeyDown = (event: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (composingRef.current || event.nativeEvent.isComposing || event.keyCode === 229) return
    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      if (confirmingDiscard) {
        setConfirmingDiscard(false)
        return
      }
      requestCancel()
      return
    }
    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault()
      handleSubmit()
    }
  }

  const canSubmit = text.trim().length > 0 || attachments.length > 0

  return (

    <div className="mb-5 min-w-0">
      <div className="flex w-full min-w-0 flex-col gap-2">
        {attachments.length > 0 && (
          <AttachmentGallery attachments={attachments} variant="composer" />
        )}

        <div className="glass-panel relative flex min-h-[100px] flex-col rounded-xl px-3 py-2.5">
          <textarea
            ref={textareaRef}
            value={text}
            onChange={(e) => {
              setText(e.target.value)
              if (confirmingDiscard) setConfirmingDiscard(false)
            }}
            onKeyDown={handleKeyDown}
            onCompositionStart={() => { composingRef.current = true }}
            onCompositionEnd={() => { composingRef.current = false }}
            rows={1}
            placeholder={t('chat.placeholder')}
            className="w-full min-h-[64px] resize-none bg-transparent py-1 pb-9 text-[13px] leading-relaxed text-[var(--color-text-primary)] outline-none placeholder:text-[var(--color-text-tertiary)]"
          />

          <div className="absolute bottom-0 left-0 right-0 flex items-center justify-between gap-2 px-3 py-2">
            <div className="flex min-w-0 items-center gap-1.5">
              <CodingModeSelector />
              <ModelSelector runtimeKey={sessionId} />
            </div>
            <div className="flex shrink-0 items-center gap-1.5">
              <TokenUsageRing sessionId={sessionId} size={14} />
              <button
                type="button"
                onClick={requestCancel}
                title={t('chat.inlineEdit.cancelHint')}
                className="rounded-md px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
              >
                {t('common.cancel')}
              </button>
              {(() => {
                const bgIdle = modeAccent?.accent ?? 'var(--color-text-primary)'
                const bgHover = modeAccent?.accentHover ?? 'var(--color-text-primary)'
                const fg = modeAccent?.onAccent ?? 'var(--color-surface)'
                const isDisabled = !canSubmit
                const bg = sendButtonHover && !isDisabled ? bgHover : bgIdle
                return (
                  <button
                    type="button"
                    onClick={handleSubmit}
                    onMouseEnter={() => setSendButtonHover(true)}
                    onMouseLeave={() => setSendButtonHover(false)}
                    disabled={isDisabled}
                    aria-label={t('common.send')}
                    title={t('common.send')}
                    className="flex h-5 w-5 flex-shrink-0 items-center justify-center rounded-full shadow-[var(--shadow-button-primary)] transition-all disabled:cursor-not-allowed disabled:opacity-30"
                    style={{ backgroundColor: bg, color: fg }}
                  >
                    <svg
                      width="14"
                      height="14"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2.6"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      aria-hidden
                    >
                      <line x1="12" y1="20" x2="12" y2="5" />
                      <polyline points="5,12 12,5 19,12" />
                    </svg>
                  </button>
                )
              })()}
            </div>
          </div>
        </div>

        {confirmingDiscard && (
          <div
            role="alertdialog"
            aria-live="polite"
            className="flex flex-wrap items-center justify-end gap-2 rounded-lg border border-[var(--color-warning)]/35 bg-[var(--color-warning-container)]/30 px-3 py-1.5 text-[12px] text-[var(--color-text-primary)]"
          >
            <span className="mr-auto min-w-0 [overflow-wrap:anywhere]">{t('chat.inlineEdit.discardPrompt')}</span>
            <button
              type="button"
              onClick={() => {
                setConfirmingDiscard(false)
                textareaRef.current?.focus({ preventScroll: true })
              }}
              className="rounded-md px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
            >
              {t('chat.inlineEdit.keepEditing')}
            </button>
            <button
              type="button"
              onClick={onCancel}
              className="rounded-md border border-[var(--color-error)]/40 px-2 py-0.5 text-[11px] font-medium text-[var(--color-error)] hover:bg-[var(--color-error)]/10"
            >
              {t('chat.inlineEdit.discard')}
            </button>
          </div>
        )}
      </div>
    </div>
  )
}
