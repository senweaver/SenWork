// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { translate, type TranslationKey } from '../i18n'
import { useSettingsStore } from '../stores/settingsStore'
import { ApiError } from '../api/client'

const CODE_TO_KEY: Record<string, TranslationKey> = {
  busy: 'computerUse.msg.busy',
  capture_failed: 'computerUse.msg.captureFailed',
  capture_failed_repeated: 'computerUse.msg.captureFailedRepeated',
  action_failed_repeated: 'computerUse.msg.actionFailedRepeated',
  step_limit_reached: 'computerUse.msg.stepLimitReached',
  user_stopped: 'computerUse.msg.userStopped',
  task_empty: 'computerUse.msg.taskEmpty',
  task_parsed: 'computerUse.msg.taskParsed',
  task_completed: 'computerUse.msg.taskCompleted',
  decision_unavailable: 'computerUse.msg.decisionUnavailable',
  decision_unauthorized: 'computerUse.msg.decisionUnauthorized',
  decision_rejected: 'computerUse.msg.decisionRejected',
  decision_malformed: 'computerUse.msg.decisionMalformed',
  decision_effect_low: 'computerUse.msg.decisionEffectLow',
  decision_effect_repeated: 'computerUse.msg.decisionEffectRepeated',
  decision_gate_waiting: 'computerUse.msg.decisionGateWaiting',
  decision_step_skipped: 'computerUse.msg.decisionStepSkipped',
  decision_needs_user: 'computerUse.msg.decisionNeedsUser',
  decision_wait_timeout: 'computerUse.msg.decisionWaitTimeout',
  decision_target_missing: 'computerUse.msg.decisionTargetMissing',
  decision_goal_done: 'computerUse.msg.decisionGoalDone',
  decision_goal_unfinished: 'computerUse.msg.decisionGoalUnfinished',
  decision_goal_uncertain: 'computerUse.msg.decisionGoalUncertain',
  decision_goal_stuck: 'computerUse.msg.decisionGoalStuck',
  decision_finished_unverified: 'computerUse.msg.decisionFinishedUnverified',
  recording_empty: 'computerUse.msg.recordingEmpty',
  replaying_steps: 'computerUse.msg.replayingSteps',
  replay_step_failed: 'computerUse.msg.replayStepFailed',
  replay_completed: 'computerUse.msg.replayCompleted',
  smart_replaying_steps: 'computerUse.msg.smartReplayingSteps',
  smart_replay_completed: 'computerUse.msg.smartReplayCompleted',
  replay_iteration: 'computerUse.msg.replayIteration',
  replay_missing_recording: 'computerUse.msg.replayMissingRecording',
  replay_load_failed: 'computerUse.msg.replayLoadFailed',
  start_missing_params: 'computerUse.msg.startMissingParams',
  recorder_capture_stopped: 'computerUse.msg.recorderCaptureStopped',
  recorder_own_filter: 'computerUse.msg.recorderOwnFilter',
  recorder_step_limit: 'computerUse.msg.recorderStepLimit',
  recorder_stopped_count: 'computerUse.msg.recorderStoppedCount',
  recorder_activity_count: 'computerUse.msg.recorderActivityCount',
  recorder_marker_failed: 'computerUse.msg.recorderMarkerFailed',
  recorder_start_failed: 'computerUse.msg.recorderStartFailed',
  recorder_stop_failed: 'computerUse.msg.recorderStopFailed',
  no_saved_recording: 'computerUse.msg.noSavedRecording',
  skill_generate_failed: 'computerUse.msg.skillGenerateFailed',
  skill_annotating: 'computerUse.msg.skillAnnotating',
  skill_parameters: 'computerUse.msg.skillParameters',
  skill_drafting: 'computerUse.msg.skillDrafting',
  attachment_too_large: 'computerUse.msg.attachmentTooLarge',
  attachment_unsupported: 'computerUse.msg.attachmentUnsupported',
}

const NUMBER_IN_TEXT = /(\d+)/

const UNFILLED_PLACEHOLDER = /\{(count|detail)\}/

const DETAIL_CODES = new Set<string>([
  'skill_generate_failed',
  'recorder_start_failed',
  'recorder_stop_failed',
  'recorder_marker_failed',
  'replay_load_failed',
  'capture_failed',
  'replay_step_failed',
  'decision_unavailable',
  'decision_rejected',
  'decision_malformed',
])

export function computerText(key: TranslationKey): string {
  const locale = useSettingsStore.getState().locale
  return translate(locale, key)
}

export function localizeComputerMessage(
  code: string | null | undefined,
  message: string | null | undefined,
  detail?: string | null,
): string | null {
  if (!code) return message ?? null
  const key = CODE_TO_KEY[code]
  if (!key) return message ?? null
  const locale = useSettingsStore.getState().locale
  const params: Record<string, string | number> = {}
  const match = message ? message.match(NUMBER_IN_TEXT) : null
  if (match) params.count = Number(match[1])
  const trimmedDetail = detail?.trim()
  if (trimmedDetail) params.detail = trimmedDetail
  const localized = translate(locale, key, params)
  if (localized === key || UNFILLED_PLACEHOLDER.test(localized)) return message ?? null
  if (message && DETAIL_CODES.has(code) && message !== localized) {
    return `${localized} (${message})`
  }
  return localized
}

export function computerErrorText(err: unknown, fallback: TranslationKey): string {
  if (err instanceof ApiError && err.body && typeof err.body === 'object') {
    const body = err.body as Record<string, unknown>
    const code = typeof body.code === 'string' ? body.code : null
    const message = typeof body.error === 'string' ? body.error : err.message
    const localized = localizeComputerMessage(code, message)
    if (localized) return localized
  }
  if (err instanceof Error && err.message) return err.message
  return computerText(fallback)
}
