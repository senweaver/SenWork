// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useRef, useState } from 'react'
import { useTranslation, type TranslationKey } from '../../i18n'
import {
  packagesApi,
  type ConflictMode,
  type PackageInstallOutcome,
  type PackageKind,
  type PackageReport,
  type Share,
} from '../../api/packages'
import { useSettingsStore } from '../../stores/settingsStore'
import { useUIStore } from '../../stores/uiStore'
import { t as translate } from '../../i18n'
import { Modal } from '../shared/Modal'
import { Button } from '../shared/Button'
import {
  canUseNativeDialogs,
  chooseBrowserFiles,
  downloadBlob,
  pickFiles,
  pickSavePath,
} from '../../lib/nativeDialogs'
import { formatBytes } from '../../lib/formatBytes'

const SENPKG_FILTER = [{ name: 'SenWeaver package', extensions: ['senpkg', 'zip'] }]

export function safeFileName(name: string): string {
  const cleaned = name.replace(/[<>:"/\\|?*\u0000-\u001f]/g, '_').trim().replace(/^\.+|\.+$/g, '')
  return `${cleaned || 'package'}.senpkg`
}

export async function exportPackage(kind: PackageKind, id: string, name: string): Promise<void> {
  const addToast = useUIStore.getState().addToast
  try {
    if (canUseNativeDialogs()) {
      const target = await pickSavePath(translate('packages.export.title'), safeFileName(name), SENPKG_FILTER)
      if (!target) return
      const result = await packagesApi.exportToPath(kind, id, target)
      addToast({ type: 'success', message: translate('packages.export.saved', { path: result.path }) })
      return
    }
    const { blob, fileName } = await packagesApi.exportDownload(kind, id)
    downloadBlob(blob, fileName ?? safeFileName(name))
    addToast({ type: 'success', message: translate('packages.export.downloaded') })
  } catch (err) {
    addToast({
      type: 'error',
      message: translate('packages.export.failed', {
        error: err instanceof Error ? err.message : String(err),
      }),
    })
  }
}

export function PackageImportButton({
  onInstalled,
  label,
  size = 'sm',
  onReceived,
  hiddenTrigger = false,
  onReady,
}: {
  onReceived?: (share: Share) => void
  onInstalled: (outcome: PackageInstallOutcome) => void
  label?: string
  size?: 'sm' | 'md'
  hiddenTrigger?: boolean
  onReady?: (open: () => void) => void
}) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const [report, setReport] = useState<PackageReport | null>(null)
  const [busy, setBusy] = useState(false)

  const zh = useSettingsStore((s) => s.locale === 'zh')
  const accept = async (next: PackageReport) => {
    if (!onReceived) {
      setReport(next)
      return
    }
    try {
      if (next.kind !== 'knowledge-base' && next.kind !== 'collection') {
        throw new Error(zh ? '只能接收知识库或合集。' : 'Only knowledge bases and collections can be received.')
      }
      const share = await packagesApi.receive(next.stagingId)
      onReceived(share)
      const { report: snapshot } = await packagesApi.inspectShare(share.id)
      setReport(snapshot)
    } catch (err) {
      void packagesApi.discard(next.stagingId).catch(() => {})
      throw err
    }
  }

  const choose = async () => {
    setBusy(true)
    try {
      if (canUseNativeDialogs()) {
        const [path] = await pickFiles(t('packages.import.title'), SENPKG_FILTER)
        if (!path) return
        const res = await packagesApi.inspectFile(path)
        await accept(res.report)
      } else {
        const [file] = await chooseBrowserFiles('.senpkg,.zip', false)
        if (!file) return
        const res = await packagesApi.inspect(file)
        await accept(res.report)
      }
    } catch (err) {
      addToast({
        type: 'error',
        message: t('packages.import.inspectFailed', {
          error: err instanceof Error ? err.message : String(err),
        }),
      })
    } finally {
      setBusy(false)
    }
  }

  const chooseRef = useRef(choose)
  chooseRef.current = choose
  useEffect(() => {
    onReady?.(() => void chooseRef.current())
  }, [onReady])

  const modal = report && (
    <PackageReviewModal
      copyOnly={!!onReceived}
      report={report}
      onClose={() => {
        void packagesApi.discard(report.stagingId).catch(() => {})
        setReport(null)
      }}
      onInstalled={(outcome) => {
        setReport(null)
        onInstalled(outcome)
      }}
    />
  )
  if (hiddenTrigger) return modal || null

  return (
    <>
      <Button
        variant="secondary"
        size={size}
        loading={busy}
        icon={<span className="material-symbols-outlined text-[15px]">upload_file</span>}
        onClick={() => void choose()}
      >
        {label ?? t('packages.import.button')}
      </Button>
      {modal}
    </>
  )
}

export function PackageReviewModal({
  copyOnly = false,
  report,
  onClose,
  onInstalled,
}: {
  copyOnly?: boolean
  report: PackageReport
  onClose: () => void
  onInstalled: (outcome: PackageInstallOutcome) => void
}) {
  const t = useTranslation()
  const addToast = useUIStore((s) => s.addToast)
  const zh = useSettingsStore((s) => s.locale === 'zh')
  const [conflict, setConflict] = useState<ConflictMode>(report.conflict ? 'rename' : 'abort')
  const [installing, setInstalling] = useState(false)

  const install = async () => {
    setInstalling(true)
    try {
      const { outcome } = await packagesApi.install(report.stagingId, copyOnly ? 'rename' : conflict)
      addToast({ type: 'success', message: t('packages.import.installed', { name: outcome.name }) })
      onInstalled(outcome)
    } catch (err) {
      addToast({
        type: 'error',
        message: t('packages.import.failed', {
          error: err instanceof Error ? err.message : String(err),
        }),
      })
    } finally {
      setInstalling(false)
    }
  }

  const flagged = report.audits.filter((audit) => !audit.clean)

  return (
    <Modal
      open
      onClose={installing ? () => {} : onClose}
      title={t('packages.import.reviewTitle')}
      width={560}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={installing}>
            {t('common.cancel')}
          </Button>
          <Button onClick={() => void install()} loading={installing} disabled={!report.installable || !report.integrityOk}>
            {copyOnly ? (zh ? '确认安装副本' : 'Install a copy') : t('packages.import.install')}
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-xs">
        <div className="rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-3">
          <div className="flex items-center gap-2">
            <span className="rounded bg-[var(--color-surface-container-high)] shrink-0 px-1.5 py-0.5 text-xs font-medium text-[var(--color-text-secondary)]">
              {t(`packages.kind.${report.kind}` as TranslationKey)}
            </span>
            <span className="truncate text-sm font-semibold text-[var(--color-text-primary)]">{report.name}</span>
            <span className="text-xs text-[var(--color-text-tertiary)]">v{report.version}</span>
          </div>
          {report.description && (
            <p className="mt-1.5 leading-relaxed text-[var(--color-text-secondary)]">{report.description}</p>
          )}
          <div className="mt-2 grid grid-cols-2 gap-x-4 gap-y-1 text-xs text-[var(--color-text-tertiary)]">
            <span>{t('packages.import.author', { author: report.author || '—' })}</span>
            <span>{t('packages.import.files', { count: report.fileCount, size: formatBytes(report.totalSize) })}</span>
            <span>{t('packages.import.appVersion', { version: report.appVersion || '—' })}</span>
            <span>{report.createdAt ? new Date(report.createdAt).toLocaleString() : '—'}</span>
          </div>
        </div>

        <StatusRow
          ok={report.integrityOk}
          okText={t('packages.import.integrityOk')}
          badText={t('packages.import.integrityBad')}
          details={report.issues}
        />
        {report.audits.length > 0 && (
          <StatusRow
            ok={flagged.length === 0}
            okText={t('packages.import.auditClean', { count: report.audits.length })}
            badText={t('packages.import.auditFlagged', { count: flagged.length })}
            details={flagged.flatMap((audit) => audit.findings.map((finding) => `${audit.name}: ${finding}`))}
          />
        )}

        {copyOnly && (
          <p className="text-[var(--color-text-secondary)]">
            {zh ? '确认后将安装独立副本，不会覆盖已有资源。' : 'Confirm to install a separate copy without replacing existing resources.'}
          </p>
        )}
        {report.conflict && !copyOnly && (
          <div className="rounded-lg border border-[var(--color-warning)]/30 bg-[var(--color-warning)]/8 p-3">
            <p className="text-[var(--color-text-primary)]">
              {t('packages.import.conflict', { name: report.existingName ?? report.id })}
            </p>
            <div className="mt-2 flex flex-wrap gap-3">
              {(['rename', 'overwrite', 'abort'] as ConflictMode[]).map((mode) => (
                <label key={mode} className="flex items-center gap-1.5 text-[var(--color-text-secondary)]">
                  <input
                    type="radio"
                    name="package-conflict"
                    checked={conflict === mode}
                    onChange={() => setConflict(mode)}
                  />
                  {t(`packages.conflict.${mode}` as TranslationKey)}
                </label>
              ))}
            </div>
          </div>
        )}
      </div>
    </Modal>
  )
}

function StatusRow({
  ok,
  okText,
  badText,
  details,
}: {
  ok: boolean
  okText: string
  badText: string
  details: string[]
}) {
  return (
    <div
      className={`rounded-lg border p-2.5 ${
        ok
          ? 'border-[var(--color-success)]/25 bg-[var(--color-success)]/8'
          : 'border-[var(--color-error)]/25 bg-[var(--color-error)]/8'
      }`}
    >
      <div className={`flex items-center gap-1.5 font-medium ${ok ? 'text-[var(--color-success)]' : 'text-[var(--color-error)]'}`}>
        <span className="material-symbols-outlined text-[16px]">{ok ? 'verified' : 'gpp_maybe'}</span>
        {ok ? okText : badText}
      </div>
      {!ok && details.length > 0 && (
        <ul className="mt-1.5 max-h-32 list-disc space-y-0.5 overflow-auto pl-5 text-xs text-[var(--color-text-secondary)]">
          {details.slice(0, 30).map((detail, index) => (
            <li key={index} className="[overflow-wrap:anywhere]">{detail}</li>
          ))}
        </ul>
      )}
    </div>
  )
}
