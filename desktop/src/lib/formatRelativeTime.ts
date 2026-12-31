// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver

import { t } from '../i18n'

export type RelativeTimeFloor = 'second' | 'minute'

export function formatRelativeTime(
  input: string | number | undefined,
  now?: number,
  floor: RelativeTimeFloor = 'second',
): string {
  if (!input) return ''
  const ts =
    typeof input === 'number'
      ? input
      : Date.parse(input)
  if (!Number.isFinite(ts)) return ''
  const reference = now ?? Date.now()
  const diff = reference - ts
  if (diff < 0) return t('time.relative.now')
  const seconds = Math.floor(diff / 1000)
  if (seconds < 60) {
    return floor === 'minute' || seconds < 1
      ? t('time.relative.now')
      : t('time.relative.seconds', { n: seconds })
  }
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return t('time.relative.minutes', { n: minutes })
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return t('time.relative.hours', { n: hours })
  const days = Math.floor(hours / 24)
  if (days < 7) return t('time.relative.days', { n: days })
  const weeks = Math.floor(days / 7)
  if (weeks < 5) return t('time.relative.weeks', { n: weeks })
  const months = Math.floor(days / 30)
  if (months < 12) return t('time.relative.months', { n: Math.max(1, months) })
  const years = Math.floor(days / 365)
  return t('time.relative.years', { n: Math.max(1, years) })
}

export function formatAbsoluteTime(input: string | number | undefined): string {
  if (!input) return ''
  const ts = typeof input === 'number' ? input : Date.parse(input)
  if (!Number.isFinite(ts)) return ''
  try {
    return new Date(ts).toLocaleString()
  } catch {
    return ''
  }
}
