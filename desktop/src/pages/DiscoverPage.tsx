import { useMemo, useState } from 'react'
import { useTranslation, type TranslationKey } from '../i18n'
import { openPage } from '../lib/navigation'
import { SCHEDULED_TAB_ID, useTabStore } from '../stores/tabStore'
import { useUIStore } from '../stores/uiStore'
import { Button } from '../components/shared/Button'
import {
  EmptyState,
  PageHeader,
  SearchInput,
  Segmented,
} from '../components/shared/PageChrome'
import { BundleManager } from '../components/plugins/BundleManager'
import { McpSettings } from './McpSettings'
import { SkillsPage } from './SkillsPage'
import styles from './WorkspacePage.module.css'

type DiscoverTab = 'apps' | 'market' | 'installed' | 'published'
type MarketKind = 'skills' | 'connectors'
type AppGroup = 'work' | 'capability'

type AppEntry = {
  id: string
  icon: string
  title: TranslationKey
  description: TranslationKey
  group: AppGroup
  action: () => void
}

export function DiscoverPage() {
  const t = useTranslation()
  const [tab, setTab] = useState<DiscoverTab>('apps')
  const [market, setMarket] = useState<MarketKind>('skills')
  const [query, setQuery] = useState('')

  const apps = useMemo<AppEntry[]>(
    () => [
      {
        id: 'projects',
        icon: 'folder_special',
        title: 'discover.app.projects.title',
        description: 'discover.app.projects.desc',
        group: 'work',
        action: () => openPage('projects'),
      },
      {
        id: 'knowledge',
        icon: 'menu_book',
        title: 'discover.app.knowledge.title',
        description: 'discover.app.knowledge.desc',
        group: 'work',
        action: () => openPage('knowledge'),
      },
      {
        id: 'library',
        icon: 'folder_open',
        title: 'discover.app.library.title',
        description: 'discover.app.library.desc',
        group: 'work',
        action: () => openPage('library'),
      },
      {
        id: 'studio',
        icon: 'palette',
        title: 'discover.app.studio.title',
        description: 'discover.app.studio.desc',
        group: 'work',
        action: () => openPage('studio'),
      },
      {
        id: 'scheduled',
        icon: 'schedule',
        title: 'discover.app.scheduled.title',
        description: 'discover.app.scheduled.desc',
        group: 'work',
        action: () =>
          useTabStore
            .getState()
            .openTab(SCHEDULED_TAB_ID, t('sidebar.scheduled'), 'scheduled'),
      },
      {
        id: 'assistants',
        icon: 'support_agent',
        title: 'discover.app.assistants.title',
        description: 'discover.app.assistants.desc',
        group: 'capability',
        action: () => openPage('assistants'),
      },
      {
        id: 'experts',
        icon: 'psychology',
        title: 'discover.app.experts.title',
        description: 'discover.app.experts.desc',
        group: 'capability',
        action: () => openPage('experts'),
      },
      {
        id: 'skills',
        icon: 'auto_awesome',
        title: 'discover.app.skills.title',
        description: 'discover.app.skills.desc',
        group: 'capability',
        action: () => openPage('skills'),
      },
      {
        id: 'connectors',
        icon: 'hub',
        title: 'discover.app.connectors.title',
        description: 'discover.app.connectors.desc',
        group: 'capability',
        action: () => openPage('resources', 'connectors'),
      },
      {
        id: 'computer',
        icon: 'desktop_windows',
        title: 'discover.app.computer.title',
        description: 'discover.app.computer.desc',
        group: 'capability',
        action: () => useUIStore.getState().setScene('computer'),
      },
    ],
    [t],
  )

  const filteredApps = useMemo(() => {
    const needle = query.trim().toLowerCase()
    if (!needle) return apps
    return apps.filter((entry) => {
      const title = t(entry.title).toLowerCase()
      const description = t(entry.description).toLowerCase()
      return title.includes(needle) || description.includes(needle) || entry.id.includes(needle)
    })
  }, [apps, query, t])

  const groups = useMemo(
    () =>
      (['work', 'capability'] as AppGroup[]).map((group) => ({
        group,
        items: filteredApps.filter((entry) => entry.group === group),
      })),
    [filteredApps],
  )

  const tabs: Array<{ id: DiscoverTab; icon: string; label: string }> = [
    { id: 'apps', icon: 'apps', label: t('discover.tab.apps') },
    { id: 'market', icon: 'storefront', label: t('discover.tab.market') },
    { id: 'installed', icon: 'inventory_2', label: t('discover.tab.installed') },
    { id: 'published', icon: 'outbox', label: t('discover.tab.published') },
  ]

  return (
    <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-hidden`}>
      <PageHeader
        icon="explore"
        title={t('discover.title')}
        subtitle={t('discover.subtitle')}
        actions={
          tab === 'apps' ? (
            <SearchInput
              value={query}
              onChange={setQuery}
              placeholder={t('discover.apps.search')}
              className="w-64"
            />
          ) : undefined
        }
      />
      <nav
        aria-label={t('discover.title')}
        className="flex shrink-0 items-center gap-1 overflow-x-auto border-y border-[var(--color-border)] px-6 py-2"
      >
        {tabs.map((entry) => {
          const active = tab === entry.id
          return (
            <button
              key={entry.id}
              type="button"
              aria-current={active ? 'page' : undefined}
              onClick={() => {
                setTab(entry.id)
                if (entry.id !== 'apps') setQuery('')
              }}
              className={`flex shrink-0 items-center gap-1.5 rounded-lg px-3 py-2 text-[13px] ${
                active
                  ? 'bg-[var(--color-primary-fixed)] font-medium text-[var(--color-brand)]'
                  : 'text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
              }`}
            >
              <span className="material-symbols-outlined text-[17px]">{entry.icon}</span>
              {entry.label}
            </button>
          )
        })}
      </nav>
      {tab === 'apps' ? (
        <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-8 pt-4">
          <div className="mx-auto max-w-5xl space-y-6">
            {filteredApps.length === 0 ? (
              <EmptyState
                icon="search_off"
                title={t('discover.apps.empty')}
                hint={t('discover.apps.emptyHint')}
                action={
                  <Button variant="secondary" size="sm" onClick={() => setQuery('')}>
                    {t('discover.apps.clearSearch')}
                  </Button>
                }
              />
            ) : (
              groups.map(({ group, items }) =>
                items.length === 0 ? null : (
                  <section key={group} className="space-y-3">
                    <div>
                      <h2 className="text-[13px] font-semibold text-[var(--color-text-primary)]">
                        {t(group === 'work' ? 'discover.apps.groupWork' : 'discover.apps.groupCapability')}
                      </h2>
                      <p className="mt-0.5 text-xs text-[var(--color-text-tertiary)]">
                        {t(group === 'work' ? 'discover.apps.groupWorkHint' : 'discover.apps.groupCapabilityHint')}
                      </p>
                    </div>
                    <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,240px),1fr))] gap-3">
                      {items.map((entry) => (
                        <button
                          key={entry.id}
                          type="button"
                          onClick={entry.action}
                          className="group flex min-h-[116px] flex-col rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4 text-left transition-colors hover:border-[var(--color-border-focus)] hover:bg-[var(--color-surface-hover)]"
                        >
                          <div className="flex items-start gap-3">
                            <span className="flex h-9 w-9 flex-shrink-0 items-center justify-center rounded-lg bg-[var(--color-primary-fixed)] text-[var(--color-brand)]">
                              <span className="material-symbols-outlined text-[20px]">{entry.icon}</span>
                            </span>
                            <div className="min-w-0 flex-1">
                              <div className="flex items-center gap-1.5">
                                <h3 className="min-w-0 flex-1 truncate text-sm font-semibold text-[var(--color-text-primary)]">
                                  {t(entry.title)}
                                </h3>
                                <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)] opacity-0 transition-opacity group-hover:opacity-100">
                                  arrow_forward
                                </span>
                              </div>
                              <p className="mt-1 line-clamp-3 text-xs leading-5 text-[var(--color-text-secondary)]">
                                {t(entry.description)}
                              </p>
                            </div>
                          </div>
                        </button>
                      ))}
                    </div>
                  </section>
                ),
              )
            )}
          </div>
        </div>
      ) : tab === 'market' ? (
        <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
          <div className="flex flex-wrap items-center gap-3 px-6 py-3">
            <Segmented
              value={market}
              label={t('discover.market.label')}
              onChange={setMarket}
              options={[
                { id: 'skills', label: t('discover.market.skills'), icon: 'auto_awesome' },
                { id: 'connectors', label: t('discover.market.connectors'), icon: 'hub' },
              ]}
            />
            <span className="min-w-0 flex-1 truncate text-[11px] text-[var(--color-text-tertiary)]">
              {market === 'skills' ? t('discover.market.skillsHint') : t('discover.market.connectorsHint')}
            </span>
            <Button
              variant="ghost"
              size="sm"
              icon={<span className="material-symbols-outlined text-[15px]">open_in_new</span>}
              onClick={() => openPage(market === 'skills' ? 'skills' : 'resources', market === 'skills' ? undefined : 'connectors')}
            >
              {market === 'skills' ? t('discover.market.openSkills') : t('discover.market.openConnectors')}
            </Button>
          </div>
          <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
            {market === 'skills' ? (
              <SkillsPage key="discover-skills" embedded />
            ) : (
              <McpSettings key="discover-connectors" mode="market" />
            )}
          </div>
        </div>
      ) : (
        <BundleManager key={tab} published={tab === 'published'} />
      )}
    </div>
  )
}
