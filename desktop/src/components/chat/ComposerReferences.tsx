// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, type ReactNode } from 'react'
import { useTranslation } from '../../i18n'
import { api } from '../../api/client'
import { localized } from '../../api/experts'
import type { SceneId } from '../../api/scenes'
import { useExpertStore } from '../../stores/expertStore'
import { useKnowledgeBaseStore } from '../../stores/knowledgeBaseStore'
import { useSessionContextStore } from '../../stores/sessionContextStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { parseRefSegments, refKind } from './composerRefs'
import { ExpertAvatar } from '../experts/ExpertAvatar'

type Props = {
  draftKey: string
  scene: SceneId
  disabled?: boolean
  text: string
  onRemoveToken: (token: string) => void
  onFocusComposer: () => void
}

type CardProps = {
  icon?: string
  title: string
  subtitle?: string
  avatar?: ReactNode
  onRemove?: () => void
  removeLabel: string
}

function ReferenceCard({ icon, title, subtitle, avatar, onRemove, removeLabel }: CardProps) {
  return (
    <span className="inline-flex max-w-[240px] items-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-1 text-xs text-[var(--color-text-primary)]">
      {avatar ? <span className="flex h-[18px] w-[18px] shrink-0 items-center justify-center overflow-hidden rounded-full">{avatar}</span> : <span className="material-symbols-outlined text-[14px] leading-none text-[var(--color-text-secondary)]">{icon ?? 'link'}</span>}
      <span className="min-w-0 flex-1 truncate font-medium">{title}</span>
      {subtitle && <span className="max-w-[90px] truncate text-[11px] text-[var(--color-text-tertiary)]">{subtitle}</span>}
      {onRemove && (
        <button
          type="button"
          aria-label={removeLabel}
          title={removeLabel}
          onClick={onRemove}
          className="material-symbols-outlined shrink-0 rounded text-[13px] leading-none text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
        >
          close
        </button>
      )}
    </span>
  )
}

export function ComposerReferences({ draftKey, scene, disabled = false, text, onRemoveToken, onFocusComposer }: Props) {
  const t = useTranslation()
  const locale = useSettingsStore((s) => s.locale)
  const sessionContexts = useSessionContextStore((s) => s.contexts)
  const draft = useSessionContextStore((s) => s.draft)
  const connectorSelections = useSessionContextStore((s) => s.connectorSelections)
  const draftConnectors = useSessionContextStore((s) => s.draftConnectors)
  const selectedSkillsMap = useSessionContextStore((s) => s.selectedSkills)
  const experts = useExpertStore((s) => s.experts)
  const fetchExperts = useExpertStore((s) => s.fetch)
  const bases = useKnowledgeBaseStore((s) => s.bases)
  const fetchBases = useKnowledgeBaseStore((s) => s.fetch)
  const connectorSaving = useSessionContextStore((s) => s.connectorSaving)

  useEffect(() => {
    if (!useExpertStore.getState().loaded) void fetchExperts()
  }, [fetchExperts])
  useEffect(() => {
    if (!useKnowledgeBaseStore.getState().loaded) void fetchBases()
  }, [fetchBases])

  const isDraftKey = draftKey.startsWith('__')
  useEffect(() => {
    if (isDraftKey) return
    const store = useSessionContextStore.getState()
    if (store.connectorSelections[draftKey] !== undefined || store.replacing[draftKey] || store.connectorSaving[draftKey]) return
    let cancelled = false
    api
      .get<{ selected: string[] | null }>(`/api/sessions/${encodeURIComponent(draftKey)}/connectors`)
      .then((snapshot) => {
        if (cancelled) return
        const current = useSessionContextStore.getState()
        if (!current.connectorSaving[draftKey] && current.connectorSelections[draftKey] === undefined) {
          current.setConnectorSelection(draftKey, snapshot.selected)
        }
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [draftKey, isDraftKey, connectorSaving])

  const isDraft = draftKey.startsWith('__')
  const binding = isDraft ? draft : sessionContexts[draftKey]
  const selectedSkills = selectedSkillsMap[draftKey] ?? []
  const connectorSelection = isDraft ? draftConnectors : connectorSelections[draftKey]
  const showExpert = scene !== 'code'
  const expert = showExpert && binding?.expertId ? experts.find((item) => item.id === binding.expertId) ?? null : null
  const knowledgeIds = binding?.knowledgeBaseIds ?? []
  const knowledgeItems = knowledgeIds.map((id) => ({ id, name: bases.find((base) => base.id === id)?.name ?? id }))

  const removeLabel = t('composer.contextRef.remove')

  const updateBinding = async (patch: Record<string, unknown>) => {
    if (isDraft) {
      useSessionContextStore.getState().setDraft(patch as never)
      return
    }
    await useSessionContextStore.getState().update(draftKey, patch as never).catch(() => {})
  }

  const toggleSkill = (name: string) => {
    const current = useSessionContextStore.getState().selectedSkills[draftKey] ?? []
    const next = current.includes(name) ? current.filter((item) => item !== name) : [...current, name]
    useSessionContextStore.getState().setSelectedSkills(draftKey, next)
  }

  const removeConnector = async (name: string) => {
    const next = (connectorSelection ?? []).filter((item) => item !== name)
    if (isDraft) {
      useSessionContextStore.getState().setDraftConnectors(next)
      return
    }
    await useSessionContextStore.getState().saveSessionConnectors(draftKey, next)
  }

  const refSegments = parseRefSegments(text).filter((segment) => segment.type === 'ref' && refKind(segment.relPath) !== 'expert')
  const dedupedRefs = refSegments.filter((segment, index, list) => {
    if (segment.type !== 'ref') return false
    const token = `@[${segment.name}](${segment.relPath})`
    return list.findIndex((item) => item.type === 'ref' && `@[${item.name}](${item.relPath})` === token) === index
  })

  const connectorItems = connectorSelection ?? []
  const hasAny = !!expert || selectedSkills.length > 0 || connectorItems.length > 0 || knowledgeItems.length > 0 || dedupedRefs.length > 0
  if (!hasAny) return null

  return (
    <div className="mx-0.5 mb-2 flex min-w-0 flex-wrap items-center gap-1.5 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-lowest)] px-2 py-1.5">
      {expert && (
        <ReferenceCard
          avatar={<ExpertAvatar expert={expert} size={18} rounded="rounded-full" />}
          title={localized(expert.name, locale)}
          subtitle={localized(expert.profession, locale)}
          removeLabel={removeLabel}
          onRemove={disabled ? undefined : () => void updateBinding({ expertId: null, interaction: 'agent' })}
        />
      )}
      {selectedSkills.map((name) => (
        <ReferenceCard
          key={`skill-${name}`}
          icon="auto_awesome"
          title={name}
          removeLabel={removeLabel}
          onRemove={disabled ? undefined : () => toggleSkill(name)}
        />
      ))}
      {connectorItems.map((name) => (
        <ReferenceCard
          key={`connector-${name}`}
          icon="extension"
          title={name}
          removeLabel={removeLabel}
          onRemove={disabled ? undefined : () => void removeConnector(name)}
        />
      ))}
      {knowledgeItems.map((item) => (
        <ReferenceCard
          key={`knowledge-${item.id}`}
          icon="menu_book"
          title={item.name}
          removeLabel={removeLabel}
          onRemove={disabled ? undefined : () => void updateBinding({ knowledgeBaseIds: knowledgeIds.filter((id) => id !== item.id) })}
        />
      ))}
      {dedupedRefs.map((segment) => {
        if (segment.type !== 'ref') return null
        const token = `@[${segment.name}](${segment.relPath})`
        return (
          <ReferenceCard
            key={`ref-${token}`}
            icon={segment.relPath.startsWith('session:') ? 'chat' : 'description'}
            title={segment.name || segment.relPath}
            subtitle={segment.relPath.startsWith('session:') ? t('composer.contextRef.session') : segment.relPath}
            removeLabel={removeLabel}
            onRemove={disabled ? undefined : () => onRemoveToken(token)}
          />
        )
      })}
      <button
        type="button"
        onClick={onFocusComposer}
        className="ml-auto shrink-0 rounded px-1.5 py-0.5 text-[11px] text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
      >
        {t('composer.contextRef.edit')}
      </button>
    </div>
  )
}
