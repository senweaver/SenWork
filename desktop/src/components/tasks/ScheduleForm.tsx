// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { ReactNode } from 'react'
import { useTranslation } from '../../i18n'
import {
  describeCron,
  isValidCron,
  parseCron,
  type FrequencyKey,
} from '../../lib/cronDescribe'
import type { CronTask, TaskTriggerType } from '../../types/task'
import { DayOfWeekPicker } from './DayOfWeekPicker'

export type IntervalUnit = 'minutes' | 'hours' | 'days'

export type ScheduleDraft = {
  triggerType: TaskTriggerType
  frequency: FrequencyKey
  time: string
  minuteInterval: number
  hourInterval: number
  minuteOffset: number
  selectedDays: number[]
  monthDay: number
  customCron: string
  everyValue: number
  everyUnit: IntervalUnit
  runAt: string
  afterIdleMinutes: number
  requireIdleEnabled: boolean
  requireIdleMinutes: number
}

const MINUTE_INTERVALS = [5, 10, 15, 20, 30]
const HOUR_INTERVALS = [1, 2, 3, 4, 6, 8, 12]
const MINUTE_OFFSETS = [0, 15, 30, 45]
const SELECT_CLASS =
  'w-full h-9 px-3 pr-8 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] text-xs text-[var(--color-text-primary)] outline-none focus:border-[var(--color-border-focus)] appearance-none cursor-pointer'
const FIELD_CLASS =
  'h-9 px-3 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] text-xs text-[var(--color-text-primary)] outline-none focus:border-[var(--color-border-focus)]'

export function localDateTimeValue(date: Date): string {
  const pad = (value: number) => String(value).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`
}

function defaultRunAt(): string {
  return localDateTimeValue(new Date(Date.now() + 10 * 60 * 1000))
}

export function createDefaultScheduleDraft(): ScheduleDraft {
  return {
    triggerType: 'cron',
    frequency: 'daily',
    time: '09:00',
    minuteInterval: 15,
    hourInterval: 1,
    minuteOffset: 0,
    selectedDays: [1],
    monthDay: 1,
    customCron: '0 9 * * *',
    everyValue: 1,
    everyUnit: 'hours',
    runAt: defaultRunAt(),
    afterIdleMinutes: 30,
    requireIdleEnabled: false,
    requireIdleMinutes: 10,
  }
}

function intervalFromMs(everyMs: number): { everyValue: number; everyUnit: IntervalUnit } {
  const ms = Math.max(1, everyMs)
  if (ms % 86_400_000 === 0) return { everyValue: ms / 86_400_000, everyUnit: 'days' }
  if (ms % 3_600_000 === 0) return { everyValue: ms / 3_600_000, everyUnit: 'hours' }
  return { everyValue: Math.max(1, Math.round(ms / 60_000)), everyUnit: 'minutes' }
}

export function scheduleDraftFromTask(task?: CronTask): ScheduleDraft {
  const base = createDefaultScheduleDraft()
  if (!task) return base
  const triggerType: TaskTriggerType = task.triggerType ?? 'cron'
  const parsed = parseCron(task.cron || '0 9 * * *')
  const interval = task.everyMs ? intervalFromMs(task.everyMs) : null
  return {
    ...base,
    triggerType,
    frequency: parsed.frequency,
    time: parsed.time,
    minuteInterval: parsed.minuteInterval,
    hourInterval: parsed.hourInterval,
    minuteOffset: parsed.minuteOffset,
    selectedDays: parsed.selectedDays,
    monthDay: parsed.monthDay,
    customCron: parsed.customCron || task.cron || base.customCron,
    everyValue: interval?.everyValue ?? base.everyValue,
    everyUnit: interval?.everyUnit ?? base.everyUnit,
    runAt: task.runAt ? localDateTimeValue(new Date(task.runAt)) : base.runAt,
    afterIdleMinutes: task.afterIdleMs
      ? Math.max(1, Math.round(task.afterIdleMs / 60_000))
      : base.afterIdleMinutes,
    requireIdleEnabled: !!task.requireIdleMs && task.requireIdleMs > 0,
    requireIdleMinutes: task.requireIdleMs
      ? Math.max(1, Math.round(task.requireIdleMs / 60_000))
      : base.requireIdleMinutes,
  }
}

export function buildCronFromDraft(draft: ScheduleDraft): string {
  const [hours, minutes] = draft.time.split(':').map(Number)
  switch (draft.frequency) {
    case 'everyNMinutes':
      return `*/${draft.minuteInterval} * * * *`
    case 'everyNHours':
      return `${draft.minuteOffset} */${draft.hourInterval} * * *`
    case 'daily':
      return `${minutes} ${hours} * * *`
    case 'weekdays':
      return `${minutes} ${hours} * * 1-5`
    case 'specificDays':
      return `${minutes} ${hours} * * ${[...draft.selectedDays].sort((a, b) => a - b).join(',')}`
    case 'monthly':
      return `${minutes} ${hours} ${draft.monthDay} * *`
    default:
      return draft.customCron.trim()
  }
}

export function scheduleDraftError(draft: ScheduleDraft): string | null {
  if (draft.triggerType === 'cron') {
    if (draft.frequency === 'customCron' && !isValidCron(draft.customCron)) return 'invalidCron'
    if (draft.frequency === 'specificDays' && draft.selectedDays.length === 0) return 'invalidDays'
  }
  if (draft.triggerType === 'interval' && (!Number.isFinite(draft.everyValue) || draft.everyValue <= 0)) {
    return 'invalidInterval'
  }
  if (draft.triggerType === 'idle' && (!Number.isFinite(draft.afterIdleMinutes) || draft.afterIdleMinutes <= 0)) {
    return 'invalidIdle'
  }
  if (draft.triggerType === 'once') {
    const date = new Date(draft.runAt)
    if (Number.isNaN(date.getTime()) || date.getTime() <= Date.now()) return 'invalidRunAt'
  }
  return null
}

export function buildTriggerPayload(draft: ScheduleDraft): {
  triggerType: TaskTriggerType
  cron?: string
  everyMs?: number
  runAt?: string
  afterIdleMs?: number
  requireIdleMs?: number
} {
  if (draft.triggerType === 'interval') {
    const unitMs = draft.everyUnit === 'days' ? 86_400_000 : draft.everyUnit === 'hours' ? 3_600_000 : 60_000
    return {
      triggerType: 'interval',
      everyMs: Math.max(1, Math.round(draft.everyValue * unitMs)),
    }
  }
  if (draft.triggerType === 'once') {
    return {
      triggerType: 'once',
      runAt: new Date(draft.runAt).toISOString(),
    }
  }
  if (draft.triggerType === 'idle') {
    return {
      triggerType: 'idle',
      afterIdleMs: Math.max(1, Math.round(draft.afterIdleMinutes)) * 60_000,
    }
  }
  if (draft.triggerType === 'session_end') {
    return { triggerType: 'session_end' }
  }
  return {
    triggerType: 'cron',
    cron: buildCronFromDraft(draft),
    requireIdleMs:
      draft.requireIdleEnabled && draft.requireIdleMinutes > 0
        ? Math.max(1, Math.round(draft.requireIdleMinutes)) * 60_000
        : undefined,
  }
}

function Field({ label, hint, children }: { label?: string; hint?: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5">
      {label && (
        <label className="text-xs font-medium text-[var(--color-text-primary)]">{label}</label>
      )}
      {children}
      {hint && <span className="text-xs text-[var(--color-text-tertiary)]">{hint}</span>}
    </div>
  )
}

function NativeSelect({
  className = '',
  value,
  onChange,
  children,
}: {
  className?: string
  value: string | number
  onChange: (value: string) => void
  children: ReactNode
}) {
  return (
    <div className={`relative ${className}`}>
      <select
        value={value}
        onChange={(event) => onChange(event.target.value)}
        className={SELECT_CLASS}
      >
        {children}
      </select>
      <span className="pointer-events-none absolute right-2.5 top-1/2 -translate-y-1/2 material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">
        expand_more
      </span>
    </div>
  )
}

type ScheduleFormProps = {
  draft: ScheduleDraft
  onChange: (next: ScheduleDraft) => void
  showRequireIdle?: boolean
}

export function ScheduleForm({ draft, onChange, showRequireIdle = true }: ScheduleFormProps) {
  const t = useTranslation()
  const patch = (partial: Partial<ScheduleDraft>) => onChange({ ...draft, ...partial })

  const frequencyOptions: Array<{ value: FrequencyKey; label: string }> = [
    { value: 'daily', label: t('newTask.daily') },
    { value: 'weekdays', label: t('newTask.weekdays') },
    { value: 'specificDays', label: t('newTask.specificDays') },
    { value: 'monthly', label: t('newTask.monthly') },
    { value: 'everyNMinutes', label: t('newTask.everyNMinutes') },
    { value: 'everyNHours', label: t('newTask.everyNHours') },
    { value: 'customCron', label: t('newTask.customCron') },
  ]
  const triggerOptions: Array<{ value: TaskTriggerType; label: string; icon: string }> = [
    { value: 'cron', label: t('tasks.schedule.trigger.cron'), icon: 'calendar_month' },
    { value: 'interval', label: t('tasks.schedule.trigger.interval'), icon: 'timer' },
    { value: 'once', label: t('tasks.schedule.trigger.once'), icon: 'event' },
    { value: 'idle', label: t('tasks.schedule.trigger.idle'), icon: 'hourglass_empty' },
    { value: 'session_end', label: t('tasks.schedule.trigger.sessionEnd'), icon: 'bedtime' },
  ]
  const showTime = ['daily', 'weekdays', 'specificDays', 'monthly'].includes(draft.frequency)
  const cronValue = buildCronFromDraft(draft)
  const error = scheduleDraftError(draft)

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-2">
        {triggerOptions.map((opt) => (
          <button
            key={opt.value}
            type="button"
            onClick={() => patch({ triggerType: opt.value })}
            className={`inline-flex h-8 items-center gap-1.5 rounded-lg border px-3 text-xs font-medium transition-colors ${
              draft.triggerType === opt.value
                ? 'border-[var(--color-brand)] bg-[var(--color-brand)] text-[var(--color-on-primary)]'
                : 'border-[var(--color-border)] bg-[var(--color-surface)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
            }`}
          >
            <span className="material-symbols-outlined text-[14px]">{opt.icon}</span>
            {opt.label}
          </button>
        ))}
      </div>

      {draft.triggerType === 'cron' && (
        <div className="flex flex-col gap-3">
          <div className="grid gap-3 sm:grid-cols-[minmax(0,1fr)_180px]">
            <Field label={t('tasks.schedule.repeat')}>
              <NativeSelect
                value={draft.frequency}
                onChange={(value) => patch({ frequency: value as FrequencyKey })}
              >
                {frequencyOptions.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </NativeSelect>
            </Field>
            {showTime && (
              <Field label={t('tasks.schedule.time')}>
                <input
                  type="time"
                  value={draft.time}
                  onChange={(event) => patch({ time: event.target.value || '09:00' })}
                  className={`${FIELD_CLASS} w-full`}
                />
              </Field>
            )}
          </div>

          {draft.frequency === 'everyNMinutes' && (
            <Field label={t('tasks.schedule.intervalMinutes')}>
              <NativeSelect
                className="max-w-[220px]"
                value={draft.minuteInterval}
                onChange={(value) => patch({ minuteInterval: Number(value) })}
              >
                {MINUTE_INTERVALS.map((n) => (
                  <option key={n} value={n}>
                    {t('newTask.intervalMinutes', { n })}
                  </option>
                ))}
              </NativeSelect>
            </Field>
          )}

          {draft.frequency === 'everyNHours' && (
            <div className="grid gap-3 sm:grid-cols-2">
              <Field label={t('tasks.schedule.intervalHours')}>
                <NativeSelect
                  value={draft.hourInterval}
                  onChange={(value) => patch({ hourInterval: Number(value) })}
                >
                  {HOUR_INTERVALS.map((n) => (
                    <option key={n} value={n}>
                      {t('newTask.intervalHours', { n })}
                    </option>
                  ))}
                </NativeSelect>
              </Field>
              <Field label={t('tasks.schedule.minuteOffset')}>
                <NativeSelect
                  value={draft.minuteOffset}
                  onChange={(value) => patch({ minuteOffset: Number(value) })}
                >
                  {MINUTE_OFFSETS.map((m) => (
                    <option key={m} value={m}>
                      {t('newTask.atMinute', { m: m.toString().padStart(2, '0') })}
                    </option>
                  ))}
                </NativeSelect>
              </Field>
            </div>
          )}

          {draft.frequency === 'specificDays' && (
            <Field label={t('newTask.specificDays')}>
              <DayOfWeekPicker
                selected={draft.selectedDays}
                onChange={(selectedDays) => patch({ selectedDays })}
              />
            </Field>
          )}

          {draft.frequency === 'monthly' && (
            <Field label={t('tasks.schedule.monthDay')}>
              <NativeSelect
                className="max-w-[220px]"
                value={draft.monthDay}
                onChange={(value) => patch({ monthDay: Number(value) })}
              >
                {Array.from({ length: 28 }, (_, i) => i + 1).map((d) => (
                  <option key={d} value={d}>
                    {t('newTask.onMonthDay', { d })}
                  </option>
                ))}
              </NativeSelect>
            </Field>
          )}

          {draft.frequency === 'customCron' && (
            <Field hint={t('newTask.cronFormatHint')}>
              <input
                type="text"
                value={draft.customCron}
                onChange={(event) => patch({ customCron: event.target.value })}
                placeholder="0 9 * * *"
                className={`${FIELD_CLASS} w-full font-[var(--font-mono)]`}
              />
            </Field>
          )}

          {error === 'invalidCron' ? (
            <p className="text-xs text-[var(--color-error)]">{t('newTask.invalidCron')}</p>
          ) : error === 'invalidDays' ? (
            <p className="text-xs text-[var(--color-error)]">{t('tasks.schedule.invalidDays')}</p>
          ) : (
            <p className="text-xs text-[var(--color-text-tertiary)]">
              {describeCron(cronValue, t)}
            </p>
          )}
        </div>
      )}

      {draft.triggerType === 'interval' && (
        <div className="flex flex-col gap-3">
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label={t('tasks.schedule.intervalEvery')}>
              <input
                type="number"
                min={1}
                max={10080}
                value={draft.everyValue}
                onChange={(event) =>
                  patch({ everyValue: Math.max(1, Number(event.target.value) || 1) })
                }
                className={`${FIELD_CLASS} w-full`}
              />
            </Field>
            <Field label={t('tasks.schedule.intervalUnit')}>
              <NativeSelect
                value={draft.everyUnit}
                onChange={(value) => patch({ everyUnit: value as IntervalUnit })}
              >
                <option value="minutes">{t('tasks.schedule.unit.minutes')}</option>
                <option value="hours">{t('tasks.schedule.unit.hours')}</option>
                <option value="days">{t('tasks.schedule.unit.days')}</option>
              </NativeSelect>
            </Field>
          </div>
          <p className="text-xs text-[var(--color-text-tertiary)]">
            {t('tasks.schedule.intervalHint')}
          </p>
        </div>
      )}

      {draft.triggerType === 'once' && (
        <Field
          label={t('tasks.schedule.runAt')}
          hint={error === 'invalidRunAt' ? t('tasks.schedule.invalidRunAt') : undefined}
        >
          <input
            type="datetime-local"
            value={draft.runAt}
            onChange={(event) => patch({ runAt: event.target.value })}
            className={`${FIELD_CLASS} w-full max-w-[280px]`}
          />
        </Field>
      )}

      {draft.triggerType === 'idle' && (
        <Field label={t('tasks.schedule.afterIdle')} hint={t('tasks.schedule.idleHint')}>
          <div className="flex items-center gap-2">
            <input
              type="number"
              min={1}
              value={draft.afterIdleMinutes}
              onChange={(event) =>
                patch({ afterIdleMinutes: Math.max(1, Number(event.target.value) || 1) })
              }
              className={`${FIELD_CLASS} w-28`}
            />
            <span className="text-xs text-[var(--color-text-tertiary)]">
              {t('tasks.schedule.minutesUnit')}
            </span>
          </div>
        </Field>
      )}

      {draft.triggerType === 'session_end' && (
        <div className="flex items-center gap-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2 text-xs text-[var(--color-text-tertiary)]">
          <span className="material-symbols-outlined text-[16px]">bedtime</span>
          <span>{t('tasks.schedule.sessionEndHint')}</span>
        </div>
      )}

      {showRequireIdle && draft.triggerType === 'cron' && (
        <div className="flex flex-col gap-2 rounded-lg border border-[var(--color-border)] px-3 py-2.5">
          <label className="flex items-center justify-between gap-3">
            <span className="text-xs font-medium text-[var(--color-text-primary)]">
              {t('tasks.schedule.requireIdle')}
            </span>
            <input
              type="checkbox"
              checked={draft.requireIdleEnabled}
              onChange={(event) => patch({ requireIdleEnabled: event.target.checked })}
              className="h-4 w-4 accent-[var(--color-brand)]"
            />
          </label>
          {draft.requireIdleEnabled && (
            <div className="flex items-center gap-2">
              <input
                type="number"
                min={1}
                value={draft.requireIdleMinutes}
                onChange={(event) =>
                  patch({ requireIdleMinutes: Math.max(1, Number(event.target.value) || 1) })
                }
                className={`${FIELD_CLASS} w-28`}
              />
              <span className="text-xs text-[var(--color-text-tertiary)]">
                {t('tasks.schedule.minutesUnit')}
              </span>
            </div>
          )}
          <span className="text-xs text-[var(--color-text-tertiary)]">
            {t('tasks.schedule.requireIdleHint')}
          </span>
        </div>
      )}
    </div>
  )
}
