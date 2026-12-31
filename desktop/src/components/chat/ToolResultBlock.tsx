// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo, useState } from 'react'
import { CodeViewer } from './CodeViewer'
import { useTranslation } from '../../i18n'
import { InlineImageGallery } from './InlineImageGallery'
import { ImageThumbGrid, type ThumbImage } from './tools/ImageThumbs'
import { CappedText, IconCopyButton, SectionLabel } from './tools/ToolPrimitives'
import { extractImageSources, extractTextContent } from '../../utils/toolFormatters'

type Props = {
  content: unknown
  isError: boolean
  standalone?: boolean
  maxLines?: number
  label?: string
}

const PREVIEW_LIMIT = 200

function useResultParts(content: unknown) {
  const text = useMemo(() => extractTextContent(content), [content])
  const images = useMemo<ThumbImage[]>(
    () => extractImageSources(content).map((img) => ({ src: img.src, alt: img.alt })),
    [content],
  )
  return { text, images }
}

function EmbeddedResult({ content, isError, maxLines, label }: Required<Pick<Props, 'content' | 'isError' | 'maxLines'>> & { label?: string }) {
  const t = useTranslation()
  const { text, images } = useResultParts(content)
  const trimmed = text.trim()
  if (!trimmed && images.length === 0) return null
  return (
    <div className="min-w-0 space-y-1.5">
      <SectionLabel actions={trimmed ? <IconCopyButton text={text} label={t('common.copy')} /> : undefined}>
        {label ?? (isError ? t('tool.output.error') : t('tool.output.label'))}
      </SectionLabel>
      {images.length > 0 && <ImageThumbGrid images={images} />}
      {trimmed &&
        (isError ? (
          <div className="rounded-md border border-[var(--color-error)]/30 bg-[var(--color-error-container)]/40 px-3 py-2">
            <CappedText text={text} maxLines={maxLines} tone="error" />
          </div>
        ) : (
          <CodeViewer code={text} language="text" maxLines={maxLines} />
        ))}
    </div>
  )
}

function StandaloneResult({ content, isError }: Pick<Props, 'content' | 'isError'>) {
  const t = useTranslation()
  const [expanded, setExpanded] = useState(false)
  const { text, images } = useResultParts(content)
  const hasMore = text.length > PREVIEW_LIMIT
  const preview = hasMore ? text.slice(0, PREVIEW_LIMIT) : text

  return (
    <div
      className={`mb-2 overflow-hidden rounded-xl border ${
        isError ? 'border-[var(--color-error)]/20' : 'border-[var(--color-outline-variant)]/20'
      }`}
    >
      <button
        type="button"
        onClick={() => setExpanded((value) => !value)}
        aria-expanded={expanded}
        className={`flex w-full items-center justify-between px-3 py-2 text-left text-[10px] font-bold uppercase tracking-wider ${
          isError
            ? 'bg-[var(--color-error-container)] text-[var(--color-error)]'
            : 'bg-[var(--color-surface-container-high)] text-[var(--color-outline)]'
        }`}
      >
        <span className="flex items-center gap-1.5">
          <span className="material-symbols-outlined text-[12px]">{isError ? 'error' : 'check_circle'}</span>
          {t('tool.resultGeneric')}
        </span>
        <span
          className={`rounded-full px-2 py-0.5 text-[9px] ${
            isError
              ? 'bg-[var(--color-error)]/10'
              : 'bg-[var(--color-diff-added-bg)] text-[var(--color-diff-added-text)]'
          }`}
        >
          {isError ? t('tool.error') : t('tool.success')}
        </span>
      </button>

      {images.length > 0 && (
        <div className="border-b border-[var(--color-outline-variant)]/10 px-3 py-2">
          <ImageThumbGrid images={images} />
        </div>
      )}

      {expanded ? (
        <>
          {!isError && <InlineImageGallery text={text} />}
          {isError ? (
            <div className="bg-[var(--color-error-container)]/50 px-3 py-2.5">
              <CappedText text={text} maxLines={40} tone="error" />
            </div>
          ) : (
            <CodeViewer code={text} language="text" maxLines={12} />
          )}
        </>
      ) : (
        preview && (
          <div className="whitespace-pre-wrap bg-[var(--color-surface-container-lowest)] px-3 py-2 font-[var(--font-mono)] text-[10px] leading-[1.35] text-[var(--color-text-tertiary)] [overflow-wrap:anywhere]">
            {preview}
            {hasMore ? '…' : ''}
          </div>
        )
      )}

      {hasMore && (
        <button
          type="button"
          onClick={() => setExpanded((value) => !value)}
          className="w-full border-t border-[var(--color-outline-variant)]/10 bg-[var(--color-surface-container-low)] py-1 text-[10px] font-medium text-[var(--color-text-accent)] hover:underline"
        >
          {expanded
            ? t('tool.showLess')
            : t('tool.showMore', { count: (text.length - PREVIEW_LIMIT).toLocaleString() })}
        </button>
      )}
    </div>
  )
}

export function ToolResultBlock({ content, isError, standalone = true, maxLines = 14, label }: Props) {
  if (!standalone) {
    return <EmbeddedResult content={content} isError={isError} maxLines={maxLines} label={label} />
  }
  return <StandaloneResult content={content} isError={isError} />
}
