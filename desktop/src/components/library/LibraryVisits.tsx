import { create } from 'zustand'
import { createJSONStorage, persist } from 'zustand/middleware'
import type { Share } from '../../api/packages'
import { useSettingsStore } from '../../stores/settingsStore'

type Entry = { kind: Share['kind'] | 'item'; id: string }
type Visits = {
  recent: Array<Entry & { at: number }>
  stars: string[]
  visit: (kind: Entry['kind'], id: string) => void
  toggle: (key: string) => void
  forget: (kind: Entry['kind'], id: string) => void
}

export const useLibraryVisits = create<Visits>()(persist((set) => ({
  recent: [],
  stars: [],
  visit: (kind, id) => set((s) => ({
    recent: [{ kind, id, at: Date.now() }, ...s.recent.filter((e) => e.kind !== kind || e.id !== id)].slice(0, 40),
  })),
  toggle: (key) => set((s) => ({ stars: s.stars.includes(key) ? s.stars.filter((k) => k !== key) : [key, ...s.stars] })),
  forget: (kind, id) => set((s) => ({
    recent: s.recent.filter((e) => e.kind !== kind || e.id !== id),
    stars: s.stars.filter((k) => k !== `${kind}:${id}`),
  })),
}), {
  name: 'sen.library.activity',
  storage: createJSONStorage(() => localStorage),
  partialize: ({ recent, stars }) => ({ recent, stars }),
}))

export function LibraryStar({ kind, id }: { kind: Share['kind']; id: string }) {
  const key = `${kind}:${id}`
  const active = useLibraryVisits((s) => s.stars.includes(key))
  const zh = useSettingsStore((s) => s.locale === 'zh')
  const label = active ? (zh ? '取消收藏' : 'Remove from favorites') : (zh ? '收藏' : 'Add to favorites')
  return (
    <button type="button" aria-pressed={active} title={label} aria-label={label} onClick={() => useLibraryVisits.getState().toggle(key)}
      className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-md hover:bg-[var(--color-surface-hover)] ${active ? 'text-[var(--color-warning)]' : 'text-[var(--color-text-tertiary)]'}`}>
      <span className="material-symbols-outlined text-[16px]" style={{ fontVariationSettings: `'FILL' ${active ? 1 : 0}` }}>star</span>
    </button>
  )
}
