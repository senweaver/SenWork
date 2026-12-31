// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import type { ComputerStatus } from './computerUseStore'
import type { MinimalComputerProgress, MinimalDecisionBrief } from '../lib/minimalMode'

type MinimalComputerStore = {
  status: ComputerStatus
  statusCode: string | null
  statusMessage: string | null
  error: string | null
  lastThought: string | null
  lastAction: string | null
  lastActionType: string | null
  lastDecision: MinimalDecisionBrief | null
  stepCount: number
  pendingSteer: string | null
  lastUserUpdate: string | null
  applyProgress: (progress: MinimalComputerProgress) => void
  reset: () => void
}

const initial = {
  status: 'idle' as ComputerStatus,
  statusCode: null,
  statusMessage: null,
  error: null,
  lastThought: null,
  lastAction: null,
  lastActionType: null,
  lastDecision: null,
  stepCount: 0,
  pendingSteer: null,
  lastUserUpdate: null,
}

export const useMinimalComputerStore = create<MinimalComputerStore>((set) => ({
  ...initial,
  applyProgress: (progress) =>
    set({
      status: progress.status,
      statusCode: progress.statusCode ?? null,
      statusMessage: progress.statusMessage,
      error: progress.error,
      lastThought: progress.lastThought,
      lastAction: progress.lastAction,
      lastActionType: progress.lastActionType ?? null,
      lastDecision: progress.lastDecision ?? null,
      stepCount: progress.stepCount,
      pendingSteer: progress.pendingSteer ?? null,
      lastUserUpdate: progress.lastUserUpdate ?? null,
    }),
  reset: () => set({ ...initial }),
}))

export function isComputerBusy(status: ComputerStatus): boolean {
  return status === 'running' || status === 'thinking' || status === 'connecting'
}
