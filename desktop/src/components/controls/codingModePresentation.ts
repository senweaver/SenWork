// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { CodingModeId } from '../../types/codingMode'
import type { PermissionMode } from '../../types/settings'

export const CODING_MODE_GLYPH: Record<CodingModeId, string> = {
  auto: 'auto_awesome',
  vibe: 'bolt',
  agent: 'robot_2',
  spec: 'description',
  plan: 'architecture',
  ask: 'help',
  tdd: 'science',
  debug: 'bug_report',
  architect: 'design_services',
  pair: 'group',
  context: 'data_object',
  mvai: 'hub',
  harness: 'precision_manufacturing',
  curator: 'auto_stories',
  quick: 'speed',
}

const FALLBACK_READONLY_MODES = new Set<CodingModeId>(['plan', 'ask', 'quick'])

const FALLBACK_AUTONOMOUS_MODES = new Set<CodingModeId>(['agent', 'harness'])

export type CodingModeTraits = {
  isAutonomous: boolean
  isReadOnly: boolean
}

export function resolveCodingModeTraits(
  id: CodingModeId,
  permissionMode: PermissionMode | undefined,
): CodingModeTraits {
  if (permissionMode !== undefined) {
    return {
      isAutonomous: permissionMode === 'bypassPermissions' || permissionMode === 'dontAsk',
      isReadOnly: permissionMode === 'plan',
    }
  }
  return {
    isAutonomous: FALLBACK_AUTONOMOUS_MODES.has(id),
    isReadOnly: FALLBACK_READONLY_MODES.has(id),
  }
}
