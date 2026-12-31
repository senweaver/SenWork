// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from '../../i18n'
import { isCredentialGroup } from '../../api/credentials'
import { useCredentialsStore } from '../../stores/credentialsStore'
import { wsManager } from '../../api/websocket'
import type { UIAttachment } from '../../types/chat'
import { AttachmentGallery } from './AttachmentGallery'
import { copyTextToClipboard } from './clipboard'
import {
  credChipLabel,
  hasRefTokens,
  parseRefSegments,
  refIconName,
  refKind,
  refsToPlainText,
} from './composerRefs'

const ACTION_BUTTON_CLASS =
  'inline-flex h-7 w-7 items-center justify-center rounded-md text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--color-surface-container-high)] hover:text-[var(--color-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-brand)]/35'

const ACTION_ICON_STYLE = { fontVariationSettings: "'wght' 300, 'opsz' 20, 'GRAD' 0, 'FILL' 0" }

type Props = {
  content: string
  attachments?: UIAttachment[]

  onRewind?: () => void

  onRestore?: () => void

  rewindLabel?: string

  restoreLabel?: string

  onEditAsDraft?: () => void

  superseded?: boolean

  pending?: boolean

  clientMsgId?: string

  sessionId?: string | null
}

function CredChip({ name, field }: { name: string; field?: string }) {
  const meta = useCredentialsStore((s) => s.credentials.find((c) => c.name === name))
  const group = !field && meta != null && isCredentialGroup(meta)
  const fieldCount = meta?.fields?.length ?? 0
  const title = group
    ? fieldCount > 0
      ? `${name} (${fieldCount})`
      : name
    : credChipLabel(name, field)
  return (
    <span
      data-ref-kind="cred"
      className="mx-0.5 inline-flex select-none items-center gap-1 rounded-md bg-[var(--color-ref-chip-cred-bg)] px-1.5 align-middle text-[var(--color-text-secondary)]"
      title={title}
    >
      <span className="material-symbols-outlined text-[13px] leading-none">
        {group ? 'vpn_key' : 'key'}
      </span>
      <span className="text-[12px] font-medium text-[var(--color-text-primary)]">
        {credChipLabel(name, field)}
      </span>
    </span>
  )
}

function renderMessageContent(content: string) {
  if (!hasRefTokens(content)) return content
  return parseRefSegments(content).map((segment, index) => {
    if (segment.type === 'text') {
      return <span key={index}>{segment.text}</span>
    }
    if (segment.type === 'cred') {
      return <CredChip key={index} name={segment.name} field={segment.field} />
    }
    if (segment.type === 'skill') {
      return (
        <span key={index}>
          <span className="mx-0.5 inline-flex select-none items-center gap-1 rounded-md bg-[var(--color-primary-fixed)] px-1.5 align-middle text-[var(--color-text-secondary)]" title={`/${segment.name}`}>
            <span className="material-symbols-outlined text-[13px] leading-none">auto_awesome</span>
            <span className="text-[12px] font-medium text-[var(--color-brand)]">{segment.name}</span>
          </span>
          {segment.goal ? <span>{` ${segment.goal}`}</span> : null}
        </span>
      )
    }
    const kind = refKind(segment.relPath)
    const bgClass =
      kind === 'session' || kind === 'expert'
        ? 'bg-[var(--color-ref-chip-session-bg)]'
        : 'bg-[var(--color-surface-container-high)]'
    return (
      <span
        key={index}
        data-ref-kind={kind}
        className={`mx-0.5 inline-flex select-none items-center gap-1 rounded-md ${bgClass} px-1.5 align-middle text-[var(--color-text-secondary)]`}
        title={segment.relPath}
      >
        <span className="material-symbols-outlined text-[13px] leading-none">
          {refIconName(segment.relPath)}
        </span>
        <span className="text-[12px] font-medium text-[var(--color-text-primary)]">
          {segment.name || segment.relPath}
        </span>
      </span>
    )
  })
}

export function UserMessage({
  content,
  attachments,
  onRewind,
  onRestore,
  rewindLabel,
  restoreLabel,
  onEditAsDraft,
  superseded,
  pending,
  clientMsgId,
  sessionId,
}: Props) {
  const t = useTranslation()
  const hasText = content.trim().length > 0
  const renderedContent = useMemo(() => renderMessageContent(content), [content])
  const canRetrySend = pending === true && !!clientMsgId && !!sessionId
  const editTooltip = t('chat.editPromptHint')
  const showRestore = !!onRestore
  const showRewind = !showRestore && !!onRewind
  const [copied, setCopied] = useState(false)
  const copiedTimerRef = useRef<number | null>(null)

  useEffect(() => {
    return () => {
      if (copiedTimerRef.current !== null) window.clearTimeout(copiedTimerRef.current)
    }
  }, [])

  const handleCopy = useCallback(() => {
    void copyTextToClipboard(refsToPlainText(content)).then((ok) => {
      if (!ok) return
      setCopied(true)
      if (copiedTimerRef.current !== null) window.clearTimeout(copiedTimerRef.current)
      copiedTimerRef.current = window.setTimeout(() => {
        copiedTimerRef.current = null
        setCopied(false)
      }, 1500)
    })
  }, [content])

  const copyLabel = copied ? t('common.copied') : t('common.copy')
  const showActions = hasText

  return (
    <div
      className={`group mb-3 mt-2 flex min-w-0 justify-end ${superseded ? 'opacity-60 saturate-50' : ''}`}
    >
      <div
        data-message-shell="user"

        className="flex min-w-0 max-w-[82%] flex-col items-end gap-2 sm:max-w-[78%] lg:max-w-[72%]"
      >
        {attachments && attachments.length > 0 && (
          <AttachmentGallery attachments={attachments} variant="message" />
        )}

        {hasText && (
          <div
            className="inline-block min-w-0 max-w-full select-text cursor-text bg-[var(--color-surface-user-msg)] px-4 py-3 text-sm leading-relaxed text-[var(--color-text-primary)] whitespace-pre-wrap [overflow-wrap:anywhere]"
            style={{ borderRadius: '18px 4px 18px 18px' }}
          >
            {renderedContent}
          </div>
        )}

        {showActions && (
          <div className="-mt-1 flex items-center gap-0.5 opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100">
            <button
              type="button"
              onClick={handleCopy}
              aria-label={copyLabel}
              title={copyLabel}
              className={ACTION_BUTTON_CLASS}
            >
              <span className="material-symbols-outlined text-[14px]" style={ACTION_ICON_STYLE}>
                {copied ? 'check' : 'content_copy'}
              </span>
            </button>
            {onEditAsDraft && (
              <button
                type="button"
                onClick={onEditAsDraft}
                aria-label={editTooltip}
                title={editTooltip}
                className={ACTION_BUTTON_CLASS}
              >
                <span className="material-symbols-outlined text-[14px]" style={ACTION_ICON_STYLE}>
                  edit
                </span>
              </button>
            )}
            {(showRestore || showRewind) && (
              <button
                type="button"
                onClick={() => {
                  if (showRestore) {
                    onRestore?.()
                  } else {
                    onRewind?.()
                  }
                }}
                aria-label={showRestore ? restoreLabel : rewindLabel}
                title={showRestore ? restoreLabel : rewindLabel}
                className={ACTION_BUTTON_CLASS}
              >
                <span className="material-symbols-outlined text-[14px]" style={ACTION_ICON_STYLE}>
                  {showRestore ? 'restore' : 'history'}
                </span>
              </button>
            )}
          </div>
        )}

        {pending === true && (
          <button
            type="button"
            onClick={
              canRetrySend
                ? () => wsManager.retryUserMessage(sessionId!, clientMsgId!)
                : undefined
            }
            title={canRetrySend ? t('chat.retrySendTitle') : undefined}
            className={`inline-flex items-center gap-1.5 px-1 text-[10px] text-[var(--color-text-tertiary)] ${
              canRetrySend ? 'hover:text-[var(--color-text-primary)]' : 'cursor-default'
            }`}
          >
            <span className="size-1.5 rounded-full bg-[var(--color-warning)] animate-pulse" />
            <span>{t('chat.sendingPending')}</span>
          </button>
        )}
      </div>
    </div>
  )
}
