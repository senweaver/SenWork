import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { confirm as ask } from '@tauri-apps/plugin-dialog'
import { pickFolder, pickFiles } from '../../lib/nativeDialogs'
import { isTauriRuntime } from '../../lib/desktopRuntime'
import { useTranslation } from '../../i18n'
import { Button } from '../shared/Button'
import { Modal } from '../shared/Modal'
import {
  EmptyState,
  ErrorBanner,
  INPUT_CLASS,
  LoadingState,
  SearchInput,
} from '../shared/PageChrome'

type Bundle = {
  name: string
  version: string
  description: string
  integrity: string
  enabled?: boolean
  history?: string[]
  history_integrity?: string[]
  config?: Record<string, unknown>
}

type BundleRuntime = {
  tools?: string[]
  error?: string
}

type Catalog = {
  installed: Bundle[]
  published: Bundle[]
  path?: string
  runtime?: BundleRuntime
}

const ARCHIVE_FILTER = [{ name: 'SenWeaver bundle', extensions: ['tgz', 'gz'] }]

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function BundleManager({ published }: { published: boolean }) {
  const t = useTranslation()
  const desktop = isTauriRuntime()
  const [data, setData] = useState<Catalog | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [loading, setLoading] = useState(true)
  const [query, setQuery] = useState('')
  const [configEdit, setConfigEdit] = useState<Bundle | null>(null)
  const [configText, setConfigText] = useState('{}')
  const [configSaving, setConfigSaving] = useState(false)
  const sequence = useRef(0)

  const run = useCallback(
    async (
      action: string,
      item?: Bundle,
      options: { archive?: boolean; config?: unknown } = {},
    ) => {
      if (!desktop) return
      const id = ++sequence.current
      setBusy(true)
      setError(null)
      try {
        const params: Record<string, unknown> = {
          name: item?.name,
          version: item?.version,
          integrity: item?.integrity,
        }
        if (action === 'install' || action === 'publish' || action === 'export') {
          if (action === 'export') {
            const folder = await pickFolder(t('discover.bundle.pickExportFolder'))
            if (!folder) return
            params.path = folder
          } else if (options.archive) {
            const picked = await pickFiles(t('discover.bundle.pickArchive'), ARCHIVE_FILTER)
            if (!picked[0]) return
            params.path = picked[0]
          } else {
            const folder = await pickFolder(
              action === 'publish'
                ? t('discover.bundle.pickPublishFolder')
                : t('discover.bundle.pickInstallFolder'),
            )
            if (!folder) return
            params.path = folder
          }
        }
        if (action === 'configure') params.config = options.config ?? {}
        if (action === 'enable') {
          const confirmed = await ask(
            t('discover.bundle.enableConfirm', {
              name: item?.name ?? '',
              version: item?.version ?? '',
            }),
            { title: t('discover.bundle.enableConfirmTitle'), kind: 'warning' },
          )
          if (!confirmed) return
          params.authorized = true
        }
        if (action === 'uninstall') {
          const confirmed = await ask(
            t('discover.bundle.uninstallConfirm', { name: item?.name ?? '' }),
            { title: t('discover.bundle.uninstallConfirmTitle'), kind: 'warning' },
          )
          if (!confirmed) return
        }
        if (action === 'rollback') {
          const latest = item?.history?.[item.history.length - 1] ?? ''
          const confirmed = await ask(
            t('discover.bundle.rollbackConfirm', { name: item?.name ?? '', version: latest }),
            { title: t('discover.bundle.rollbackConfirmTitle'), kind: 'warning' },
          )
          if (!confirmed) return
        }
        const result = await invoke<Catalog>('bundle_manage', { action, params })
        if (id !== sequence.current) return
        setData(result)
        if (action === 'configure') setConfigEdit(null)
      } catch (err) {
        if (id === sequence.current) setError(errorText(err))
      } finally {
        if (id === sequence.current) setBusy(false)
      }
    },
    [desktop, t],
  )

  useEffect(() => {
    if (!desktop) {
      setLoading(false)
      return
    }
    void run('list').finally(() => {
      setLoading(false)
    })
  }, [desktop, run])

  const rows = useMemo(() => {
    const source = published ? data?.published : data?.installed
    const needle = query.trim().toLowerCase()
    if (!source) return undefined
    if (!needle) return source
    return source.filter((entry) =>
      `${entry.name} ${entry.version} ${entry.description}`.toLowerCase().includes(needle),
    )
  }, [data, published, query])

  const primaryAction = published ? 'publish' : 'install'
  const installed = data?.installed ?? []
  const tools = data?.runtime?.tools ?? []
  const hasEnabled = installed.some((entry) => entry.enabled)

  const openConfig = (item: Bundle) => {
    setConfigEdit(item)
    setConfigText(JSON.stringify(item.config ?? {}, null, 2))
  }

  const saveConfig = async () => {
    if (!configEdit) return
    let parsed: unknown
    try {
      parsed = JSON.parse(configText || '{}')
    } catch (err) {
      setError(`${t('discover.bundle.configInvalid')}: ${errorText(err)}`)
      return
    }
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      setError(t('discover.bundle.configInvalid'))
      return
    }
    setConfigSaving(true)
    try {
      await run('configure', configEdit, { config: parsed })
    } finally {
      setConfigSaving(false)
    }
  }

  if (!desktop) {
    return (
      <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-8">
        <EmptyState
          icon="desktop_windows"
          title={t('discover.bundle.desktopOnly')}
          hint={t('discover.bundle.desktopOnlyHint')}
        />
      </div>
    )
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
      <div className="flex flex-wrap items-center gap-2 px-6 pb-3">
        <SearchInput
          value={query}
          onChange={setQuery}
          placeholder={t('discover.bundle.search')}
          className="w-64"
        />
        <Button
          variant="secondary"
          size="sm"
          loading={busy}
          icon={
            <span className="material-symbols-outlined text-[15px]">
              {published ? 'publish' : 'download'}
            </span>
          }
          onClick={() => void run(primaryAction)}
        >
          {published ? t('discover.bundle.publishFolder') : t('discover.bundle.installFolder')}
        </Button>
        <Button
          variant="secondary"
          size="sm"
          loading={busy}
          icon={<span className="material-symbols-outlined text-[15px]">inventory_2</span>}
          onClick={() => void run(primaryAction, undefined, { archive: true })}
        >
          {published ? t('discover.bundle.publishArchive') : t('discover.bundle.installArchive')}
        </Button>
        <Button
          variant="ghost"
          size="sm"
          loading={busy}
          icon={<span className="material-symbols-outlined text-[15px]">refresh</span>}
          onClick={() => void run('refresh')}
        >
          {t('discover.bundle.rediscover')}
        </Button>
        <span className="ml-auto text-[11px] text-[var(--color-text-tertiary)]">
          {published
            ? t('discover.bundle.publishedCount', { count: data?.published.length ?? 0 })
            : t('discover.bundle.installedCount', { count: installed.length })}
        </span>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-8">
        <div className="mx-auto max-w-5xl space-y-4">
          <p className="text-xs leading-relaxed text-[var(--color-text-secondary)]">
            {published ? t('discover.bundle.publishedHint') : t('discover.bundle.installedHint')}
          </p>
          {error && <ErrorBanner message={error} />}
          {data?.path && (
            <div className="rounded-xl border border-[var(--color-success)]/25 bg-[var(--color-success)]/8 px-3 py-2 text-xs text-[var(--color-success)] [overflow-wrap:anywhere]">
              {t('discover.bundle.exported', { path: data.path })}
            </div>
          )}
          {data?.runtime?.error && (
            <div className="rounded-xl border border-[var(--color-warning)]/30 bg-[var(--color-warning)]/8 px-3 py-2 text-xs leading-relaxed text-[var(--color-warning)]">
              {t('discover.bundle.runtimeError', { error: data.runtime.error })}
            </div>
          )}
          {!published && hasEnabled && (
            <details className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] px-3 py-2 text-xs">
              <summary className="cursor-pointer font-medium text-[var(--color-text-primary)]">
                {t('discover.bundle.runtimeTools', { count: tools.length })}
              </summary>
              {tools.length === 0 ? (
                <p className="mt-2 text-[var(--color-text-tertiary)]">{t('discover.bundle.runtimeToolsEmpty')}</p>
              ) : (
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {tools.map((name) => (
                    <span
                      key={name}
                      className="break-all rounded-full border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-2.5 py-1 font-mono text-[11px] text-[var(--color-text-secondary)]"
                    >
                      {name}
                    </span>
                  ))}
                </div>
              )}
            </details>
          )}
          {loading ? (
            <LoadingState />
          ) : rows === undefined ? null : rows.length === 0 ? (
            <EmptyState
              icon={query.trim() ? 'search_off' : published ? 'outbox' : 'inventory_2'}
              title={
                query.trim()
                  ? t('discover.bundle.noMatch')
                  : published
                    ? t('discover.bundle.emptyPublished')
                    : t('discover.bundle.emptyInstalled')
              }
              hint={
                query.trim()
                  ? t('discover.bundle.noMatchHint')
                  : published
                    ? t('discover.bundle.emptyPublishedHint')
                    : t('discover.bundle.emptyInstalledHint')
              }
              action={
                query.trim() ? (
                  <Button variant="secondary" size="sm" onClick={() => setQuery('')}>
                    {t('discover.bundle.clearSearch')}
                  </Button>
                ) : (
                  <Button
                    size="sm"
                    onClick={() => void run(primaryAction)}
                  >
                    {published ? t('discover.bundle.publishFolder') : t('discover.bundle.installFolder')}
                  </Button>
                )
              }
            />
          ) : (
            <div className="space-y-3">
              {rows.map((entry) => {
                const existing = installed.find((item) => item.name === entry.name)
                const sameVersion = existing?.integrity === entry.integrity
                return (
                  <article
                    key={`${entry.name}@${entry.version}`}
                    className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4"
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="material-symbols-outlined text-[18px] text-[var(--color-text-tertiary)]">
                        {published ? 'inventory_2' : entry.enabled ? 'extension' : 'extension_off'}
                      </span>
                      <h3 className="min-w-0 flex-1 break-all text-sm font-semibold text-[var(--color-text-primary)]">
                        {entry.name}
                      </h3>
                      <span className="rounded-full bg-[var(--color-surface-container-high)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)]">
                        v{entry.version}
                      </span>
                      {!published && (
                        <span
                          className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                            entry.enabled
                              ? 'bg-[var(--color-success-container)] text-[var(--color-success)]'
                              : 'bg-[var(--color-surface-container-high)] text-[var(--color-text-tertiary)]'
                          }`}
                        >
                          {entry.enabled
                            ? t('discover.bundle.statusEnabled')
                            : t('discover.bundle.statusDisabled')}
                        </span>
                      )}
                    </div>
                    {entry.description && (
                      <p className="mt-2 break-words text-xs leading-relaxed text-[var(--color-text-secondary)]">
                        {entry.description}
                      </p>
                    )}
                    <details className="mt-3 break-all text-[11px] text-[var(--color-text-tertiary)]">
                      <summary className="cursor-pointer">
                        {t('discover.bundle.integrity')}
                      </summary>
                      <div className="mt-1.5 space-y-1">
                        <div>SHA-256 · {entry.integrity}</div>
                        {!!entry.history?.length && (
                          <div>
                            {t('discover.bundle.history', { versions: entry.history.join(' · ') })}
                          </div>
                        )}
                      </div>
                    </details>
                    <div className="mt-3 flex flex-wrap gap-2">
                      {published ? (
                        <>
                          <Button
                            size="sm"
                            variant={sameVersion ? 'secondary' : 'primary'}
                            disabled={busy || sameVersion}
                            onClick={() => void run('installPublished', entry)}
                          >
                            {sameVersion
                              ? t('discover.bundle.installed')
                              : existing
                                ? t('discover.bundle.switchVersion')
                                : t('discover.bundle.install')}
                          </Button>
                          <Button
                            size="sm"
                            variant="secondary"
                            disabled={busy}
                            onClick={() => void run('export', entry)}
                          >
                            {t('discover.bundle.exportArchive')}
                          </Button>
                        </>
                      ) : (
                        <>
                          <Button
                            size="sm"
                            variant={entry.enabled ? 'secondary' : 'primary'}
                            disabled={busy}
                            onClick={() => void run(entry.enabled ? 'disable' : 'enable', entry)}
                          >
                            {entry.enabled
                              ? t('discover.bundle.disable')
                              : t('discover.bundle.enable')}
                          </Button>
                          <Button
                            size="sm"
                            variant="secondary"
                            disabled={busy}
                            onClick={() => openConfig(entry)}
                          >
                            {t('discover.bundle.configure')}
                          </Button>
                          {!!entry.history?.length && (
                            <Button
                              size="sm"
                              variant="secondary"
                              disabled={busy}
                              onClick={() => void run('rollback', entry)}
                            >
                              {t('discover.bundle.rollback', {
                                version: entry.history[entry.history.length - 1] ?? '',
                              })}
                            </Button>
                          )}
                          <Button
                            size="sm"
                            variant="ghost"
                            disabled={busy}
                            onClick={() => void run('uninstall', entry)}
                          >
                            {t('discover.bundle.uninstall')}
                          </Button>
                        </>
                      )}
                    </div>
                  </article>
                )
              })}
            </div>
          )}
        </div>
      </div>
      {configEdit && (
        <Modal
          open
          onClose={configSaving ? () => {} : () => setConfigEdit(null)}
          title={t('discover.bundle.configureTitle', { name: configEdit.name })}
          width={560}
          footer={
            <>
              <Button
                variant="secondary"
                disabled={configSaving}
                onClick={() => setConfigEdit(null)}
              >
                {t('common.cancel')}
              </Button>
              <Button loading={configSaving} onClick={() => void saveConfig()}>
                {t('common.save')}
              </Button>
            </>
          }
        >
          <div className="space-y-2">
            <p className="text-xs leading-relaxed text-[var(--color-text-tertiary)]">
              {t('discover.bundle.configHint')}
            </p>
            <textarea
              aria-label={t('discover.bundle.configureTitle', { name: configEdit.name })}
              className={`${INPUT_CLASS} h-56 w-full font-mono`}
              value={configText}
              onChange={(event) => setConfigText(event.target.value)}
            />
          </div>
        </Modal>
      )}
    </div>
  )
}
