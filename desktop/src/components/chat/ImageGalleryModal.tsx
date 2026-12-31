// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useState } from 'react'
import { Modal } from '../shared/Modal'
import { useTranslation } from '../../i18n'

type GalleryImage = {
  src: string
  name: string
}

type Props = {
  open: boolean
  images: GalleryImage[]
  activeIndex: number
  onClose: () => void
  onSelect: (index: number) => void
}

export function ImageGalleryModal({ open, images, activeIndex, onClose, onSelect }: Props) {
  const t = useTranslation()
  const activeImage = images[activeIndex]
  const [brokenSrc, setBrokenSrc] = useState<string | null>(null)

  useEffect(() => {
    if (!open || images.length <= 1) return
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'ArrowLeft') {
        event.preventDefault()
        onSelect((activeIndex - 1 + images.length) % images.length)
      } else if (event.key === 'ArrowRight') {
        event.preventDefault()
        onSelect((activeIndex + 1) % images.length)
      }
    }
    document.addEventListener('keydown', handleKeyDown)
    return () => document.removeEventListener('keydown', handleKeyDown)
  }, [activeIndex, images.length, onSelect, open])

  if (!activeImage) return null

  const previousLabel = t('tool.image.previous')
  const nextLabel = t('tool.image.next')

  return (
    <Modal open={open} onClose={onClose} width={960}>
      <div className="space-y-4">
        <div className="flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="truncate text-sm font-semibold text-[var(--color-text-primary)]" title={activeImage.name}>
              {activeImage.name}
            </div>
            <div className="text-xs text-[var(--color-text-tertiary)]">
              {activeIndex + 1} / {images.length}
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {images.length > 1 && <>
              <button
                type="button"
                onClick={() => onSelect((activeIndex - 1 + images.length) % images.length)}
                className="flex h-9 w-9 items-center justify-center rounded-full border border-[var(--color-border)] text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)]"
                aria-label={previousLabel}
                title={previousLabel}
              >
                <span className="material-symbols-outlined text-[18px]">chevron_left</span>
              </button>
              <button
                type="button"
                onClick={() => onSelect((activeIndex + 1) % images.length)}
                className="flex h-9 w-9 items-center justify-center rounded-full border border-[var(--color-border)] text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)]"
                aria-label={nextLabel}
                title={nextLabel}
              >
                <span className="material-symbols-outlined text-[18px]">chevron_right</span>
              </button>
            </>}
            <button type="button" onClick={onClose} className="flex h-9 w-9 items-center justify-center rounded-full border border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]" aria-label={t('common.close')} title={t('common.close')}>
              <span aria-hidden="true" className="material-symbols-outlined text-[18px]">close</span>
            </button>
          </div>
        </div>

        <div className="flex max-h-[70vh] min-h-[160px] items-center justify-center overflow-hidden rounded-2xl bg-[#111]">
          {brokenSrc === activeImage.src ? (
            <div className="flex flex-col items-center gap-2 px-6 py-10 text-center text-xs text-white/70">
              <span className="material-symbols-outlined text-[28px]">broken_image</span>
              <span>{t('tool.image.unavailable')}</span>
            </div>
          ) : (
            <img
              src={activeImage.src}
              alt={activeImage.name}
              className="max-h-[60vh] max-w-full object-contain"
              onError={() => setBrokenSrc(activeImage.src)}
            />
          )}
        </div>

        {images.length > 1 && (
          <div className="flex gap-2 overflow-x-auto pb-1">
            {images.map((image, index) => (
              <button
                type="button"
                key={`${image.name}-${index}`}
                onClick={() => onSelect(index)}
                aria-label={t('tool.image.show', { index: index + 1, total: images.length })}
                aria-current={index === activeIndex ? 'true' : undefined}
                title={image.name}
                className={`shrink-0 overflow-hidden rounded-xl border transition-all ${
                  index === activeIndex
                    ? 'border-[var(--color-brand)] shadow-[0_0_0_1px_var(--color-brand)]'
                    : 'border-[var(--color-border)]'
                }`}
              >
                <img src={image.src} alt={image.name} className="h-16 w-16 object-cover" />
              </button>
            ))}
          </div>
        )}
      </div>
    </Modal>
  )
}
