// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, type ReactNode } from 'react'
import { createPortal } from 'react-dom'

import { useDockSuspend } from '../../hooks/useDockSuspend'
import styles from '../../pages/WorkspacePage.module.css'

type ModalProps = {
  open: boolean
  onClose: () => void
  title?: string
  children: ReactNode
  width?: number
  footer?: ReactNode
  bodyClassName?: string
  titleClassName?: string
  compact?: boolean
}

export function Modal({ open, onClose, title, children, width = 560, footer, bodyClassName, titleClassName, compact }: ModalProps) {
  useDockSuspend(open)

  useEffect(() => {
    if (!open) return
    const handleEsc = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        onClose()
      }
    }
    document.addEventListener('keydown', handleEsc)
    return () => document.removeEventListener('keydown', handleEsc)
  }, [open, onClose])

  if (!open) return null

  return createPortal(
    <div className="fixed inset-0 z-[10000] flex items-center justify-center">
      <div
        className="absolute inset-0 bg-[var(--color-overlay-scrim)] transition-opacity duration-200"
        onClick={onClose}
      />

      <div
        className={`${styles.surface} glass-panel relative flex min-h-0 min-w-0 flex-col overflow-hidden rounded-[var(--radius-xl)]`}
        style={{ width, maxWidth: 'calc(100dvw - 1.5rem)', maxHeight: 'min(90dvh, calc(100dvh - 1.5rem))' }}
        role="dialog"
        aria-modal="true"
      >
        {title && (
          <div className={`flex shrink-0 justify-between gap-4 px-4 pb-0 sm:px-6 ${compact ? 'items-center pt-4' : 'items-start pt-6'}`}>
            <h2 className={titleClassName ?? 'text-xl font-bold text-[var(--color-text-primary)]'}>{title}</h2>
            <button
              type="button"
              onClick={onClose}
              aria-label="Close dialog"
              className={`flex shrink-0 items-center justify-center rounded-full text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)] ${compact ? 'h-8 w-8' : 'h-9 w-9'}`}
            >
              <span className={`material-symbols-outlined ${compact ? 'text-[16px]' : 'text-[18px]'}`}>close</span>
            </button>
          </div>
        )}

        <div className={`min-h-0 flex-1 overflow-y-auto overflow-x-hidden px-4 py-4 sm:px-6 ${bodyClassName ?? ''}`}>
          {children}
        </div>

        {footer && (
          <div className={`flex shrink-0 flex-wrap justify-end gap-2 px-4 pt-0 sm:px-6 ${compact ? 'pb-4' : 'pb-6'}`}>
            {footer}
          </div>
        )}
      </div>
    </div>,
    document.body,
  )
}
