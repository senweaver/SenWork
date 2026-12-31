// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation, type TranslationKey } from '../i18n'
import {
  studioApi,
  type StudioJob,
  type StudioJobStatus,
  type StudioModels,
  type StudioSurface,
} from '../api/studio'
import { libraryApi, type LibraryItem } from '../api/library'
import { readPromptTemplate, templateLibraryApi, type TemplateItem } from '../api/templateLibrary'
import { useUIStore } from '../stores/uiStore'
import { useStudioStore } from '../stores/studioStore'
import { openPage } from '../lib/navigation'
import { chooseBrowserFiles } from '../lib/nativeDialogs'
import { formatRelativeTime } from '../lib/formatRelativeTime'
import { Button } from '../components/shared/Button'
import { LibraryThumb } from '../components/library/LibraryThumb'
import {
  EmptyState,
  ErrorBanner,
  FormField,
  INPUT_CLASS,
  LoadingState,
  PageHeader,
} from '../components/shared/PageChrome'

import styles from './WorkspacePage.module.css'

const SURFACES: StudioSurface[] = ['image', 'video', 'audio']

const STATUS_ICON: Record<StudioJobStatus, string> = {
  running: 'autorenew',
  succeeded: 'check_circle',
  failed: 'error',
  cancelled: 'cancel',
}

const STATUS_COLOR: Record<StudioJobStatus, string> = {
  running: 'text-[var(--color-brand)]',
  succeeded: 'text-[var(--color-success)]',
  failed: 'text-[var(--color-error)]',
  cancelled: 'text-[var(--color-text-tertiary)]',
}

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

function defaultAspect(surface: StudioSurface): string {
  return surface === 'video' ? '16:9' : '1:1'
}

function defaultSeconds(surface: StudioSurface): number {
  return surface === 'video' ? 5 : 15
}

export function StudioPage() {
  const t = useTranslation()
  const prefill = useStudioStore((s) => s.prefill)
  const addToast = useUIStore((s) => s.addToast)
  const [models, setModels] = useState<StudioModels | null>(null)
  const [jobs, setJobs] = useState<StudioJob[]>([])
  const [gallery, setGallery] = useState<LibraryItem[]>([])
  const [templates, setTemplates] = useState<TemplateItem[]>([])
  const [refItems, setRefItems] = useState<LibraryItem[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [surface, setSurface] = useState<StudioSurface>('image')
  const [prompt, setPrompt] = useState('')
  const [title, setTitle] = useState('')
  const [modelKey, setModelKey] = useState('')
  const [aspect, setAspect] = useState(defaultAspect('image'))
  const [count, setCount] = useState(1)
  const [seconds, setSeconds] = useState(defaultSeconds('image'))
  const [audioKind, setAudioKind] = useState<'speech' | 'sfx' | 'music'>('speech')
  const [resolution, setResolution] = useState('')
  const [voice, setVoice] = useState('')
  const [sourceItemId, setSourceItemId] = useState('')
  const [templateId, setTemplateId] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [loadingTemplate, setLoadingTemplate] = useState(false)
  const [uploadingRef, setUploadingRef] = useState(false)
  const statusRef = useRef<Map<string, StudioJobStatus>>(new Map())

  const loadGallery = useCallback(async () => {
    try {
      const res = await libraryApi.items({ origin: 'generated', sort: 'recent', limit: 12 })
      setGallery(res.items)
    } catch {
    }
  }, [])

  const loadJobs = useCallback(async () => {
    try {
      const res = await studioApi.jobs()
      const previous = statusRef.current
      let finished = false
      for (const job of res.jobs) {
        const before = previous.get(job.id)
        if (before === 'running' && job.status !== 'running') finished = true
      }
      statusRef.current = new Map(res.jobs.map((job) => [job.id, job.status]))
      setJobs(res.jobs)
      if (finished) void loadGallery()
    } catch {
    }
  }, [loadGallery])

  const loadModels = useCallback(async () => {
    setLoading(true)
    try {
      const next = await studioApi.models()
      setModels(next)
      setError(null)
    } catch (err) {
      setError(errorText(err))
    } finally {
      setLoading(false)
    }
  }, [])

  const loadRefs = useCallback(async () => {
    try {
      const res = await libraryApi.items({ kind: 'image', sort: 'recent', limit: 40 })
      setRefItems(res.items)
    } catch {
    }
  }, [])

  const loadTemplates = useCallback(async () => {
    try {
      const catalog = await templateLibraryApi.catalog()
      setTemplates(catalog.promptTemplates ?? [])
    } catch {
      setTemplates([])
    }
  }, [])

  useEffect(() => {
    void loadModels()
    void loadJobs()
    void loadGallery()
    void loadRefs()
    void loadTemplates()
  }, [loadModels, loadJobs, loadGallery, loadRefs, loadTemplates])

  useEffect(() => {
    const timer = window.setInterval(() => void loadJobs(), 2500)
    return () => window.clearInterval(timer)
  }, [loadJobs])

  useEffect(() => {
    if (!models || !prefill || useStudioStore.getState().prefill !== prefill) return
    useStudioStore.getState().consumePrefill()
    const next = prefill.surface
    const model = models[next].find((entry) => entry.id === prefill.model || `${entry.provider}::${entry.id}` === prefill.model)
    setSurface(next)
    setPrompt(prefill.prompt)
    setTitle(prefill.title ?? '')
    setTemplateId(prefill.templateId ?? '')
    setModelKey(model ? `${model.provider}::${model.id}` : '')
    setAspect(prefill.aspect && models.aspects.includes(prefill.aspect) ? prefill.aspect : defaultAspect(next))
    setSeconds(defaultSeconds(next))
    setCount(1)
    setResolution('')
    if (prefill.sourceItemId !== undefined) setSourceItemId(prefill.sourceItemId ?? '')
  }, [models, prefill])

  const surfaceModels = models?.[surface] ?? []
  const aspects = models?.aspects ?? []
  const selectedModel = useMemo(() => {
    if (!modelKey) return null
    const [provider, ...rest] = modelKey.split('::')
    const id = rest.join('::')
    return surfaceModels.find((entry) => entry.provider === provider && entry.id === id) ?? null
  }, [modelKey, surfaceModels])

  const supportsImageInput = !selectedModel || selectedModel.imageInput
  const maxSeconds = selectedModel?.maxSeconds && selectedModel.maxSeconds > 0 ? selectedModel.maxSeconds : 0

  useEffect(() => {
    if (maxSeconds > 0 && seconds > maxSeconds) setSeconds(maxSeconds)
  }, [maxSeconds, seconds])

  const surfaceTemplates = useMemo(
    () => templates.filter((entry) => !entry.surface || entry.surface === surface),
    [templates, surface],
  )

  const changeSurface = (next: StudioSurface) => {
    setSurface(next)
    setModelKey('')
    setAspect(defaultAspect(next))
    setSeconds(defaultSeconds(next))
    setCount(1)
    setResolution('')
    setTemplateId('')
  }

  const applyTemplate = async (id: string) => {
    setTemplateId(id)
    if (!id) return
    const template = surfaceTemplates.find((entry) => entry.id === id)
    if (!template) return
    setLoadingTemplate(true)
    try {
      const text = await readPromptTemplate(template)
      if (text) setPrompt(text)
      if (template.name) setTitle(template.name)
      if (template.aspect && aspects.includes(template.aspect)) setAspect(template.aspect)
      if (template.model) {
        const match = surfaceModels.find((entry) => entry.id === template.model)
        if (match) setModelKey(`${match.provider}::${match.id}`)
      }
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    } finally {
      setLoadingTemplate(false)
    }
  }

  const uploadReference = async () => {
    const [file] = await chooseBrowserFiles('image/*', false)
    if (!file) return
    setUploadingRef(true)
    try {
      const { item } = await libraryApi.upload(file)
      setRefItems((current) => [item, ...current.filter((entry) => entry.id !== item.id)])
      setSourceItemId(item.id)
      addToast({ type: 'success', message: t('studio.refUploaded') })
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    } finally {
      setUploadingRef(false)
    }
  }

  const start = async () => {
    const text = prompt.trim()
    if (!text) return
    setSubmitting(true)
    try {
      const { job } = await studioApi.start({
        surface,
        prompt: text,
        title: title.trim() || undefined,
        ...(selectedModel ? { model: selectedModel.id, provider: selectedModel.provider } : {}),
        ...(surface !== 'audio' ? { aspect } : {}),
        count: surface === 'image' ? count : 1,
        ...(surface !== 'image' ? { seconds } : {}),
        ...(surface === 'audio' ? { audioKind, ...(audioKind === 'speech' && voice.trim() ? { voice: voice.trim() } : {}) } : {}),
        ...(surface !== 'audio' && resolution ? { resolution: resolution as '2k' | '4k' } : {}),
        ...(surface !== 'audio' && supportsImageInput && sourceItemId ? { sourceItemId } : {}),
      })
      setJobs((current) => [job, ...current.filter((entry) => entry.id !== job.id)])
      statusRef.current.set(job.id, job.status)
      addToast({ type: 'success', message: t('studio.queued') })
      setPrompt(current => current === prompt ? '' : current)
      setTitle(current => current === title ? '' : current)
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    } finally {
      setSubmitting(false)
    }
  }

  const dismiss = async (job: StudioJob) => {
    try {
      const res = await studioApi.dismiss(job.id)
      addToast({
        type: res.cancelled ? 'info' : 'success',
        message: res.cancelled ? t('studio.cancelled') : t('studio.removed'),
      })
      await loadJobs()
    } catch (err) {
      addToast({ type: 'error', message: errorText(err) })
    }
  }

  const openItem = (itemId: string) => openPage('library', itemId)

  return (
    <div className={`${styles.page} flex min-h-0 flex-1 flex-col overflow-y-auto`}>
      <PageHeader
        icon="brush"
        title={t('studio.title')}
        subtitle={t('studio.subtitle')}
        actions={
          <Button variant="secondary" size="sm" onClick={() => openPage('library')}>
            {t('studio.openLibrary')}
          </Button>
        }
      />
      <div className={`${styles.detailGrid} grid gap-4 px-6 pb-6`}>
        <div className="min-w-0 space-y-5">
          {loading && !models ? (
            <LoadingState />
          ) : error && !models ? (
            <div className="space-y-2">
              <ErrorBanner message={error} />
              <Button size="sm" onClick={() => void loadModels()}>{t('common.retry')}</Button>
            </div>
          ) : (
            <section className="space-y-4 rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4">
              <div className="flex flex-wrap items-center gap-2">
                {SURFACES.map((entry) => (
                  <button
                    key={entry}
                    type="button"
                    onClick={() => changeSurface(entry)}
                    className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1.5 text-xs font-medium transition-colors ${
                      surface === entry
                        ? 'border-[var(--color-brand)]/30 bg-[var(--color-primary-fixed)] text-[var(--color-brand)]'
                        : 'border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
                    }`}
                  >
                    <span className="material-symbols-outlined text-[16px]">
                      {entry === 'image' ? 'image' : entry === 'video' ? 'movie' : 'audiotrack'}
                    </span>
                    {t(`studio.surface.${entry}` as TranslationKey)}
                  </button>
                ))}
              </div>

              <FormField label={t('studio.promptLabel')}>
                <textarea
                  className={`${INPUT_CLASS} min-h-[130px] leading-relaxed`}
                  value={prompt}
                  maxLength={4000}
                  disabled={loadingTemplate || submitting}
                  onChange={(e) => setPrompt(e.target.value)}
                  placeholder={t('studio.promptPlaceholder')}
                />
              </FormField>
              <div className="space-y-3">
              {surfaceTemplates.length > 0 && (
                <FormField label={t('studio.templateLabel')} hint={t('studio.templateHint')}>
                  <select
                    className={INPUT_CLASS}
                    value={templateId}
                    disabled={loadingTemplate}
                    onChange={(e) => void applyTemplate(e.target.value)}
                  >
                    <option value="">{t('studio.templateNone')}</option>
                    {surfaceTemplates.map((template) => (
                      <option key={`${template.id}-${template.surface ?? ''}`} value={template.id}>
                        {template.name}
                      </option>
                    ))}
                  </select>
                </FormField>
              )}

              <FormField label={t('studio.titleLabel')}>
                <input
                  className={INPUT_CLASS}
                  value={title}
                  maxLength={120}
                  onChange={(e) => setTitle(e.target.value)}
                  placeholder={t('studio.titlePlaceholder')}
                />
              </FormField>

              <div className="grid gap-3 sm:grid-cols-2">
                <FormField label={t('studio.modelLabel')} hint={t('studio.modelHint')}>
                  <select className={INPUT_CLASS} value={modelKey} onChange={(e) => setModelKey(e.target.value)}>
                    <option value="">{t('studio.modelAuto')}</option>
                    {surfaceModels.map((entry) => {
                      const key = `${entry.provider}::${entry.id}`
                      return (
                        <option key={key} value={key}>
                          {entry.label}
                          {entry.configured ? '' : ` · ${entry.provider}`}
                          {entry.ready ? '' : ` (${t('studio.modelUnconfigured')})`}
                        </option>
                      )
                    })}
                  </select>
                </FormField>
                {surface !== 'audio' && (
                  <FormField label={t('studio.aspectLabel')}>
                    <select className={INPUT_CLASS} value={aspect} onChange={(e) => setAspect(e.target.value)}>
                      {(aspects.length > 0 ? aspects : ['1:1', '16:9', '9:16']).map((entry) => (
                        <option key={entry} value={entry}>
                          {entry}
                        </option>
                      ))}
                    </select>
                  </FormField>
                )}
                {surface === 'audio' && (
                  <FormField label={t('studio.audioKindLabel')}>
                    <select
                      className={INPUT_CLASS}
                      value={audioKind}
                      onChange={(e) => setAudioKind(e.target.value as 'speech' | 'sfx' | 'music')}
                    >
                      {(['speech', 'sfx', 'music'] as const).map((entry) => (
                        <option key={entry} value={entry}>
                          {t(`studio.audioKind.${entry}` as TranslationKey)}
                        </option>
                      ))}
                    </select>
                  </FormField>
                )}
                {surface === 'image' && (
                  <FormField label={t('studio.countLabel')}>
                    <select className={INPUT_CLASS} value={count} onChange={(e) => setCount(Number(e.target.value))}>
                      {[1, 2, 3, 4].map((entry) => (
                        <option key={entry} value={entry}>
                          {entry}
                        </option>
                      ))}
                    </select>
                  </FormField>
                )}
                {surface !== 'image' && (
                  <FormField
                    label={t('studio.secondsLabel')}
                    hint={maxSeconds > 0 ? t('studio.secondsMax', { max: maxSeconds }) : undefined}
                  >
                    <input
                      className={INPUT_CLASS}
                      type="number"
                      min={1}
                      max={maxSeconds > 0 ? maxSeconds : surface === 'video' ? 60 : 300}
                      value={seconds}
                      onChange={(e) => setSeconds(Math.max(1, Number.parseInt(e.target.value || '1', 10) || 1))}
                    />
                  </FormField>
                )}
                {surface === 'video' && (
                  <FormField label={t('studio.resolutionLabel')}>
                    <select className={INPUT_CLASS} value={resolution} onChange={(e) => setResolution(e.target.value)}>
                      <option value="">{t('studio.resolutionAuto')}</option>
                      <option value="2k">{t('studio.resolution2k')}</option>
                      <option value="4k">{t('studio.resolution4k')}</option>
                    </select>
                  </FormField>
                )}
                {surface === 'audio' && audioKind === 'speech' && (
                  <FormField label={t('studio.voiceLabel')} hint={t('studio.voiceHint')}>
                    <input
                      className={INPUT_CLASS}
                      value={voice}
                      onChange={(e) => setVoice(e.target.value)}
                      placeholder={t('studio.voicePlaceholder')}
                    />
                  </FormField>
                )}
              </div>

              {surface !== 'audio' && (
                <FormField
                  label={t('studio.referenceLabel')}
                  hint={supportsImageInput ? t('studio.referenceHint') : t('studio.referenceUnsupported')}
                  group
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <select
                      className={`${INPUT_CLASS} flex-1`}
                      value={sourceItemId}
                      disabled={!supportsImageInput}
                      onChange={(e) => setSourceItemId(e.target.value)}
                      aria-label={t('studio.referenceLabel')}
                    >
                      <option value="">{t('studio.referenceNone')}</option>
                      {refItems.map((item) => (
                        <option key={item.id} value={item.id}>
                          {item.title}
                        </option>
                      ))}
                    </select>
                    <Button
                      variant="secondary"
                      size="sm"
                      loading={uploadingRef}
                      disabled={!supportsImageInput}
                      onClick={() => void uploadReference()}
                    >
                      {t('studio.referenceUpload')}
                    </Button>
                  </div>
                </FormField>
              )}

              </div>
              <div className="flex flex-wrap items-center justify-end gap-2">
                <Button
                  size="sm"
                  loading={submitting}
                  disabled={!prompt.trim() || prompt.length > 4000 || loadingTemplate || uploadingRef || Boolean(prefill)}
                  onClick={() => void start()}
                >
                  {t('studio.generate')}
                </Button>
              </div>
            </section>
          )}

          <details open>
            <summary className="mb-2 cursor-pointer text-sm font-semibold text-[var(--color-text-primary)]">{t('studio.galleryTitle')} · {gallery.length}</summary>
            {gallery.length === 0 ? (
              <p className="text-xs text-[var(--color-text-tertiary)]">{t('studio.galleryEmpty')}</p>
            ) : (
              <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,150px),1fr))] gap-2.5">
                {gallery.map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => openItem(item.id)}
                    className="group overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] text-left transition-shadow hover:shadow-md"
                  >
                    <LibraryThumb item={item} className="aspect-[4/3] w-full" iconClass="text-[26px]" />
                    <div className="p-2">
                      <div className="truncate text-[11px] font-medium text-[var(--color-text-primary)]">{item.title}</div>
                      <div className="mt-0.5 text-[10px] text-[var(--color-text-tertiary)]">
                        {t(`library.kind.${item.kind}` as TranslationKey)} · {formatRelativeTime(item.updatedAt, undefined, 'minute')}
                      </div>
                    </div>
                  </button>
                ))}
              </div>
            )}
          </details>
        </div>

        <aside className="min-w-0 space-y-3">
          <details open className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-3">
            <summary className="cursor-pointer text-sm font-semibold text-[var(--color-text-primary)]">{t('studio.queueTitle')} · {jobs.length}</summary>
            {jobs.length === 0 ? (
              <EmptyState icon="queue_music" title={t('studio.queueEmpty')} />
            ) : (
              <div className="space-y-2">
                {jobs.map((job) => (
                  <div
                    key={job.id}
                    className="rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-2.5"
                  >
                    <div className="flex items-start gap-2">
                      <span
                        className={`material-symbols-outlined text-[18px] ${STATUS_COLOR[job.status]} ${
                          job.status === 'running' ? 'animate-spin' : ''
                        }`}
                      >
                        {STATUS_ICON[job.status]}
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-xs font-medium text-[var(--color-text-primary)]" title={job.prompt}>
                          {job.title || job.prompt}
                        </div>
                        <div className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[10px] text-[var(--color-text-tertiary)]">
                          <span>{t(`studio.surface.${job.surface}` as TranslationKey)}</span>
                          <span>{t(`studio.status.${job.status}` as TranslationKey)}</span>
                          {job.model && <span className="truncate">{job.model}</span>}
                          <span className="ml-auto">{formatRelativeTime(job.createdAt, undefined, 'minute')}</span>
                        </div>
                        {job.error && (
                          <p className="mt-1 text-[11px] leading-relaxed text-[var(--color-error)] [overflow-wrap:anywhere]">
                            {job.error}
                          </p>
                        )}
                        {job.note && (
                          <p className="mt-1 text-[11px] leading-relaxed text-[var(--color-text-tertiary)]">{job.note}</p>
                        )}
                        {job.status === 'succeeded' && job.itemIds.length > 0 && (
                          <div className="mt-2 flex flex-wrap gap-1.5">
                            {job.itemIds.map((itemId, index) => (
                              <button
                                key={itemId}
                                type="button"
                                onClick={() => openItem(itemId)}
                                className="rounded-full border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-0.5 text-[10px] font-medium text-[var(--color-brand)] hover:bg-[var(--color-surface-hover)]"
                              >
                                {t('studio.openResult', { n: index + 1 })}
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                      <button
                        type="button"
                        onClick={() => void dismiss(job)}
                        title={job.status === 'running' ? t('common.stop') : t('studio.remove')}
                        aria-label={job.status === 'running' ? t('common.stop') : t('studio.remove')}
                        className="flex h-6 w-6 flex-shrink-0 items-center justify-center rounded text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
                      >
                        <span className="material-symbols-outlined text-[15px]">
                          {job.status === 'running' ? 'stop_circle' : 'close'}
                        </span>
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </details>
        </aside>
      </div>
    </div>
  )
}
