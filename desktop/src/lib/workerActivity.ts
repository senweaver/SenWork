// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { TranslationKey } from '../i18n'
import type { WorkerSnapshot } from '../types/chat'

type Translate = (key: TranslationKey, params?: Record<string, string | number>) => string

const ACTION_KEYS: Record<string, TranslationKey> = {
  tool: 'chat.workers.action.tool',
  thinking: 'chat.workers.action.thinking',
  writing: 'chat.workers.action.writing',
  awaiting_approval: 'chat.workers.action.awaitingApproval',
  compressing: 'chat.workers.action.compressing',
  preparing: 'chat.workers.action.preparing',
  waiting_model: 'chat.workers.action.waitingModel',
  completed: 'chat.workers.action.completed',
  failed: 'chat.workers.action.failed',
  stopped: 'chat.workers.action.stopped',
}

export function workerActionLabel(action: string | null | undefined, t: Translate): string {
  if (!action) return ''
  const key = ACTION_KEYS[action]
  return key ? t(key) : action
}

const MAX_DETAIL_CHARS = 160
const DETAIL_SCAN_UNITS = 1024

function compactDetail(detail: string | null | undefined): string {
  if (!detail) return ''
  const flat = detail.slice(0, DETAIL_SCAN_UNITS).replace(/\s+/g, ' ').trim()
  const chars = Array.from(flat)
  if (chars.length <= MAX_DETAIL_CHARS && detail.length <= DETAIL_SCAN_UNITS) return flat
  return `${chars.slice(0, MAX_DETAIL_CHARS).join('').trimEnd()}…`
}

const USER_CANCEL_REASON = /^(worker )?cancelled( by user)?$/i
const OUTCOME_ACTIONS = new Set(['completed', 'failed', 'stopped'])

export function workerActivityText(
  worker: Pick<WorkerSnapshot, 'lastAction' | 'lastDetail'>,
  t: Translate,
): string {
  const detail = compactDetail(worker.lastDetail)
  if (worker.lastAction && OUTCOME_ACTIONS.has(worker.lastAction)) {
    return USER_CANCEL_REASON.test(detail) ? '' : detail
  }
  return [workerActionLabel(worker.lastAction, t), detail].filter(Boolean).join(' · ')
}
