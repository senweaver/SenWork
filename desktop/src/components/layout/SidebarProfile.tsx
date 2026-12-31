import { useEffect, useState } from 'react'
import { version as bundledVersion } from '../../../package.json'
import { useTranslation } from '../../i18n'
import { Popover } from '../shared/Popover'

export function SidebarProfile({ expanded, desktop }: { expanded: boolean; desktop: boolean }) {
  const t = useTranslation()
  const [username, setUsername] = useState('')

  useEffect(() => {
    if (!desktop) return
    let disposed = false
    void import('@tauri-apps/api/core')
      .then(({ invoke }) => invoke<string | null>('get_local_device_label'))
      .then((name) => {
        if (!disposed && name) setUsername(name.trim())
      })
      .catch(() => {})
    return () => { disposed = true }
  }, [desktop])

  const label = username || t('sidebar.localUser')
  return (
    <div title={label} className={`flex min-w-0 items-center gap-2 ${expanded ? 'flex-1' : 'shrink-0'}`}>
      <span
        aria-hidden="true"
        className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-[var(--color-brand)]/15 text-sm font-semibold text-[var(--color-text-primary)]"
      >
        {username ? Array.from(username)[0]?.toUpperCase() : <span className="material-symbols-outlined text-[18px]">person</span>}
      </span>
      <bdi className={expanded ? 'truncate text-[13px] font-medium text-[var(--color-text-primary)]' : 'sr-only'}>{label}</bdi>
    </div>
  )
}

function isUnread(key: string) {
  try {
    return localStorage.getItem(key) !== '1'
  } catch {
    return true
  }
}

export function ReleaseBell() {
  const t = useTranslation()
  const [version, setVersion] = useState(bundledVersion)
  const readKey = `senwork.releaseNotes.read.${version}`
  const [unread, setUnread] = useState(() => isUnread(readKey))

  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return
    void import('@tauri-apps/api/app')
      .then(({ getVersion }) => getVersion())
      .then(setVersion)
      .catch(() => {})
  }, [])

  useEffect(() => {
    const sync = () => setUnread(isUnread(readKey))
    sync()
    window.addEventListener('storage', sync)
    return () => window.removeEventListener('storage', sync)
  }, [readKey])

  const label = t(unread ? 'sidebar.unreadReleaseNotes' : 'sidebar.releaseNotes')
  return (
    <Popover
      trigger="click"
      placement="top"
      minWidth={300}
      maxWidth={340}
      content={
        <section className="p-3 text-[var(--color-text-primary)]">
          <div className="mb-3 flex items-center justify-between gap-2">
            <h2 className="text-sm font-semibold">{t('sidebar.releaseNotes')}</h2>
            <span className="rounded-md bg-[var(--color-surface-selected)] px-2 py-0.5 text-xs font-medium">SenWork v{version}</span>
          </div>
          <ul className="list-disc space-y-2 pl-4 text-[var(--color-text-secondary)] marker:text-[var(--color-brand)]">
            <li>{t('sidebar.releaseProfile')}</li>
            <li>{t('sidebar.releaseBell')}</li>
          </ul>
        </section>
      }
    >
      <button
        type="button"
        title={label}
        aria-label={label}
        aria-haspopup="dialog"
        onClickCapture={() => {
          setUnread(false)
          try {
            localStorage.setItem(readKey, '1')
          } catch {}
        }}
        className="relative inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
      >
        <span className="material-symbols-outlined text-[18px]" aria-hidden="true">notifications</span>
        {unread && <span aria-hidden="true" className="absolute right-1 top-1 h-2 w-2 rounded-full bg-[var(--color-error)] ring-1 ring-[var(--color-surface-sidebar)]" />}
      </button>
    </Popover>
  )
}
