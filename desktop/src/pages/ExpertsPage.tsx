// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useMemo, useState } from 'react'
import { useTranslation, type Locale, type TranslationKey } from '../i18n'
import {
  expertsApi,
  localized,
  type ExpertDetail,
  type ExpertInput,
  type ExpertKind,
  type ExpertMemberInput,
  type ExpertSummary,
  type LocalizedText,
} from '../api/experts'
import { SCENE_IDS } from '../api/scenes'
import { useExpertStore } from '../stores/expertStore'
import { useKnowledgeBaseStore } from '../stores/knowledgeBaseStore'
import { useProviderStore } from '../stores/providerStore'
import { useSessionContextStore } from '../stores/sessionContextStore'
import { useSettingsStore } from '../stores/settingsStore'
import { useSkillStore } from '../stores/skillStore'
import { useUIStore } from '../stores/uiStore'
import { openPage, usePageFocus } from '../lib/navigation'
import { startWithExpert } from '../lib/expertRuntime'
import { EXPERT_ICON_KEYS, symbolFor } from '../lib/symbolIcons'
import { chooseBrowserFiles } from '../lib/nativeDialogs'
import { formatRelativeTime } from '../lib/formatRelativeTime'
import { enabledProviderModelIds } from '../utils/providerModels'
import { modelTypesForId } from '../utils/modelTypes'
import { Button } from '../components/shared/Button'
import { Modal } from '../components/shared/Modal'
import { ConfirmDialog } from '../components/shared/ConfirmDialog'
import { ExpertAvatar } from '../components/experts/ExpertAvatar'
import { exportPackage, PackageImportButton } from '../components/packages/PackageDialogs'
import {
  EmptyState,
  ErrorBanner,
  FilterChip,
  FormField,
  INPUT_CLASS,
  LoadingState,
  PageHeader,
  SearchInput,
  SectionTitle,
  Segmented,
  SideCard,
  ToggleChip,
} from '../components/shared/PageChrome'
import styles from './WorkspacePage.module.css'

const EXPERT_COLORS = [
  '#6366F1',
  '#2563EB',
  '#0EA5E9',
  '#0D9488',
  '#16A34A',
  '#F59E0B',
  '#EA580C',
  '#E11D48',
  '#DB2777',
  '#7C3AED',
]
const MAX_TAGS = 3
const MAX_QUICK_PROMPTS = 3
const MAX_MEMBERS = 8
const MAX_SKILLS = 12
const MAX_KNOWLEDGE_BASES = 16
const AVATAR_ACCEPT = 'image/png,image/jpeg,image/webp,image/gif'
const AVATAR_MAX_BYTES = 4 * 1024 * 1024
const RESERVED_MEMBER_IDS = new Set(['main', 'lead'])

type SourceFilter = 'all' | 'builtin' | 'user'

type LocalizedField = 'name' | 'profession' | 'description' | 'greeting'

type MemberDraft = {
  key: string
  id: string
  name: LocalizedText
  role: LocalizedText
  prompt: string
}

type ExpertForm = {
  kind: ExpertKind
  name: LocalizedText
  profession: LocalizedText
  description: LocalizedText
  greeting: LocalizedText
  icon: string
  color: string
  category: string
  tags: LocalizedText[]
  quickPrompts: LocalizedText[]
  scenes: string[]
  skills: string[]
  knowledgeBaseIds: string[]
  model: string
  tools: string
  prompt: string
  members: MemberDraft[]
}

let memberSeed = 0

function nextMemberKey(): string {
  memberSeed += 1
  return `member-${memberSeed}`
}

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

function emptyText(): LocalizedText {
  return { zh: '', en: '' }
}

function trimText(text: LocalizedText): LocalizedText {
  return { zh: text.zh.trim(), en: text.en.trim() }
}

function hasText(text: LocalizedText): boolean {
  return !!(text.zh.trim() || text.en.trim())
}

function searchableText(expert: ExpertSummary): string {
  return [
    expert.id,
    expert.name.zh,
    expert.name.en,
    expert.profession.zh,
    expert.profession.en,
    expert.description.zh,
    expert.description.en,
    ...expert.tags.flatMap((tag) => [tag.zh, tag.en]),
  ]
    .join('\n')
    .toLowerCase()
}

function memberSlug(text: string): string {
  return text
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 36)
}

function normalizeMembers(members: MemberDraft[]): ExpertMemberInput[] {
  const used = new Set<string>()
  const out: ExpertMemberInput[] = []
  members.forEach((member, index) => {
    if (!hasText(member.name) || out.length >= MAX_MEMBERS) return
    let base = memberSlug(member.id) || memberSlug(member.name.en) || `member-${index + 1}`
    if (RESERVED_MEMBER_IDS.has(base)) base = `${base}-role`
    let id = base
    let suffix = 2
    while (used.has(id)) {
      id = `${base}-${suffix}`
      suffix += 1
    }
    used.add(id)
    out.push({ id, name: trimText(member.name), role: trimText(member.role), prompt: member.prompt })
  })
  return out
}

function formFrom(expert: ExpertDetail | null, category: string): ExpertForm {
  if (!expert) {
    return {
      kind: 'single',
      name: emptyText(),
      profession: emptyText(),
      description: emptyText(),
      greeting: emptyText(),
      icon: 'sparkles',
      color: EXPERT_COLORS[0]!,
      category,
      tags: [],
      quickPrompts: [],
      scenes: ['work'],
      skills: [],
      knowledgeBaseIds: [],
      model: '',
      tools: '',
      prompt: '',
      members: [],
    }
  }
  const memberPrompts = new Map(expert.memberPrompts.map((entry) => [entry.id, entry.prompt]))
  return {
    kind: expert.kind,
    name: { ...expert.name },
    profession: { ...expert.profession },
    description: { ...expert.description },
    greeting: { ...expert.greeting },
    icon: expert.icon,
    color: expert.color,
    category: expert.category,
    tags: expert.tags.map((tag) => ({ ...tag })),
    quickPrompts: expert.quickPrompts.map((prompt) => ({ ...prompt })),
    scenes: [...expert.scenes],
    skills: [...expert.skills],
    knowledgeBaseIds: [...expert.knowledgeBaseIds],
    model: expert.model ?? '',
    tools: expert.tools.join(', '),
    prompt: expert.prompt,
    members: expert.members.map((member) => ({
      key: nextMemberKey(),
      id: member.id,
      name: { ...member.name },
      role: { ...member.role },
      prompt: memberPrompts.get(member.id) ?? '',
    })),
  }
}

function inputFrom(form: ExpertForm): ExpertInput {
  const members = form.kind === 'team' ? normalizeMembers(form.members) : []
  const model = form.model.trim()
  const tools = form.tools
    .split(/[\s,，、;；]+/)
    .map((tool) => tool.trim())
    .filter(Boolean)
  return {
    kind: members.length > 0 ? 'team' : 'single',
    name: trimText(form.name),
    profession: trimText(form.profession),
    description: trimText(form.description),
    greeting: trimText(form.greeting),
    icon: form.icon,
    color: form.color,
    category: form.category,
    tags: form.tags.filter(hasText).map(trimText).slice(0, MAX_TAGS),
    quickPrompts: form.quickPrompts.filter(hasText).map(trimText).slice(0, MAX_QUICK_PROMPTS),
    scenes: form.scenes,
    skills: form.skills.slice(0, MAX_SKILLS),
    knowledgeBaseIds: form.knowledgeBaseIds.slice(0, MAX_KNOWLEDGE_BASES),
    ...(model ? { model } : { clearModel: true }),
    tools: Array.from(new Set(tools)),
    prompt: form.prompt,
    members,
  }
}

function formProblem(form: ExpertForm): TranslationKey | null {
  if (!hasText(form.name)) return 'experts.editor.nameRequired'
  if (form.kind === 'team' && !form.members.some((member) => hasText(member.name))) {
    return 'experts.editor.membersRequired'
  }
  return null
}

function toggleIn(list: string[], value: string): string[] {
  return list.includes(value) ? list.filter((entry) => entry !== value) : [...list, value]
}

export function ExpertsPage() {
  const t = useTranslation()
  const locale = useSettingsStore((s) => s.locale)
  const experts = useExpertStore((s) => s.experts)
  const categories = useExpertStore((s) => s.categories)
  const loaded = useExpertStore((s) => s.loaded)
  const loading = useExpertStore((s) => s.loading)
  const error = useExpertStore((s) => s.error)
  const fetchExperts = useExpertStore((s) => s.fetch)
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [editing, setEditing] = useState<ExpertDetail | 'new' | null>(null)
  const [query, setQuery] = useState('')
  const [category, setCategory] = useState<string | null>(null)
  const [source, setSource] = useState<SourceFilter>('all')
  const [detailVersion, setDetailVersion] = useState(0)

  useEffect(() => {
    void fetchExperts()
  }, [fetchExperts])

  usePageFocus('experts', (id) => setSelectedId(id))

  const searchIndex = useMemo(
    () => new Map(experts.map((expert) => [expert.id, searchableText(expert)])),
    [experts],
  )

  const categoryCounts = useMemo(() => {
    const counts = new Map<string, number>()
    for (const expert of experts) counts.set(expert.category, (counts.get(expert.category) ?? 0) + 1)
    return counts
  }, [experts])

  const userCount = useMemo(() => experts.filter((expert) => expert.source === 'user').length, [experts])

  const visible = useMemo(() => {
    const needle = query.trim().toLowerCase()
    return experts.filter(
      (expert) =>
        (!category || expert.category === category) &&
        (source === 'all' || expert.source === source) &&
        (!needle || (searchIndex.get(expert.id) ?? '').includes(needle)),
    )
  }, [experts, searchIndex, query, category, source])

  const editor = editing && (
    <ExpertEditor
      expert={editing === 'new' ? null : editing}
      categories={categories}
      onClose={() => setEditing(null)}
      onSaved={(saved) => {
        setEditing(null)
        useExpertStore.getState().upsert(saved)
        setDetailVersion((v) => v + 1)
        setSelectedId(saved.id)
      }}
    />
  )

  if (selectedId) {
    return (
      <>
        <ExpertDetailView
          expertId={selectedId}
          version={detailVersion}
          onBack={() => setSelectedId(null)}
          onOpen={setSelectedId}
          onEdit={setEditing}
        />
        {editor}
      </>
    )
  }

  const addIcon = <span className="material-symbols-outlined text-[15px]">add</span>

  return (
    <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-y-auto`}>
      <PageHeader
        icon="person_celebrate"
        title={t('experts.title')}
        subtitle={t('experts.subtitle')}
        actions={
          <>
            <PackageImportButton
              onInstalled={(outcome) => {
                void fetchExperts(true)
                if (outcome.kind === 'expert') setSelectedId(outcome.id)
              }}
            />
            <Button size="sm" icon={addIcon} onClick={() => setEditing('new')}>
              {t('experts.new')}
            </Button>
          </>
        }
      />
      <div className="flex flex-col gap-2.5 px-6 pb-4">
        <div className="flex flex-wrap items-center gap-2">
          <SearchInput value={query} onChange={setQuery} placeholder={t('experts.search')} className="w-64" />
          <FilterChip active={source === 'all'} onClick={() => setSource('all')}>
            {t('experts.source.all')}
          </FilterChip>
          <FilterChip active={source === 'builtin'} onClick={() => setSource('builtin')}>
            {t('experts.source.builtin')}
          </FilterChip>
          <FilterChip active={source === 'user'} onClick={() => setSource('user')}>
            {t('experts.source.user')}
            {userCount > 0 && <span className="opacity-60">{userCount}</span>}
          </FilterChip>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          <FilterChip active={!category} onClick={() => setCategory(null)}>
            {t('experts.category.all')}
          </FilterChip>
          {categories
            .filter((entry) => categoryCounts.has(entry))
            .map((entry) => (
              <FilterChip
                key={entry}
                active={category === entry}
                onClick={() => setCategory(category === entry ? null : entry)}
              >
                {t(`experts.category.${entry}` as TranslationKey)}
                <span className="opacity-60">{categoryCounts.get(entry)}</span>
              </FilterChip>
            ))}
        </div>
      </div>
      <div className="px-6 pb-8">
        {!loaded && loading ? (
          <LoadingState />
        ) : error && !loaded ? (
          <ErrorBanner message={error} />
        ) : visible.length === 0 ? (
          experts.length === 0 ? (
            <EmptyState
              icon="person_celebrate"
              title={t('experts.empty')}
              hint={t('experts.emptyHint')}
              action={
                <Button size="sm" icon={addIcon} onClick={() => setEditing('new')}>
                  {t('experts.new')}
                </Button>
              }
            />
          ) : (
            <EmptyState icon="search_off" title={t('experts.noMatch')} />
          )
        ) : (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,250px),1fr))] gap-3">
            {visible.map((expert) => (
              <ExpertCard
                key={expert.id}
                expert={expert}
                locale={locale}
                onOpen={() => setSelectedId(expert.id)}
              />
            ))}
          </div>
        )}
      </div>
      {editor}
    </div>
  )
}

function ExpertCard({
  expert,
  locale,
  onOpen,
}: {
  expert: ExpertSummary
  locale: Locale
  onOpen: () => void
}) {
  const t = useTranslation()
  const tags = expert.tags.map((tag) => localized(tag, locale)).filter(Boolean)
  return (
    <div className="flex flex-col rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] p-3 transition-colors hover:border-[var(--color-text-tertiary)]">
      <button type="button" onClick={onOpen} className="flex flex-1 flex-col gap-2 text-left">
        <div className="flex items-start gap-3">
          <ExpertAvatar expert={expert} size={44} />
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-1.5">
              <span className="truncate text-sm font-semibold text-[var(--color-text-primary)]">
                {localized(expert.name, locale)}
              </span>
              {expert.kind === 'team' && (
                <span className="flex-shrink-0 rounded bg-[var(--color-surface-container-high)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-secondary)]">
                  {t('experts.teamBadge', { count: expert.members.length })}
                </span>
              )}
            </div>
            <div className="truncate text-[11px] text-[var(--color-text-tertiary)]">
              {localized(expert.profession, locale)}
            </div>
          </div>
        </div>
        <p className="line-clamp-2 min-h-[2.6em] text-xs leading-relaxed text-[var(--color-text-secondary)]">
          {localized(expert.description, locale) || t('experts.noDescription')}
        </p>
        {tags.length > 0 && (
          <div className="flex flex-wrap gap-1">
            {tags.map((tag, index) => (
              <span
                key={`${index}-${tag}`}
                className="rounded-full bg-[var(--color-surface-container-high)] px-2 py-0.5 text-[10px] text-[var(--color-text-secondary)]"
              >
                {tag}
              </span>
            ))}
          </div>
        )}
      </button>
      <div className="mt-3 flex items-center gap-2 border-t border-[var(--color-border)] pt-3">
        <span className="text-[10px] text-[var(--color-text-tertiary)]">
          {expert.source === 'builtin' ? t('experts.source.builtin') : t('experts.source.user')}
        </span>
        <Button
          size="sm"
          variant="secondary"
          className="ml-auto"
          icon={<span className="material-symbols-outlined text-[15px]">chat</span>}
          onClick={() => startWithExpert(expert)}
        >
          {t('experts.use')}
        </Button>
      </div>
    </div>
  )
}

function ExpertDetailView({
  expertId,
  version,
  onBack,
  onOpen,
  onEdit,
}: {
  expertId: string
  version: number
  onBack: () => void
  onOpen: (id: string) => void
  onEdit: (expert: ExpertDetail) => void
}) {
  const t = useTranslation()
  const locale = useSettingsStore((s) => s.locale)
  const addToast = useUIStore((s) => s.addToast)
  const bases = useKnowledgeBaseStore((s) => s.bases)
  const fetchBases = useKnowledgeBaseStore((s) => s.fetch)
  const providers = useProviderStore((s) => s.providers)
  const [detail, setDetail] = useState<ExpertDetail | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [duplicating, setDuplicating] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)

  const load = useCallback(async () => {
    try {
      const { expert } = await expertsApi.get(expertId)
      setDetail(expert)
      setError(null)
    } catch (err) {
      setError(errorText(err))
    }
  }, [expertId])

  useEffect(() => {
    void load()
  }, [load, version])

  useEffect(() => {
    void fetchBases()
  }, [fetchBases])

  const duplicate = async () => {
    if (!detail) return
    setDuplicating(true)
    try {
      const { expert: copy } = await expertsApi.duplicate(detail.id)
      useExpertStore.getState().upsert(copy)
      addToast({ type: 'success', message: t('experts.duplicated') })
      onOpen(copy.id)
      onEdit(copy)
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    } finally {
      setDuplicating(false)
    }
  }

  const remove = async () => {
    try {
      await expertsApi.remove(expertId)
      useExpertStore.getState().drop(expertId)
      const contextStore = useSessionContextStore.getState()
      if (contextStore.draft.expertId === expertId) {
        contextStore.setDraft({
          expertId: null,
          interaction: contextStore.draft.interaction === 'expert' ? 'agent' : contextStore.draft.interaction,
        })
      }
      setConfirmDelete(false)
      addToast({ type: 'success', message: t('experts.deleted') })
      onBack()
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    }
  }

  const current = detail && detail.id === expertId ? detail : null

  if (!current) {
    if (error) {
      return (
        <div className="flex flex-1 flex-col items-center justify-center gap-3 text-xs">
          <span className="text-[var(--color-error)]">{error}</span>
          <Button variant="secondary" size="sm" onClick={onBack}>
            {t('common.back')}
          </Button>
        </div>
      )
    }
    return <LoadingState />
  }

  const name = localized(current.name, locale)
  const tags = current.tags.map((tag) => localized(tag, locale)).filter(Boolean)
  const greeting = localized(current.greeting, locale)
  const quickPrompts = current.quickPrompts.map((prompt) => localized(prompt, locale)).filter(Boolean)
  const memberPrompts = new Map(current.memberPrompts.map((entry) => [entry.id, entry.prompt]))
  const modelReady =
    !current.model || providers.some((provider) => enabledProviderModelIds(provider).includes(current.model!))
  const sourceLabel = current.source === 'builtin' ? t('experts.source.builtin') : t('experts.source.user')

  return (
    <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-y-auto`}>
      <PageHeader
        icon={symbolFor(current.icon)}
        iconColor={current.color}
        title={name}
        subtitle={localized(current.profession, locale)}
        onBack={onBack}
        actions={
          <>
            <Button
              variant="ghost"
              size="sm"
              icon={<span className="material-symbols-outlined text-[15px]">ios_share</span>}
              onClick={() => void exportPackage('expert', current.id, name)}
            >
              {t('packages.export.button')}
            </Button>
            <Button
              variant="ghost"
              size="sm"
              loading={duplicating}
              icon={<span className="material-symbols-outlined text-[15px]">content_copy</span>}
              onClick={() => void duplicate()}
            >
              {current.editable ? t('experts.duplicate') : t('experts.duplicateToCustomize')}
            </Button>
            {current.editable && (
              <>
                <Button variant="ghost" size="sm" onClick={() => setConfirmDelete(true)}>
                  {t('common.delete')}
                </Button>
                <Button variant="secondary" size="sm" onClick={() => onEdit(current)}>
                  {t('common.edit')}
                </Button>
              </>
            )}
            <Button
              size="sm"
              icon={<span className="material-symbols-outlined text-[15px]">chat</span>}
              onClick={() => startWithExpert(current)}
            >
              {t('experts.use')}
            </Button>
          </>
        }
      />
      <div className={`${styles.detailGrid} grid gap-4 px-6 pb-6`}>
        <div className="min-w-0 space-y-5">
          <section className="flex items-start gap-4 rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-4">
            <ExpertAvatar expert={current} size={56} rounded="rounded-2xl" />
            <div className="min-w-0 flex-1">
              <p className="whitespace-pre-wrap text-sm leading-relaxed text-[var(--color-text-secondary)]">
                {localized(current.description, locale) || t('experts.noDescription')}
              </p>
              {tags.length > 0 && (
                <div className="mt-2 flex flex-wrap gap-1">
                  {tags.map((tag, index) => (
                    <span
                      key={`${index}-${tag}`}
                      className="rounded-full bg-[var(--color-surface-container-high)] px-2 py-0.5 text-[10px] text-[var(--color-text-secondary)]"
                    >
                      {tag}
                    </span>
                  ))}
                </div>
              )}
            </div>
          </section>

          {greeting && (
            <section>
              <SectionTitle>{t('experts.detail.greeting')}</SectionTitle>
              <div className="flex items-start gap-2.5">
                <ExpertAvatar expert={current} size={28} rounded="rounded-full" />
                <div className="whitespace-pre-wrap rounded-2xl rounded-tl-sm border border-[var(--color-border)] bg-[var(--color-surface)] px-3.5 py-2.5 text-sm leading-relaxed text-[var(--color-text-primary)]">
                  {greeting}
                </div>
              </div>
            </section>
          )}

          {quickPrompts.length > 0 && (
            <section>
              <SectionTitle>{t('experts.detail.quickPrompts')}</SectionTitle>
              <div className="grid gap-2 sm:grid-cols-2">
                {quickPrompts.map((prompt, index) => (
                  <button
                    key={index}
                    type="button"
                    onClick={() => startWithExpert(current, prompt)}
                    className="group flex items-start gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-3 text-left transition-colors hover:border-[var(--color-brand)]/40 hover:bg-[var(--color-surface-hover)]"
                  >
                    <span className="material-symbols-outlined mt-0.5 text-[16px] text-[var(--color-brand)]">bolt</span>
                    <span className="line-clamp-3 min-w-0 flex-1 text-xs leading-relaxed text-[var(--color-text-primary)]">
                      {prompt}
                    </span>
                    <span className="material-symbols-outlined text-[15px] text-[var(--color-text-tertiary)] opacity-0 transition-opacity group-hover:opacity-100">
                      arrow_forward
                    </span>
                  </button>
                ))}
              </div>
            </section>
          )}

          {current.kind === 'team' && current.members.length > 0 && (
            <section>
              <SectionTitle>{t('experts.detail.members', { count: current.members.length })}</SectionTitle>
              <div className="space-y-2">
                {current.members.map((member) => {
                  const memberName = localized(member.name, locale) || member.id
                  const prompt = memberPrompts.get(member.id) ?? ''
                  return (
                    <div
                      key={member.id}
                      className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-3"
                    >
                      <div className="flex items-center gap-2">
                        <span className="flex h-7 w-7 flex-shrink-0 items-center justify-center rounded-full bg-[var(--color-surface-container-high)] text-[11px] font-semibold text-[var(--color-text-secondary)]">
                          {memberName.slice(0, 1).toUpperCase()}
                        </span>
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-xs font-semibold text-[var(--color-text-primary)]">{memberName}</div>
                          <div className="truncate text-[11px] text-[var(--color-text-tertiary)]">
                            {localized(member.role, locale)}
                          </div>
                        </div>
                        <code className="text-[10px] text-[var(--color-text-tertiary)]">{member.id}</code>
                      </div>
                      {prompt && (
                        <details className="mt-2">
                          <summary className="cursor-pointer text-[11px] text-[var(--color-text-secondary)]">
                            {t('experts.detail.showPrompt')}
                          </summary>
                          <pre className="mt-1.5 max-h-60 overflow-auto whitespace-pre-wrap rounded-lg bg-[var(--color-surface-container-low)] p-2.5 font-[var(--font-mono)] text-[11px] leading-relaxed text-[var(--color-text-primary)]">
                            {prompt}
                          </pre>
                        </details>
                      )}
                    </div>
                  )
                })}
              </div>
            </section>
          )}

          <section>
            <SectionTitle>
              {current.kind === 'team' ? t('experts.detail.leadPrompt') : t('experts.detail.prompt')}
            </SectionTitle>
            <details className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)]">
              <summary className="cursor-pointer px-3 py-2 text-xs text-[var(--color-text-secondary)]">
                {t('experts.detail.showPrompt')}
              </summary>
              <pre className="max-h-[420px] overflow-auto whitespace-pre-wrap border-t border-[var(--color-border)] px-3 py-2.5 font-[var(--font-mono)] text-[11px] leading-relaxed text-[var(--color-text-primary)]">
                {current.prompt}
              </pre>
            </details>
          </section>
        </div>

        <aside className="space-y-4">
          <SideCard title={t('experts.detail.about')}>
            <dl className="space-y-1.5">
              <InfoRow
                label={t('experts.field.category')}
                value={t(`experts.category.${current.category}` as TranslationKey)}
              />
              <InfoRow
                label={t('experts.field.scenes')}
                value={
                  current.scenes.length > 0
                    ? current.scenes.map((scene) => t(`scene.${scene}` as TranslationKey)).join(' · ')
                    : t('experts.detail.anyScene')
                }
              />
              <InfoRow
                label={t('experts.field.model')}
                value={
                  current.model
                    ? modelReady
                      ? current.model
                      : t('experts.detail.modelMissing', { model: current.model })
                    : t('experts.detail.modelDefault')
                }
              />
              <InfoRow label={t('experts.detail.version')} value={current.version} />
              {current.author && <InfoRow label={t('experts.detail.author')} value={current.author} />}
              <InfoRow label={t('experts.detail.source')} value={sourceLabel} />
              {current.updatedAt > 0 && (
                <InfoRow
                  label={t('experts.detail.updated')}
                  value={formatRelativeTime(current.updatedAt, undefined, 'minute')}
                />
              )}
            </dl>
          </SideCard>

          <SideCard title={t('experts.field.skills')}>
            {current.skills.length === 0 && current.bundledSkills.length === 0 ? (
              <span className="text-xs text-[var(--color-text-tertiary)]">{t('experts.detail.none')}</span>
            ) : (
              <div className="space-y-1">
                {current.bundledSkills.map((skill) => (
                  <div key={`bundled-${skill.name}`} className="px-1.5 py-1">
                    <div className="flex items-center gap-1.5 text-xs font-medium text-[var(--color-text-primary)]">
                      <span className="material-symbols-outlined text-[14px] text-[var(--color-brand)]">inventory_2</span>
                      <span className="min-w-0 flex-1 truncate">{skill.name}</span>
                      <span className="text-[10px] text-[var(--color-text-tertiary)]">{t('experts.detail.bundled')}</span>
                    </div>
                    {skill.description && (
                      <p className="line-clamp-2 pl-5 text-[11px] text-[var(--color-text-tertiary)]">{skill.description}</p>
                    )}
                  </div>
                ))}
                {current.skills.map((skill) => (
                  <button
                    key={skill}
                    type="button"
                    onClick={() => openPage('skills', skill)}
                    className="flex w-full items-center gap-1.5 rounded-lg px-1.5 py-1 text-left text-xs text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]"
                  >
                    <span className="material-symbols-outlined text-[14px] text-[var(--color-text-tertiary)]">extension</span>
                    <span className="truncate">{skill}</span>
                  </button>
                ))}
              </div>
            )}
          </SideCard>

          <SideCard title={t('experts.field.knowledgeBases')}>
            {current.knowledgeBaseIds.length === 0 ? (
              <span className="text-xs text-[var(--color-text-tertiary)]">{t('experts.detail.none')}</span>
            ) : (
              <div className="space-y-1">
                {current.knowledgeBaseIds.map((id) => {
                  const base = bases.find((entry) => entry.id === id)
                  return (
                    <button
                      key={id}
                      type="button"
                      disabled={!base}
                      onClick={() => openPage('knowledge', id)}
                      className="flex w-full items-center gap-1.5 rounded-lg px-1.5 py-1 text-left text-xs text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)] disabled:cursor-default disabled:text-[var(--color-text-tertiary)] disabled:hover:bg-transparent"
                    >
                      <span className="material-symbols-outlined text-[14px] text-[var(--color-text-tertiary)]">menu_book</span>
                      <span className="min-w-0 flex-1 truncate">{base ? base.name : id}</span>
                      {!base && <span className="text-[10px]">{t('experts.detail.missing')}</span>}
                    </button>
                  )
                })}
              </div>
            )}
          </SideCard>

          {current.tools.length > 0 && (
            <SideCard title={t('experts.field.tools')}>
              <div className="flex flex-wrap gap-1">
                {current.tools.map((tool) => (
                  <code
                    key={tool}
                    className="rounded bg-[var(--color-surface-container-high)] px-1.5 py-0.5 text-[10px] text-[var(--color-text-secondary)]"
                  >
                    {tool}
                  </code>
                ))}
              </div>
            </SideCard>
          )}
        </aside>
      </div>
      <ConfirmDialog
        open={confirmDelete}
        onClose={() => setConfirmDelete(false)}
        onConfirm={remove}
        title={t('experts.deleteTitle')}
        body={t('experts.deleteBody', { name })}
        confirmLabel={t('common.delete')}
        cancelLabel={t('common.cancel')}
        confirmVariant="danger"
      />
    </div>
  )
}

function InfoRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-start gap-2">
      <dt className="w-16 flex-shrink-0 text-[11px] text-[var(--color-text-tertiary)]">{label}</dt>
      <dd className="min-w-0 flex-1 text-[11px] text-[var(--color-text-primary)] [overflow-wrap:anywhere]">{value}</dd>
    </div>
  )
}

function ExpertEditor({
  expert,
  categories,
  onClose,
  onSaved,
}: {
  expert: ExpertDetail | null
  categories: string[]
  onClose: () => void
  onSaved: (expert: ExpertDetail) => void
}) {
  const t = useTranslation()
  const locale = useSettingsStore((s) => s.locale)
  const addToast = useUIStore((s) => s.addToast)
  const skills = useSkillStore((s) => s.skills)
  const fetchSkills = useSkillStore((s) => s.fetchSkills)
  const bases = useKnowledgeBaseStore((s) => s.bases)
  const fetchBases = useKnowledgeBaseStore((s) => s.fetch)
  const providers = useProviderStore((s) => s.providers)
  const fetchProviders = useProviderStore((s) => s.fetchProviders)
  const [form, setForm] = useState<ExpertForm>(() => formFrom(expert, categories[0] ?? 'office'))
  const [lang, setLang] = useState<Locale>(locale)
  const [savedId, setSavedId] = useState<string | null>(expert?.id ?? null)
  const [pendingAvatar, setPendingAvatar] = useState<File | null>(null)
  const [avatarPreview, setAvatarPreview] = useState<string | null>(null)
  const [removeAvatar, setRemoveAvatar] = useState(false)
  const [skillQuery, setSkillQuery] = useState('')
  const [problem, setProblem] = useState<TranslationKey | null>(null)
  const [saving, setSaving] = useState(false)

  useEffect(() => {
    void fetchBases()
    if (useSkillStore.getState().skills.length === 0) void fetchSkills()
    if (useProviderStore.getState().providers.length === 0) void fetchProviders()
  }, [fetchBases, fetchSkills, fetchProviders])

  useEffect(() => {
    if (!pendingAvatar) {
      setAvatarPreview(null)
      return
    }
    const url = URL.createObjectURL(pendingAvatar)
    setAvatarPreview(url)
    return () => URL.revokeObjectURL(url)
  }, [pendingAvatar])

  const patch = (next: Partial<ExpertForm>) => {
    setForm((currentForm) => ({ ...currentForm, ...next }))
    setProblem(null)
  }

  const setLocalized = (field: LocalizedField, value: string) => {
    setForm((currentForm) => ({ ...currentForm, [field]: { ...currentForm[field], [lang]: value } }))
    setProblem(null)
  }

  const otherLang: Locale = lang === 'zh' ? 'en' : 'zh'
  const placeholderFor = (field: LocalizedField, fallback: string) => form[field][otherLang] || fallback

  const modelGroups = useMemo(
    () =>
      providers
        .map((provider) => ({
          id: provider.id,
          name: provider.name,
          models: enabledProviderModelIds(provider).filter((model) =>
            modelTypesForId(provider, model).includes('text'),
          ),
        }))
        .filter((group) => group.models.length > 0),
    [providers],
  )
  const modelKnown = !form.model || modelGroups.some((group) => group.models.includes(form.model))

  const skillChoices = useMemo(() => {
    const labels = new Map<string, string>()
    for (const skill of skills) {
      if (!labels.has(skill.name)) labels.set(skill.name, skill.displayName || skill.name)
    }
    for (const name of form.skills) {
      if (!labels.has(name)) labels.set(name, name)
    }
    const needle = skillQuery.trim().toLowerCase()
    return Array.from(labels.entries())
      .filter(([name, label]) => !needle || name.toLowerCase().includes(needle) || label.toLowerCase().includes(needle))
      .sort(([a], [b]) => a.localeCompare(b))
  }, [skills, form.skills, skillQuery])

  const chooseAvatar = async () => {
    const [file] = await chooseBrowserFiles(AVATAR_ACCEPT, false)
    if (!file) return
    if (file.size > AVATAR_MAX_BYTES) {
      addToast({ type: 'error', message: t('experts.editor.avatarTooLarge') })
      return
    }
    setPendingAvatar(file)
    setRemoveAvatar(false)
  }

  const close = () => {
    if (savedId && savedId !== expert?.id) void useExpertStore.getState().fetch(true)
    onClose()
  }

  const save = async () => {
    const issue = formProblem(form)
    if (issue) {
      setProblem(issue)
      return
    }
    setSaving(true)
    try {
      const input = inputFrom(form)
      let saved = savedId
        ? (await expertsApi.update(savedId, input)).expert
        : (await expertsApi.create(input)).expert
      setSavedId(saved.id)
      if (pendingAvatar) {
        saved = (await expertsApi.setAvatar(saved.id, pendingAvatar)).expert
      } else if (removeAvatar && saved.hasAvatar) {
        saved = (await expertsApi.clearAvatar(saved.id)).expert
      }
      addToast({ type: 'success', message: t('experts.saved') })
      onSaved(saved)
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    } finally {
      setSaving(false)
    }
  }

  const updateMember = (key: string, next: Partial<MemberDraft>) =>
    patch({ members: form.members.map((member) => (member.key === key ? { ...member, ...next } : member)) })

  const addMember = () =>
    patch({
      members: [
        ...form.members,
        { key: nextMemberKey(), id: '', name: emptyText(), role: emptyText(), prompt: '' },
      ],
    })

  const showsStoredAvatar = !!expert?.hasAvatar && !removeAvatar && !pendingAvatar
  const previewExpert = {
    id: expert?.id ?? '',
    icon: form.icon,
    color: form.color,
    hasAvatar: showsStoredAvatar,
    updatedAt: expert?.updatedAt ?? 0,
    name: form.name,
    kind: form.kind,
  }

  return (
    <Modal
      open
      onClose={saving ? () => {} : close}
      title={expert ? t('experts.editor.editTitle') : t('experts.editor.newTitle')}
      width={760}
      footer={
        <>
          {problem && (
            <span className="mr-auto text-xs text-[var(--color-error)]">{t(problem)}</span>
          )}
          <Button variant="secondary" onClick={close} disabled={saving}>
            {t('common.cancel')}
          </Button>
          <Button onClick={() => void save()} loading={saving}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <div className="space-y-5">
        <div className="flex flex-wrap items-start gap-4">
          <div className="flex flex-col items-center gap-2">
            {avatarPreview ? (
              <img
                src={avatarPreview}
                alt=""
                className="h-16 w-16 rounded-2xl object-cover"
                draggable={false}
              />
            ) : (
              <ExpertAvatar expert={previewExpert} size={64} rounded="rounded-2xl" />
            )}
            <div className="flex gap-1">
              <button
                type="button"
                onClick={() => void chooseAvatar()}
                className="rounded-md px-1.5 py-0.5 text-[11px] font-medium text-[var(--color-brand)] hover:bg-[var(--color-surface-hover)]"
              >
                {t('experts.editor.uploadAvatar')}
              </button>
              {(pendingAvatar || showsStoredAvatar) && (
                <button
                  type="button"
                  onClick={() => {
                    setPendingAvatar(null)
                    setRemoveAvatar(true)
                  }}
                  className="rounded-md px-1.5 py-0.5 text-[11px] text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-error)]"
                >
                  {t('common.remove')}
                </button>
              )}
            </div>
          </div>
          <div className="min-w-0 flex-1 space-y-3">
            <FormField label={t('experts.field.icon')} group>
              <div className="flex flex-wrap gap-1">
                {EXPERT_ICON_KEYS.map((key) => (
                  <button
                    key={key}
                    type="button"
                    aria-label={key}
                    aria-pressed={form.icon === key}
                    onClick={() => patch({ icon: key })}
                    className={`flex h-7 w-7 items-center justify-center rounded-lg transition-colors ${
                      form.icon === key
                        ? 'bg-[var(--color-primary-fixed)] text-[var(--color-brand)]'
                        : 'text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
                    }`}
                  >
                    <span className="material-symbols-outlined text-[16px]">{symbolFor(key)}</span>
                  </button>
                ))}
              </div>
            </FormField>
            <FormField label={t('experts.field.color')} group>
              <div className="flex flex-wrap items-center gap-2">
                {EXPERT_COLORS.map((value) => (
                  <button
                    key={value}
                    type="button"
                    aria-label={value}
                    aria-pressed={form.color.toUpperCase() === value}
                    onClick={() => patch({ color: value })}
                    className={`h-6 w-6 rounded-full ${
                      form.color.toUpperCase() === value ? 'ring-2 ring-[var(--color-border-focus)] ring-offset-2' : ''
                    }`}
                    style={{ backgroundColor: value }}
                  />
                ))}
                <input
                  type="color"
                  value={/^#[0-9a-fA-F]{6}$/.test(form.color) ? form.color : EXPERT_COLORS[0]!}
                  onChange={(e) => patch({ color: e.target.value.toUpperCase() })}
                  aria-label={t('experts.editor.customColor')}
                  title={t('experts.editor.customColor')}
                  className="h-6 w-8 cursor-pointer rounded border border-[var(--color-border)] bg-transparent"
                />
              </div>
            </FormField>
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--color-surface-container-low)] px-3 py-2">
          <span className="text-[11px] text-[var(--color-text-tertiary)]">{t('experts.editor.languageHint')}</span>
          <Segmented
            value={lang}
            label={t('experts.editor.language')}
            onChange={setLang}
            options={[
              { id: 'zh', label: t('experts.editor.langZh') },
              { id: 'en', label: t('experts.editor.langEn') },
            ]}
          />
        </div>

        <div className="grid gap-3 sm:grid-cols-2">
          <FormField label={t('experts.field.name')}>
            <input
              className={INPUT_CLASS}
              value={form.name[lang]}
              maxLength={60}
              placeholder={placeholderFor('name', t('experts.editor.namePlaceholder'))}
              onChange={(e) => setLocalized('name', e.target.value)}
            />
          </FormField>
          <FormField label={t('experts.field.profession')}>
            <input
              className={INPUT_CLASS}
              value={form.profession[lang]}
              maxLength={80}
              placeholder={placeholderFor('profession', t('experts.editor.professionPlaceholder'))}
              onChange={(e) => setLocalized('profession', e.target.value)}
            />
          </FormField>
        </div>
        <FormField label={t('experts.field.description')}>
          <textarea
            className={`${INPUT_CLASS} min-h-[60px]`}
            value={form.description[lang]}
            maxLength={800}
            placeholder={placeholderFor('description', '')}
            onChange={(e) => setLocalized('description', e.target.value)}
          />
        </FormField>
        <FormField label={t('experts.field.greeting')} hint={t('experts.editor.greetingHint')}>
          <textarea
            className={`${INPUT_CLASS} min-h-[52px]`}
            value={form.greeting[lang]}
            maxLength={800}
            placeholder={placeholderFor('greeting', '')}
            onChange={(e) => setLocalized('greeting', e.target.value)}
          />
        </FormField>

        <div className="grid gap-3 sm:grid-cols-2">
          <FormField label={t('experts.field.category')}>
            <select className={INPUT_CLASS} value={form.category} onChange={(e) => patch({ category: e.target.value })}>
              {categories.map((entry) => (
                <option key={entry} value={entry}>
                  {t(`experts.category.${entry}` as TranslationKey)}
                </option>
              ))}
            </select>
          </FormField>
          <FormField label={t('experts.field.scenes')} hint={t('experts.editor.scenesHint')} group>
            <div className="flex flex-wrap gap-1.5">
              {SCENE_IDS.map((scene) => (
                <ToggleChip
                  key={scene}
                  active={form.scenes.includes(scene)}
                  onClick={() => patch({ scenes: toggleIn(form.scenes, scene) })}
                >
                  {t(`scene.${scene}` as TranslationKey)}
                </ToggleChip>
              ))}
            </div>
          </FormField>
        </div>

        <div className="grid gap-3 sm:grid-cols-2">
          <FormField label={t('experts.field.tags')} hint={t('experts.editor.limit', { count: MAX_TAGS })} group>
            <LocalizedListEditor
              items={form.tags}
              lang={lang}
              max={MAX_TAGS}
              placeholder={t('experts.editor.tagPlaceholder')}
              addLabel={t('experts.editor.addTag')}
              onChange={(tags) => patch({ tags })}
            />
          </FormField>
          <FormField
            label={t('experts.field.quickPrompts')}
            hint={t('experts.editor.limit', { count: MAX_QUICK_PROMPTS })}
            group
          >
            <LocalizedListEditor
              items={form.quickPrompts}
              lang={lang}
              max={MAX_QUICK_PROMPTS}
              multiline
              placeholder={t('experts.editor.quickPromptPlaceholder')}
              addLabel={t('experts.editor.addQuickPrompt')}
              onChange={(quickPrompts) => patch({ quickPrompts })}
            />
          </FormField>
        </div>

        <div className="space-y-3 border-t border-[var(--color-border)] pt-4">
          <SectionTitle>{t('experts.editor.capabilities')}</SectionTitle>
          <FormField label={t('experts.field.model')} hint={t('experts.editor.modelHint')}>
            <select className={INPUT_CLASS} value={form.model} onChange={(e) => patch({ model: e.target.value })}>
              <option value="">{t('experts.detail.modelDefault')}</option>
              {!modelKnown && (
                <option value={form.model}>{t('experts.detail.modelMissing', { model: form.model })}</option>
              )}
              {modelGroups.map((group) => (
                <optgroup key={group.id} label={group.name}>
                  {group.models.map((model) => (
                    <option key={`${group.id}:${model}`} value={model}>
                      {model}
                    </option>
                  ))}
                </optgroup>
              ))}
            </select>
          </FormField>
          <FormField
            label={t('experts.field.skills')}
            hint={t('experts.editor.skillsHint', { count: form.skills.length, max: MAX_SKILLS })}
            group
          >
            <div className="space-y-1.5">
              <input
                className={INPUT_CLASS}
                value={skillQuery}
                placeholder={t('experts.editor.skillSearch')}
                aria-label={t('experts.editor.skillSearch')}
                onChange={(e) => setSkillQuery(e.target.value)}
              />
              {skillChoices.length === 0 ? (
                <span className="block text-xs text-[var(--color-text-tertiary)]">{t('experts.editor.noSkills')}</span>
              ) : (
                <div className="flex max-h-28 flex-wrap gap-1.5 overflow-y-auto">
                  {skillChoices.map(([name, label]) => {
                    const on = form.skills.includes(name)
                    return (
                      <ToggleChip
                        key={name}
                        active={on}
                        disabled={!on && form.skills.length >= MAX_SKILLS}
                        onClick={() => patch({ skills: toggleIn(form.skills, name) })}
                      >
                        {label}
                      </ToggleChip>
                    )
                  })}
                </div>
              )}
            </div>
          </FormField>
          <FormField label={t('experts.field.knowledgeBases')} group>
            {bases.length === 0 ? (
              <span className="text-xs text-[var(--color-text-tertiary)]">{t('composer.knowledge.empty')}</span>
            ) : (
              <div className="flex flex-wrap gap-1.5">
                {bases.map((base) => {
                  const on = form.knowledgeBaseIds.includes(base.id)
                  return (
                    <ToggleChip
                      key={base.id}
                      active={on}
                      disabled={!on && form.knowledgeBaseIds.length >= MAX_KNOWLEDGE_BASES}
                      onClick={() => patch({ knowledgeBaseIds: toggleIn(form.knowledgeBaseIds, base.id) })}
                    >
                      {base.name}
                    </ToggleChip>
                  )
                })}
              </div>
            )}
          </FormField>
          <FormField label={t('experts.field.tools')} hint={t('experts.editor.toolsHint')}>
            <input
              className={`${INPUT_CLASS} font-[var(--font-mono)]`}
              value={form.tools}
              placeholder="web_search, docx_edit"
              onChange={(e) => patch({ tools: e.target.value })}
            />
          </FormField>
          <FormField
            label={form.kind === 'team' ? t('experts.detail.leadPrompt') : t('experts.detail.prompt')}
            hint={t('experts.editor.promptHint')}
          >
            <textarea
              className={`${INPUT_CLASS} min-h-[180px] font-[var(--font-mono)] leading-relaxed`}
              value={form.prompt}
              onChange={(e) => patch({ prompt: e.target.value })}
            />
          </FormField>
        </div>

        <div className="space-y-3 border-t border-[var(--color-border)] pt-4">
          <SectionTitle
            actions={
              <Segmented
                value={form.kind}
                label={t('experts.field.kind')}
                onChange={(kind) =>
                  patch(
                    kind === 'team' && form.members.length === 0
                      ? {
                          kind,
                          members: [{ key: nextMemberKey(), id: '', name: emptyText(), role: emptyText(), prompt: '' }],
                        }
                      : { kind },
                  )
                }
                options={[
                  { id: 'single', label: t('experts.kind.single') },
                  { id: 'team', label: t('experts.kind.team') },
                ]}
              />
            }
          >
            {t('experts.editor.team')}
          </SectionTitle>
          {form.kind === 'team' ? (
            <div className="space-y-2">
              <p className="text-[11px] text-[var(--color-text-tertiary)]">{t('experts.editor.teamHint')}</p>
              {form.members.map((member, index) => (
                <div
                  key={member.key}
                  className="space-y-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-3"
                >
                  <div className="flex items-center gap-2">
                    <span className="text-[11px] font-semibold text-[var(--color-text-secondary)]">
                      {t('experts.editor.memberN', { n: index + 1 })}
                    </span>
                    <input
                      className={`${INPUT_CLASS} ml-auto w-40 font-[var(--font-mono)]`}
                      value={member.id}
                      maxLength={40}
                      placeholder={memberSlug(member.name.en) || `member-${index + 1}`}
                      aria-label={t('experts.editor.memberId')}
                      title={t('experts.editor.memberId')}
                      onChange={(e) => updateMember(member.key, { id: e.target.value.toLowerCase() })}
                    />
                    <button
                      type="button"
                      onClick={() => patch({ members: form.members.filter((entry) => entry.key !== member.key) })}
                      aria-label={t('common.remove')}
                      title={t('common.remove')}
                      className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-error)]"
                    >
                      <span className="material-symbols-outlined text-[16px]">delete</span>
                    </button>
                  </div>
                  <div className="grid gap-2 sm:grid-cols-2">
                    <input
                      className={INPUT_CLASS}
                      value={member.name[lang]}
                      maxLength={60}
                      placeholder={member.name[otherLang] || t('experts.editor.memberName')}
                      aria-label={t('experts.editor.memberName')}
                      onChange={(e) => updateMember(member.key, { name: { ...member.name, [lang]: e.target.value } })}
                    />
                    <input
                      className={INPUT_CLASS}
                      value={member.role[lang]}
                      maxLength={200}
                      placeholder={member.role[otherLang] || t('experts.editor.memberRole')}
                      aria-label={t('experts.editor.memberRole')}
                      onChange={(e) => updateMember(member.key, { role: { ...member.role, [lang]: e.target.value } })}
                    />
                  </div>
                  <textarea
                    className={`${INPUT_CLASS} min-h-[72px] font-[var(--font-mono)]`}
                    value={member.prompt}
                    placeholder={t('experts.editor.memberPrompt')}
                    aria-label={t('experts.editor.memberPrompt')}
                    onChange={(e) => updateMember(member.key, { prompt: e.target.value })}
                  />
                </div>
              ))}
              {form.members.length < MAX_MEMBERS && (
                <button
                  type="button"
                  onClick={addMember}
                  className="inline-flex items-center gap-1 rounded-md px-1.5 py-1 text-[11px] font-medium text-[var(--color-brand)] hover:bg-[var(--color-surface-hover)]"
                >
                  <span className="material-symbols-outlined text-[14px]">person_add</span>
                  {t('experts.editor.addMember')}
                </button>
              )}
            </div>
          ) : (
            <p className="text-[11px] text-[var(--color-text-tertiary)]">{t('experts.editor.singleHint')}</p>
          )}
        </div>
      </div>
    </Modal>
  )
}

function LocalizedListEditor({
  items,
  lang,
  max,
  multiline = false,
  placeholder,
  addLabel,
  onChange,
}: {
  items: LocalizedText[]
  lang: Locale
  max: number
  multiline?: boolean
  placeholder: string
  addLabel: string
  onChange: (items: LocalizedText[]) => void
}) {
  const t = useTranslation()
  const otherLang: Locale = lang === 'zh' ? 'en' : 'zh'
  return (
    <div className="space-y-1.5">
      {items.map((item, index) => {
        const update = (value: string) =>
          onChange(items.map((entry, i) => (i === index ? { ...entry, [lang]: value } : entry)))
        const hint = item[otherLang] || placeholder
        return (
          <div key={index} className="flex items-start gap-1.5">
            {multiline ? (
              <textarea
                className={`${INPUT_CLASS} min-h-[52px]`}
                value={item[lang]}
                maxLength={400}
                placeholder={hint}
                aria-label={placeholder}
                onChange={(e) => update(e.target.value)}
              />
            ) : (
              <input
                className={INPUT_CLASS}
                value={item[lang]}
                maxLength={24}
                placeholder={hint}
                aria-label={placeholder}
                onChange={(e) => update(e.target.value)}
              />
            )}
            <button
              type="button"
              onClick={() => onChange(items.filter((_, i) => i !== index))}
              aria-label={t('common.remove')}
              title={t('common.remove')}
              className="mt-1 flex h-6 w-6 flex-shrink-0 items-center justify-center rounded-md text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-error)]"
            >
              <span className="material-symbols-outlined text-[15px]">close</span>
            </button>
          </div>
        )
      })}
      {items.length < max && (
        <button
          type="button"
          onClick={() => onChange([...items, emptyText()])}
          className="inline-flex items-center gap-1 rounded-md px-1.5 py-1 text-[11px] font-medium text-[var(--color-brand)] hover:bg-[var(--color-surface-hover)]"
        >
          <span className="material-symbols-outlined text-[14px]">add</span>
          {addLabel}
        </button>
      )}
    </div>
  )
}
