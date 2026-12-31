// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { TranslationKey } from '../i18n'
import type { ParsedTaskAction, TaskTargetSpec } from '../api/computer'

export function decisionKindKey(kind: string): TranslationKey {
  switch (kind) {
    case 'gate':
      return 'computerUse.decision.kindGate'
    case 'next':
      return 'computerUse.decision.kindNext'
    case 'recover':
      return 'computerUse.decision.kindRecover'
    case 'present':
      return 'computerUse.decision.kindPresent'
    case 'window':
      return 'computerUse.decision.kindWindow'
    default:
      return 'computerUse.decision.kindTarget'
  }
}

export function candidateSourceKey(source: string): TranslationKey {
  switch (source) {
    case 'text':
      return 'computerUse.decision.sourceText'
    case 'template':
      return 'computerUse.decision.sourceTemplate'
    case 'recorded_point':
      return 'computerUse.decision.sourceRecordedPoint'
    default:
      return 'computerUse.decision.sourceAccessibility'
  }
}

export function parsedKindKey(kind: ParsedTaskAction['kind']): TranslationKey {
  switch (kind) {
    case 'launch':
      return 'computerUse.parse.launch'
    case 'open_url':
      return 'computerUse.parse.openUrl'
    case 'switch_window':
      return 'computerUse.parse.switchWindow'
    case 'click':
      return 'computerUse.parse.click'
    case 'double_click':
      return 'computerUse.parse.doubleClick'
    case 'right_click':
      return 'computerUse.parse.rightClick'
    case 'type':
      return 'computerUse.parse.type'
    case 'key':
      return 'computerUse.parse.key'
    case 'scroll':
      return 'computerUse.parse.scroll'
    case 'drag':
      return 'computerUse.parse.drag'
    case 'wait':
      return 'computerUse.parse.wait'
    case 'wait_for':
      return 'computerUse.parse.waitFor'
    case 'goal':
      return 'computerUse.parse.goal'
  }
}

function targetText(target?: TaskTargetSpec): string {
  return target ? [target.role, target.text ? `"${target.text}"` : ''].filter(Boolean).join(' ') : ''
}

export function parsedDetail(action: ParsedTaskAction): string {
  switch (action.kind) {
    case 'launch':
      return action.app
    case 'open_url':
      return action.url
    case 'switch_window':
      return action.target
    case 'click':
    case 'double_click':
    case 'right_click':
      return targetText(action.target)
    case 'type':
      return [`"${action.text}"`, action.target ? `→ ${targetText(action.target)}` : '']
        .filter(Boolean)
        .join(' ')
    case 'key':
      return action.combo
    case 'scroll':
      return [`${action.direction} ×${action.amount}`, targetText(action.target)]
        .filter(Boolean)
        .join(' ')
    case 'drag':
      return `${targetText(action.from)} → ${targetText(action.to)}`
    case 'wait':
      return `${action.ms}ms`
    case 'wait_for':
      return targetText(action.target)
    case 'goal':
      return action.text
  }
}

export function actionTypeKey(actionType: string): TranslationKey | null {
  switch (actionType) {
    case 'click':
      return 'computerUse.parse.click'
    case 'double_click':
      return 'computerUse.parse.doubleClick'
    case 'right_click':
      return 'computerUse.parse.rightClick'
    case 'move_mouse':
      return 'computerUse.action.moveMouse'
    case 'type':
      return 'computerUse.parse.type'
    case 'key_press':
      return 'computerUse.parse.key'
    case 'scroll':
      return 'computerUse.parse.scroll'
    case 'drag':
      return 'computerUse.parse.drag'
    case 'wait':
      return 'computerUse.parse.wait'
    case 'switch_window':
      return 'computerUse.parse.switchWindow'
    default:
      return null
  }
}

export function percentText(value: number | null | undefined): string | null {
  return typeof value === 'number' && Number.isFinite(value) ? `${Math.round(value * 100)}%` : null
}
