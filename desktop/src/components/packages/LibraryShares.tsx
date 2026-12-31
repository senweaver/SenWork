import { useEffect, useState } from 'react'
import { packagesApi, type PackageInstallOutcome, type PackageReport, type Share } from '../../api/packages'
import { useTranslation } from '../../i18n'
import { downloadBlob } from '../../lib/nativeDialogs'
import { useSettingsStore } from '../../stores/settingsStore'
import { useUIStore } from '../../stores/uiStore'
import { Button } from '../shared/Button'
import { ConfirmDialog } from '../shared/ConfirmDialog'
import { EmptyState, ErrorBanner, LoadingState, PageHeader } from '../shared/PageChrome'
import { Popover } from '../shared/Popover'
import { exportPackage, PackageImportButton, PackageReviewModal, safeFileName } from './PackageDialogs'

function notifyError(error: unknown) {
  useUIStore.getState().addToast({ type: 'error', message: error instanceof Error ? error.message : String(error) })
}

export function ShareActions({ kind, id, name, onPublished }: {
  kind: Share['kind']
  id: string
  name: string
  onPublished: () => void
}) {
  const zh = useSettingsStore((s) => s.locale === 'zh')
  const t = useTranslation()
  const [confirm, setConfirm] = useState(false)
  const [busy, setBusy] = useState(false)
  const [version, setVersion] = useState(0)
  const publish = async () => {
    setBusy(true)
    try {
      await packagesApi.publish(kind, id)
      useUIStore.getState().addToast({ type: 'success', message: zh ? '已保存到「已发布」' : 'Saved to Published' })
      setConfirm(false)
      onPublished()
    } catch (err) {
      notifyError(err)
    } finally {
      setBusy(false)
    }
  }
  const label = kind === 'collection' ? (zh ? '发布合集' : 'Publish collection') : (zh ? '发布整库' : 'Publish knowledge base')
  return (
    <>
      <Popover key={version} trigger="click" minWidth={184} panelClassName="p-1" content={
        <div onClick={() => setVersion((v) => v + 1)}>
          <button className="sw-menu-item flex w-full items-center gap-2 px-3 py-2" onClick={() => setConfirm(true)}>
            <span className="material-symbols-outlined text-[16px]">publish</span>{label}
          </button>
          <button className="sw-menu-item flex w-full items-center gap-2 px-3 py-2" onClick={() => void exportPackage(kind, id, name)}>
            <span className="material-symbols-outlined text-[16px]">download</span>{t('packages.export.button')}
          </button>
        </div>
      }>
        <button type="button" title={label} aria-label={`${name} · ${label}`} className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]">
          <span className="material-symbols-outlined text-[17px]">ios_share</span>
        </button>
      </Popover>
      <ConfirmDialog open={confirm} onClose={() => setConfirm(false)} onConfirm={publish} loading={busy}
        title={label} confirmLabel={label} confirmVariant="primary" cancelLabel={t('common.cancel')}
        body={zh ? `将「${name}」的全部内容保存为本机共享包。请检查敏感资料。发布后可从「已发布」另存并发送给他人，后续修改不会同步。` : `Save all of “${name}” as a local snapshot. Check for sensitive content. Use Published to save and send the package. Later edits will not sync.`} />
    </>
  )
}

export function LibraryShares({ direction, onInstalled }: {
  direction: Share['direction']
  onInstalled: (outcome: PackageInstallOutcome) => void
}) {
  const zh = useSettingsStore((s) => s.locale === 'zh')
  const t = useTranslation()
  const [records, setRecords] = useState<Share[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [revision, setRevision] = useState(0)
  const [busy, setBusy] = useState<string | null>(null)
  const [remove, setRemove] = useState<Share | null>(null)
  const [report, setReport] = useState<PackageReport | null>(null)
  const received = direction === 'received'
  const refresh = () => setRevision((v) => v + 1)

  useEffect(() => {
    let active = true
    setError(null)
    void packagesApi.shares().then(({ shares }) => {
      if (active) setRecords(shares.filter((s) => s.direction === direction).sort((a, b) => b.createdAt - a.createdAt))
    }).catch((err) => {
      if (active) setError(err instanceof Error ? err.message : String(err))
    })
    return () => { active = false }
  }, [direction, revision])

  const run = async (id: string, action: () => Promise<void>) => {
    setBusy(id)
    try {
      await action()
    } catch (err) {
      notifyError(err)
    } finally {
      setBusy(null)
    }
  }
  const review = (share: Share) => run(share.id, async () => {
    const result = await packagesApi.inspectShare(share.id)
    setReport(result.report)
  })
  const save = (share: Share) => run(share.id, async () => {
    downloadBlob(await packagesApi.downloadShare(share.id), safeFileName(share.name))
  })
  const title = received ? (zh ? '与我共享' : 'Shared with me') : (zh ? '已发布' : 'Published')
  const hint = received
    ? (zh ? '接收知识库或合集包，检查内容后再决定是否安装副本。' : 'Receive a knowledge base or collection and review it before installing a copy.')
    : (zh ? '从知识库或合集发布快照，另存为文件后即可发送给他人。' : 'Publish a snapshot from a knowledge base or collection, then save the file to send it.')
  return (
    <section className="flex min-h-0 min-w-0 flex-1 flex-col overflow-y-auto">
      <PageHeader title={title} subtitle={hint} icon={received ? 'group' : 'outbox'} actions={
        <>
          <Button size="sm" variant="ghost" disabled={busy !== null} onClick={refresh}>{zh ? '刷新' : 'Refresh'}</Button>
          {received && <PackageImportButton label={zh ? '接收共享包' : 'Receive package'} onReceived={refresh} onInstalled={onInstalled} />}
        </>
      } />
      <div className="px-6 pb-6">
        {error ? <ErrorBanner message={error} /> : !records ? <LoadingState /> : !records.length ? (
          <EmptyState icon={received ? 'inbox' : 'outbox'} title={zh ? '暂无共享记录' : 'No shares yet'} hint={hint} />
        ) : records.map((share) => (
          <article key={share.id} className="flex flex-wrap items-center gap-3 border-b border-[var(--color-border)] py-3 text-xs">
            <span className="material-symbols-outlined rounded-lg bg-[var(--color-primary-fixed)] p-2 text-[var(--color-brand)]">{share.kind === 'collection' ? 'folder_special' : 'menu_book'}</span>
            <div className="min-w-0 flex-[1_1_190px]">
              <h3 className="truncate text-sm font-medium" title={share.name}>{share.name}</h3>
              <p className="mt-1 truncate text-[var(--color-text-tertiary)]" title={share.digest}>
                {t(`packages.kind.${share.kind}`)} · {new Date(share.createdAt).toLocaleString(zh ? 'zh-CN' : 'en-US')} · {share.digest.slice(0, 12)}
                {received && share.localId ? (zh ? ' · 曾安装副本' : ' · Copy installed') : ''}
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-1">
              {received && <Button size="sm" variant="secondary" disabled={!!busy} onClick={() => void review(share)}>{zh ? '预览并安装副本' : 'Review & install copy'}</Button>}
              <Button size="sm" variant="ghost" disabled={!!busy} onClick={() => void save(share)}>{zh ? '另存为' : 'Save as'}</Button>
              <Button size="sm" variant="ghost" disabled={!!busy} onClick={() => setRemove(share)}>{zh ? '移除记录' : 'Remove record'}</Button>
            </div>
          </article>
        ))}
      </div>
      {report && <PackageReviewModal copyOnly report={report} onClose={() => {
        void packagesApi.discard(report.stagingId).catch(() => {})
        setReport(null)
      }} onInstalled={(outcome) => { setReport(null); onInstalled(outcome) }} />}
      {remove && <ConfirmDialog open onClose={() => setRemove(null)} loading={busy === remove.id}
        onConfirm={() => run(remove.id, async () => {
          await packagesApi.removeShare(remove.id)
          setRecords((current) => current?.filter((s) => s.id !== remove.id) ?? null)
          setRemove(null)
          refresh()
        })}
        title={zh ? '移除共享记录？' : 'Remove share record?'}
        body={zh ? `移除「${remove.name}」的共享记录和保存的包，不会删除本地资源或已安装的副本。` : `Remove the record and saved package for “${remove.name}”. Local resources and installed copies will be kept.`}
        confirmLabel={t('common.remove')} cancelLabel={t('common.cancel')} />}
    </section>
  )
}
