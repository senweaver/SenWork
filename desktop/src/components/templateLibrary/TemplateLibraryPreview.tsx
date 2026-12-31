// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useTranslation } from '../../i18n'
import { MarkdownRenderer } from '../markdown/MarkdownRenderer'
import type { TemplateItem } from '../../api/templateLibrary'
import { TemplateCover } from './TemplateCover'

export function TemplateLibraryPreview({
  item,
  buffers,
}: {
  item: TemplateItem
  buffers: Record<string, string>
}) {
  const t = useTranslation()

  if (item.kind === 'prompt-template') {
    const file = item.files[0]
    let prompt = ''
    if (file) {
      try {
        const parsed = JSON.parse(buffers[file.path] ?? '{}') as { prompt?: string }
        prompt = typeof parsed.prompt === 'string' ? parsed.prompt : ''
      } catch {
        prompt = buffers[file.path] ?? ''
      }
    }
    const media = Boolean(item.previewImageUrl || item.previewVideoUrl)
    return (
      <div className="h-full overflow-auto bg-[var(--color-surface)] p-4">
        <div className="relative mb-3 aspect-[4/3] overflow-hidden rounded-lg border border-[var(--color-border)]">
          <TemplateCover item={item} />
        </div>
        <div className="mb-1 text-xs font-medium text-[var(--color-text-tertiary)]">
          {t('templateLibrary.preview.prompt')}
        </div>
        <pre className="whitespace-pre-wrap break-words text-[12px] leading-relaxed text-[var(--color-text-primary)]">
          {prompt || (media ? '' : t('templateLibrary.preview.none'))}
        </pre>
      </div>
    )
  }

  if (item.kind === 'curator-template') {
    const file = item.files[0]
    let draft = ''
    if (file) {
      try {
        const parsed = JSON.parse(buffers[file.path] ?? '{}') as {
          draftMarkdown?: string
        }
        draft = typeof parsed.draftMarkdown === 'string' ? parsed.draftMarkdown : ''
      } catch {
        draft = ''
      }
    }
    return (
      <div className="h-full overflow-auto bg-[var(--color-surface)] p-4">
        {draft ? (
          <MarkdownRenderer content={draft} variant="document" />
        ) : (
          <div className="flex h-full items-center justify-center text-[12px] text-[var(--color-text-tertiary)]">
            {t('templateLibrary.preview.none')}
          </div>
        )}
      </div>
    )
  }

  return (
    <div className="flex h-full items-center justify-center text-[12px] text-[var(--color-text-tertiary)]">
      {t('templateLibrary.preview.none')}
    </div>
  )
}
