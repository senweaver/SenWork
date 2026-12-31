// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, type ReactNode } from 'react'
import { useTranslation, type TranslationKey } from '../../i18n'
import { localized } from '../../api/experts'
import type { SceneId } from '../../api/scenes'
import { useUIStore } from '../../stores/uiStore'
import { useSceneStore } from '../../stores/sceneStore'
import { useExpertStore } from '../../stores/expertStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useSessionContextStore, defaultInteraction } from '../../stores/sessionContextStore'
import { useTabStore } from '../../stores/tabStore'
import { focusSession } from '../../lib/focusSession'
import { fillComposer } from '../../lib/composerBus'
import { openWorkCenter } from '../../lib/navigation'
import { symbolFor } from '../../lib/symbolIcons'
import { formatRelativeTime } from '../../lib/formatRelativeTime'
import { resolveSessionTitle } from '../../utils/sessionTitle'
import { ExpertAvatar } from '../experts/ExpertAvatar'
import { WorkComposer } from './WorkComposer'

export function HomeView({ composer }: { composer: ReactNode }) {
  const t = useTranslation()
  const locale = useSettingsStore((s) => s.locale)
  const scene = useUIStore((s) => s.scene)
  const scenes = useSceneStore((s) => s.scenes)
  const fetchScenes = useSceneStore((s) => s.fetch)
  const experts = useExpertStore((s) => s.experts)
  const fetchExperts = useExpertStore((s) => s.fetch)
  const sessions = useSessionStore((s) => s.sessions)
  const draft = useSessionContextStore((s) => s.draft)
  const setDraft = useSessionContextStore((s) => s.setDraft)

  useEffect(() => {
    void fetchScenes()
    void fetchExperts()
  }, [fetchScenes, fetchExperts])

  const homeScene: SceneId = scene === 'computer' ? 'work' : scene
  const descriptor = scenes.find((s) => s.id === homeScene)
  const selectedExpert = experts.find((e) => e.id === draft.expertId) ?? null

  const recommended = useMemo(() => {
    const matching = experts.filter((e) => e.scenes.includes(homeScene))
    return (matching.length > 0 ? matching : experts).slice(0, 8)
  }, [experts, homeScene])

  const recentSessions = useMemo(
    () =>
      [...sessions]
        .filter((s) => (s.messageCount ?? 0) > 0)
        .sort((a, b) => new Date(b.modifiedAt).getTime() - new Date(a.modifiedAt).getTime())
        .slice(0, 6),
    [sessions],
  )

  const work = homeScene === 'work'

  return (
    <div className="@container min-h-0 flex-1 overflow-y-auto">
      <div className="mx-auto w-full max-w-3xl px-4 @[560px]:px-8 pt-[7vh] [@media(max-height:640px)]:pt-6">
        <h1
          className="text-center text-3xl font-extrabold tracking-tight text-[var(--color-text-primary)] [@media(max-height:640px)]:text-2xl"
          style={{ fontFamily: 'var(--font-headline)' }}
        >
          {work ? 'SenWork' : t(`home.greeting.${homeScene}` as TranslationKey)}
        </h1>
        <p className="mx-auto mt-2 max-w-xl text-center text-sm text-[var(--color-text-secondary)]">
          {descriptor ? localized(descriptor.tagline, locale) : t('empty.subtitle')}
        </p>
      </div>

      <WorkComposer work={work} composer={composer} />

      <div className="mx-auto w-full max-w-3xl space-y-7 px-4 @[560px]:px-8 pb-12 pt-2">
        {homeScene !== 'code' && selectedExpert && (
          <section className="rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-4">
            <div className="flex items-start gap-3">
              <ExpertAvatar expert={selectedExpert} size={40} />
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2">
                  <span className="truncate text-sm font-semibold text-[var(--color-text-primary)]">
                    {localized(selectedExpert.name, locale)}
                  </span>
                  <span className="truncate text-sm text-[var(--color-text-tertiary)]">
                    {localized(selectedExpert.profession, locale)}
                  </span>
                </div>
                <p className="mt-1 text-sm leading-relaxed text-[var(--color-text-secondary)]">
                  {localized(selectedExpert.greeting, locale) || localized(selectedExpert.description, locale)}
                </p>
              </div>
              <button
                type="button"
                onClick={() => setDraft({ expertId: null, interaction: defaultInteraction(homeScene) })}
                className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
                aria-label={t('composer.expert.clear')}
                title={t('composer.expert.clear')}
              >
                <span className="material-symbols-outlined text-[16px]">close</span>
              </button>
            </div>
            {selectedExpert.quickPrompts.length > 0 && (
              <div className="mt-3 flex flex-wrap gap-1.5">
                {selectedExpert.quickPrompts.map((prompt, index) => {
                  const text = localized(prompt, locale)
                  if (!text) return null
                  return (
                    <button
                      key={index}
                      type="button"
                      onClick={() => fillComposer(text)}
                      className="rounded-full border border-[var(--color-border)] bg-[var(--color-surface)] min-h-8 px-3 py-1 text-[13px] text-[var(--color-text-secondary)] transition-colors hover:border-[var(--color-brand)] hover:text-[var(--color-text-primary)]"
                    >
                      {text}
                    </button>
                  )
                })}
              </div>
            )}
          </section>
        )}

        {!work && descriptor && descriptor.quickActions.length > 0 && (
          <section>
            <SectionHeader title={t('home.quickActions')} />
            <div className="grid grid-cols-1 gap-2.5 @[400px]:grid-cols-2 @[660px]:grid-cols-3">
              {descriptor.quickActions.map((action) => (
                <button
                  key={action.id}
                  type="button"
                  onClick={() => fillComposer(localized(action.prompt, locale))}
                  className="group flex items-center gap-2.5 rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] px-3 py-2.5 text-left transition-colors hover:border-[var(--color-brand)]/40 hover:bg-[var(--color-surface-hover)]"
                >
                  <span className="flex h-8 w-8 flex-shrink-0 items-center justify-center rounded-lg bg-[var(--color-surface-container-high)] text-[var(--color-text-secondary)] group-hover:text-[var(--color-brand)]">
                    <span className="material-symbols-outlined text-[18px]">{symbolFor(action.icon)}</span>
                  </span>
                  <span className="min-w-0 flex-1 truncate text-sm font-medium text-[var(--color-text-primary)]">
                    {localized(action.title, locale)}
                  </span>
                </button>
              ))}
            </div>
          </section>
        )}

        {homeScene === 'create' && recommended.length > 0 && (
          <section>
            <SectionHeader
              title={t('home.recommendedExperts')}
              actionLabel={t('home.viewAll')}
              onAction={() => openWorkCenter('resources')}
            />
            <div className="grid grid-cols-2 gap-2.5 @[640px]:grid-cols-4">
              {recommended.map((expert) => {
                const active = expert.id === draft.expertId
                return (
                  <button
                    key={expert.id}
                    type="button"
                    onClick={() =>
                      setDraft({
                        expertId: active ? null : expert.id,
                        interaction: active ? 'agent' : 'expert',
                      })
                    }
                    className={`flex flex-col items-start gap-2 rounded-xl border p-3 text-left transition-colors ${
                      active
                        ? 'border-[var(--color-brand)]/40 bg-[var(--color-primary-fixed)]'
                        : 'border-[var(--color-border)] bg-[var(--color-surface)] hover:bg-[var(--color-surface-hover)]'
                    }`}
                  >
                    <ExpertAvatar expert={expert} size={32} rounded="rounded-lg" />
                    <span className="w-full truncate text-sm font-semibold text-[var(--color-text-primary)]">
                      {localized(expert.name, locale)}
                    </span>
                    <span className="line-clamp-2 w-full text-[13px] leading-snug text-[var(--color-text-tertiary)]">
                      {localized(expert.profession, locale) || localized(expert.description, locale)}
                    </span>
                  </button>
                )
              })}
            </div>
          </section>
        )}

        {!work && recentSessions.length > 0 && (
          <section className="grid gap-6">
            {recentSessions.length > 0 && (
              <div>
                <SectionHeader title={t('home.recentSessions')} />
                <div className="space-y-0.5">
                  {recentSessions.map((session) => {
                    const title = resolveSessionTitle(session.title, t('sidebar.untitled'))
                    return (
                      <button
                        key={session.id}
                        type="button"
                        onClick={() => {
                          useTabStore.getState().openTab(session.id, title)
                          focusSession(session.id)
                        }}
                        className="flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left hover:bg-[var(--color-surface-hover)]"
                      >
                        <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">chat</span>
                        <span className="min-w-0 flex-1 truncate text-sm text-[var(--color-text-primary)]">{title}</span>
                        <span className="flex-shrink-0 text-xs text-[var(--color-text-tertiary)]">
                          {formatRelativeTime(session.modifiedAt, undefined, 'minute')}
                        </span>
                      </button>
                    )
                  })}
                </div>
              </div>
            )}
          </section>
        )}
      </div>
    </div>
  )
}

function SectionHeader({
  title,
  actionLabel,
  onAction,
}: {
  title: string
  actionLabel?: string
  onAction?: () => void
}) {
  return (
    <div className="mb-2.5 flex items-center justify-between">
      <h2 className="text-sm font-semibold text-[var(--color-text-primary)]">{title}</h2>
      {actionLabel && onAction && (
        <button
          type="button"
          onClick={onAction}
          className="min-h-8 text-[13px] font-medium text-[var(--color-brand)] hover:underline"
        >
          {actionLabel}
        </button>
      )}
    </div>
  )
}
