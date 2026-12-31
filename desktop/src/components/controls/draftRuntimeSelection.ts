// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { DRAFT_RUNTIME_SELECTION_KEY, useSessionRuntimeStore } from '../../stores/sessionRuntimeStore'
import type { SavedProvider } from '../../types/provider'
import type { RuntimeSelection } from '../../types/runtime'
import { enabledProviderModelIds } from '../../utils/providerModels'
import { isValidRuntimeSelection, resolveEffectiveRuntimeSelection } from '../../utils/runtimeSelection'

export function resolveDraftRuntimeSelection(
  providers: SavedProvider[],
  preferredProviderId: string | null,
  defaultModelId: string | undefined,
): RuntimeSelection | null {
  const stored = useSessionRuntimeStore.getState().selections[DRAFT_RUNTIME_SELECTION_KEY]
  if (isValidRuntimeSelection(stored, providers)) return stored
  const modelId = defaultModelId?.trim() ?? ''
  if (preferredProviderId && modelId) {
    const preferred = providers.find((provider) => provider.id === preferredProviderId)
    if (preferred && enabledProviderModelIds(preferred).includes(modelId)) {
      return { providerId: preferredProviderId, modelId }
    }
  }
  return resolveEffectiveRuntimeSelection(
    DRAFT_RUNTIME_SELECTION_KEY,
    providers,
    preferredProviderId,
    defaultModelId,
  )
}
