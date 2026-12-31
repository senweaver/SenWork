// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { lazy, Suspense } from 'react'
import { pageFromTabId, useTabStore, type PageId } from '../../stores/tabStore'
import { ActiveSession } from '../../pages/ActiveSession'
import { Automations } from '../../pages/Automations'
import { WorkerSession } from '../../pages/WorkerSession'
import { PluginPageView } from '../plugins/PluginPageView'
import { pluginPageFromTabId } from '../../stores/tabStore'
import { usePluginClientStore } from '../../stores/pluginClientStore'

const ProjectsPage = lazy(() =>
  import('../../pages/ProjectsPage').then((m) => ({ default: m.ProjectsPage })),
)
const ExpertsPage = lazy(() =>
  import('../../pages/ExpertsPage').then((m) => ({ default: m.ExpertsPage })),
)
const SkillsPage = lazy(() =>
  import('../../pages/SkillsPage').then((m) => ({ default: m.SkillsPage })),
)
const LibraryPage = lazy(() =>
  import('../../pages/LibraryPage').then((m) => ({ default: m.LibraryPage })),
)
const StudioPage = lazy(() =>
  import('../../pages/StudioPage').then((m) => ({ default: m.StudioPage })),
)
const DiscoverPage = lazy(() =>
  import('../../pages/DiscoverPage').then((m) => ({ default: m.DiscoverPage })),
)

const WorkCenter = lazy(() => import('../../pages/WorkCenter'))
const PluginsPage = lazy(() => import('../../pages/PluginsPage').then((module) => ({ default: module.PluginsPage })))

function PageView({ page }: { page: PageId }) {
  switch (page) {
    case 'assistants':
    case 'resources':
      return <WorkCenter key={page} page={page} />
    case 'discover':
      return <DiscoverPage />
    case 'plugins':
      return <PluginsPage />
    case 'projects':
      return <ProjectsPage />
    case 'experts':
      return <ExpertsPage />
    case 'skills':
      return <SkillsPage />
    case 'knowledge':
    case 'library':
      return <LibraryPage key={page} initialPage={page} />
    case 'studio':
      return <StudioPage />
  }
}

export function ContentRouter() {
  const activeTabId = useTabStore((s) => s.activeTabId)
  const activeTabType = useTabStore((s) => s.tabs.find((t) => t.sessionId === s.activeTabId)?.type)
  const activePluginPanel = usePluginClientStore((state) => state.activePanel)
  const PluginPageComponent = usePluginClientStore((state) => activePluginPanel ? state.pages[activePluginPanel] : undefined)

  if (activeTabId && activeTabType === 'scheduled') {
    return <Automations />
  }

  if (activeTabId && activeTabType === 'worker') {
    return <WorkerSession workerId={activeTabId} />
  }

  if (PluginPageComponent) return <div className="min-h-0 flex-1 overflow-auto"><PluginPageComponent /></div>

  const pluginPage = activeTabType === 'plugin-page' ? pluginPageFromTabId(activeTabId) : null
  if (pluginPage) return <PluginPageView key={activeTabId} identity={pluginPage} />

  const page = activeTabType === 'page' ? pageFromTabId(activeTabId) : null
  if (page) {
    return (
      <Suspense
        fallback={
          <div className="flex flex-1 items-center justify-center">
            <div className="h-5 w-5 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
          </div>
        }
      >
        <PageView page={page} />
      </Suspense>
    )
  }

  return <ActiveSession welcome={!activeTabId || !activeTabType} />
}
