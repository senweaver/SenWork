// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useState } from 'react'
import { api } from '../../api/client'
import { expertsApi, localized, type ExpertSummary } from '../../api/experts'
import { useSettingsStore } from '../../stores/settingsStore'
import { symbolFor } from '../../lib/symbolIcons'

const avatarCache = new Map<string, Promise<string | null>>()

function avatarObjectUrl(id: string, version: number): Promise<string | null> {
  const key = `${id}@${version}`
  let pending = avatarCache.get(key)
  if (!pending) {
    pending = api
      .getBlob(expertsApi.avatarPath(id))
      .then((blob) => URL.createObjectURL(blob))
      .catch(() => {
        avatarCache.delete(key)
        return null
      })
    avatarCache.set(key, pending)
  }
  return pending
}

export function ExpertAvatar({
  expert,
  size = 36,
  rounded = 'rounded-xl',
}: {
  expert: Pick<ExpertSummary, 'id' | 'icon' | 'color' | 'hasAvatar' | 'updatedAt' | 'name' | 'kind'>
  size?: number
  rounded?: string
}) {
  const locale = useSettingsStore((s) => s.locale)
  const [url, setUrl] = useState<string | null>(null)

  useEffect(() => {
    if (!expert.hasAvatar) {
      setUrl(null)
      return
    }
    let cancelled = false
    void avatarObjectUrl(expert.id, expert.updatedAt).then((next) => {
      if (!cancelled) setUrl(next)
    })
    return () => {
      cancelled = true
    }
  }, [expert.id, expert.hasAvatar, expert.updatedAt])

  const label = localized(expert.name, locale)
  if (url) {
    return (
      <img
        src={url}
        alt={label}
        draggable={false}
        className={`${rounded} flex-shrink-0 object-cover`}
        style={{ width: size, height: size }}
      />
    )
  }
  return (
    <span
      aria-hidden="true"
      className={`${rounded} relative flex flex-shrink-0 items-center justify-center text-white`}
      style={{ width: size, height: size, backgroundColor: expert.color || '#6366F1' }}
    >
      <span className="material-symbols-outlined" style={{ fontSize: Math.round(size * 0.55) }}>
        {symbolFor(expert.icon)}
      </span>
      {expert.kind === 'team' && (
        <span
          className="absolute -bottom-1 -right-1 flex items-center justify-center rounded-full border-2 border-[var(--color-surface)] bg-[var(--color-text-primary)] text-[var(--color-surface)]"
          style={{ width: Math.max(14, size * 0.42), height: Math.max(14, size * 0.42) }}
        >
          <span className="material-symbols-outlined" style={{ fontSize: Math.max(9, size * 0.26) }}>
            groups
          </span>
        </span>
      )}
    </span>
  )
}
