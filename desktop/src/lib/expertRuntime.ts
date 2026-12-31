// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { ExpertSummary } from '../api/experts'
import { useExpertStore } from '../stores/expertStore'
import { useProviderStore } from '../stores/providerStore'
import { useSessionContextStore } from '../stores/sessionContextStore'
import { useTabStore } from '../stores/tabStore'
import { useUIStore } from '../stores/uiStore'
import type { RuntimeSelection } from '../types/runtime'
import { enabledProviderModelIds } from '../utils/providerModels'
import { persistRuntimeSelection } from '../utils/runtimeSelection'
import { fillComposer } from './composerBus'

function runtimeSelectionFor(model: string): RuntimeSelection | null {
  const { providers, activeId } = useProviderStore.getState()
  const ordered = activeId
    ? [...providers.filter((p) => p.id === activeId), ...providers.filter((p) => p.id !== activeId)]
    : providers
  const provider = ordered.find((p) => enabledProviderModelIds(p).includes(model))
  return provider ? { providerId: provider.id, modelId: model } : null
}

export async function applyExpertModel(sessionId: string | null, expertId: string): Promise<void> {
  const experts = useExpertStore.getState()
  if (!experts.loaded) await experts.fetch()
  const model = useExpertStore.getState().byId(expertId)?.model?.trim()
  if (!model) return
  const providerState = useProviderStore.getState()
  if (providerState.providers.length === 0 && !providerState.isLoading) {
    await providerState.fetchProviders()
  }
  const selection = runtimeSelectionFor(model)
  if (!selection) return
  persistRuntimeSelection(sessionId, selection)
  if (sessionId) {
    const { syncRuntimeSelectionToBackend } = await import('../utils/runtimeSync')
    await syncRuntimeSelectionToBackend(selection, sessionId, false)
  }
}

export function startWithExpert(expert: ExpertSummary, prompt?: string): void {
  const ui = useUIStore.getState()
  if (ui.scene !== 'work') ui.setScene('work')
  useSessionContextStore
    .getState()
    .setDraft({ expertId: expert.id, interaction: 'expert' })
  useTabStore.getState().showHome()
  const text = prompt?.trim()
  if (text) fillComposer(text)
}
