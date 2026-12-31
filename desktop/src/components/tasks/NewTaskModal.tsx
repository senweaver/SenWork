// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { useTaskStore } from '../../stores/taskStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useTabStore } from '../../stores/tabStore'
import { useAdapterStore } from '../../stores/adapterStore'
import { useUIStore } from '../../stores/uiStore'
import { Modal } from '../shared/Modal'
import { Input } from '../shared/Input'
import { Button } from '../shared/Button'
import { PromptEditor } from './PromptEditor'
import { ScheduleForm, buildTriggerPayload, createDefaultScheduleDraft, scheduleDraftError, scheduleDraftFromTask, type ScheduleDraft } from './ScheduleForm'
import { useTranslation } from '../../i18n'
import { getRecordingSteps } from '../../api/computer'
import type { PermissionMode } from '../../types/settings'
import type { CodingModeId } from '../../types/codingMode'
import { DEFAULT_CODING_MODE } from '../../types/codingMode'
import type { ComputerTaskSpec, CreateTaskInput, CronTask, TaskPriority, TaskType } from '../../types/task'
import type { TaskTemplate } from '../../lib/taskTemplates'

type Props = {
  open: boolean
  onClose: () => void
  editTask?: CronTask
  template?: TaskTemplate | null
  initialComputer?: { name: string; recording: string }
}

const FIELD_CLASS =
  'h-9 px-3 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] text-xs text-[var(--color-text-primary)] outline-none focus:border-[var(--color-border-focus)]'

function Field({
  label,
  hint,
  required,
  children,
}: {
  label?: string
  hint?: string
  required?: boolean
  children: ReactNode
}) {
  return (
    <div className="flex flex-col gap-1.5">
      {label && (
        <label className="text-xs font-medium text-[var(--color-text-primary)]">
          {label}
          {required && <span className="ml-0.5 text-[var(--color-error)]">*</span>}
        </label>
      )}
      {children}
      {hint && <span className="text-xs text-[var(--color-text-tertiary)]">{hint}</span>}
    </div>
  )
}

function Section({ title, description, children }: { title: string; description?: string; children: ReactNode }) {
  return (
    <section className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-3.5">
      <div className="mb-3">
        <h3 className="text-xs font-semibold text-[var(--color-text-primary)]">{title}</h3>
        {description && <p className="mt-0.5 text-xs text-[var(--color-text-tertiary)]">{description}</p>}
      </div>
      <div className="flex flex-col gap-3">{children}</div>
    </section>
  )
}

export function NewTaskModal({ open, onClose, editTask, template, initialComputer }: Props) {
  const t = useTranslation()
  const createTask = useTaskStore((s) => s.createTask)
  const updateTask = useTaskStore((s) => s.updateTask)
  const tasks = useTaskStore((s) => s.tasks)
  const addToast = useUIStore((s) => s.addToast)
  const sessions = useSessionStore((s) => s.sessions)
  const activeTabId = useTabStore((s) => s.activeTabId)
  const activeSession = sessions.find((s) => s.id === activeTabId)
  const defaultWorkDir = activeSession?.workDir || ''
  const adapterConfig = useAdapterStore((s) => s.config)
  const fetchConfig = useAdapterStore((s) => s.fetchConfig)

  useEffect(() => {
    if (open) fetchConfig()
  }, [open, fetchConfig])

  const isFeishuConfigured = !!(adapterConfig.feishu?.appId && adapterConfig.feishu?.appSecret
    && ((adapterConfig.feishu?.pairedUsers?.length ?? 0) > 0 || (adapterConfig.feishu?.allowedUsers?.length ?? 0) > 0))
  const isTelegramConfigured = !!(adapterConfig.telegram?.botToken
    && ((adapterConfig.telegram?.pairedUsers?.length ?? 0) > 0 || (adapterConfig.telegram?.allowedUsers?.length ?? 0) > 0))

  const isEdit = !!editTask
  const initialType: TaskType = editTask?.type === 'computer' || editTask?.computer
    ? 'computer'
    : editTask?.type === 'shell'
      ? 'shell'
      : initialComputer
        ? 'computer'
        : 'agent'

  const [name, setName] = useState(() => {
    if (editTask) return editTask.name || ''
    if (template) return t(template.nameKey)
    return initialComputer?.name || ''
  })
  const [description, setDescription] = useState(() => {
    if (editTask) return editTask.description || ''
    if (template) return t(template.descriptionKey)
    return ''
  })
  const [taskType, setTaskType] = useState<TaskType>(initialType)
  const [prompt, setPrompt] = useState(() => {
    if (editTask) return editTask.prompt || ''
    if (template) return t(template.promptKey)
    return ''
  })
  const [command, setCommand] = useState(editTask?.command || '')
  const [model, setModel] = useState(editTask?.model || '')
  const [permissionMode, setPermissionMode] = useState<PermissionMode>((editTask?.permissionMode as PermissionMode) || 'askEveryTime')
  const [codingMode, setCodingMode] = useState<CodingModeId>((editTask?.codingMode as CodingModeId) ?? DEFAULT_CODING_MODE)
  const [folderPath, setFolderPath] = useState(editTask?.folderPath || defaultWorkDir)
  const [useWorktree, setUseWorktree] = useState(editTask?.useWorktree || false)
  const [notifyEnabled, setNotifyEnabled] = useState(editTask?.notification?.enabled || false)
  const [notifyChannels, setNotifyChannels] = useState<('telegram' | 'feishu')[]>(editTask?.notification?.channels || [])
  const [priority, setPriority] = useState<TaskPriority>(editTask?.priority ?? 'normal')
  const [permanent, setPermanent] = useState(editTask?.permanent ?? true)
  const [maxDurationMinutes, setMaxDurationMinutes] = useState(
    editTask?.maxDurationMs ? Math.max(0, Math.round(editTask.maxDurationMs / 60000)) : 0,
  )
  const [allowedToolsText, setAllowedToolsText] = useState((editTask?.allowedTools || []).join(', '))
  const [scheduleDraft, setScheduleDraft] = useState<ScheduleDraft>(() => {
    if (editTask) return scheduleDraftFromTask(editTask)
    const base = createDefaultScheduleDraft()
    if (template?.schedule) return { ...base, ...template.schedule }
    return base
  })

  const [computerMode, setComputerMode] = useState<'replay' | 'agent'>(editTask?.computer?.mode ?? 'replay')
  const [computerRecording, setComputerRecording] = useState(editTask?.computer?.recording || initialComputer?.recording || '')
  const [computerTask, setComputerTask] = useState(editTask?.computer?.task || '')
  const [computerSmart, setComputerSmart] = useState(editTask?.computer?.smart ?? true)
  const [computerValues, setComputerValues] = useState<Record<string, string>>(editTask?.computer?.values || {})
  const [extraParams, setExtraParams] = useState<Array<{ key: string; value: string }>>(() =>
    Object.entries(editTask?.computer?.values || {}).map(([key, value]) => ({ key, value })),
  )
  const [loopCount, setLoopCount] = useState(Math.max(1, editTask?.computer?.loop_count || 1))
  const [loopIntervalSec, setLoopIntervalSec] = useState(
    editTask?.computer?.interval_ms ? Math.round(editTask.computer.interval_ms / 1000) : 0,
  )
  const [maxSteps, setMaxSteps] = useState(editTask?.computer?.max_steps ?? 0)
  const [stepDelaySec, setStepDelaySec] = useState(
    editTask?.computer?.step_delay_ms ? Math.round(editTask.computer.step_delay_ms / 1000) : 0,
  )
  const [recordingParameters, setRecordingParameters] = useState<Array<{ id: string; label?: string; defaultValue: string }>>([])

  const [isSubmitting, setIsSubmitting] = useState(false)
  const [submitError, setSubmitError] = useState<string | null>(null)

  useEffect(() => {
    if (!open || taskType !== 'computer' || computerMode !== 'replay') {
      setRecordingParameters([])
      return
    }
    const recording = computerRecording.trim()
    if (!recording) {
      setRecordingParameters([])
      return
    }
    let alive = true
    const timer = globalThis.setTimeout(() => {
      void getRecordingSteps(recording)
        .then((res) => {
          if (!alive) return
          const list = (res.parameters ?? []).map((item) => ({
            id: item.id,
            label: item.label,
            defaultValue: item.defaultValue,
          }))
          setRecordingParameters(list)
          setComputerValues((prev) => {
            const next = { ...prev }
            for (const parameter of list) {
              if (next[parameter.id] === undefined) next[parameter.id] = parameter.defaultValue
            }
            return next
          })
        })
        .catch(() => {
          if (alive) setRecordingParameters([])
        })
    }, 450)
    return () => {
      alive = false
      globalThis.clearTimeout(timer)
    }
  }, [open, taskType, computerMode, computerRecording])

  const recordingParameterIds = useMemo(
    () => new Set(recordingParameters.map((item) => item.id)),
    [recordingParameters],
  )

  useEffect(() => {
    if (recordingParameterIds.size === 0) return
    setExtraParams((prev) => {
      const filtered = prev.filter((row) => !recordingParameterIds.has(row.key.trim()))
      return filtered.length === prev.length ? prev : filtered
    })
  }, [recordingParameterIds])

  const scheduleError = scheduleDraftError(scheduleDraft)
  const duplicateComputer = taskType === 'computer'
    && computerMode === 'replay'
    && computerRecording.trim().length > 0
    && tasks.some((task) =>
      task.id !== editTask?.id
      && task.type === 'computer'
      && task.computer?.mode === 'replay'
      && (task.computer?.recording || '').trim() === computerRecording.trim(),
    )
  const computerValid = taskType !== 'computer'
    ? true
    : computerMode === 'replay'
      ? computerRecording.trim().length > 0
      : computerTask.trim().length > 0
  const contentValid = taskType === 'agent'
    ? prompt.trim().length > 0
    : taskType === 'shell'
      ? command.trim().length > 0
      : computerValid
  const canSubmit = !!name.trim() && contentValid && !scheduleError

  const buildComputerSpec = (): ComputerTaskSpec | null => {
    if (computerMode === 'replay') {
      if (!computerRecording.trim()) return null
      const values: Record<string, string> = {}
      for (const parameter of recordingParameters) {
        const value = (computerValues[parameter.id] ?? '').trim()
        if (value) values[parameter.id] = value
      }
      for (const entry of extraParams) {
        const key = entry.key.trim()
        const value = entry.value.trim()
        if (key && value && !recordingParameterIds.has(key)) values[key] = value
      }
      return {
        mode: 'replay',
        recording: computerRecording.trim(),
        smart: computerSmart,
        ...(Object.keys(values).length > 0 ? { values } : {}),
        ...(loopCount > 1 ? { loop_count: Math.min(100, loopCount) } : {}),
        ...(loopIntervalSec > 0 ? { interval_ms: Math.min(3600, loopIntervalSec) * 1000 } : {}),
        ...(maxSteps > 0 ? { max_steps: maxSteps } : {}),
        ...(stepDelaySec > 0 ? { step_delay_ms: stepDelaySec * 1000 } : {}),
      }
    }
    if (!computerTask.trim()) return null
    return { mode: 'agent', task: computerTask.trim() }
  }

  const handleSubmit = async () => {
    if (!canSubmit || isSubmitting) return
    if (scheduleError) {
      setSubmitError(
        scheduleError === 'invalidCron'
          ? t('newTask.invalidCron')
          : scheduleError === 'invalidDays'
            ? t('tasks.schedule.invalidDays')
            : scheduleError === 'invalidInterval'
              ? t('tasks.schedule.invalidInterval')
              : scheduleError === 'invalidIdle'
                ? t('tasks.schedule.invalidIdle')
                : t('tasks.schedule.invalidRunAt'),
      )
      return
    }
    if (taskType === 'computer' && !computerValid) {
      setSubmitError(t('computerUse.schedule.recordingRequired'))
      return
    }
    setIsSubmitting(true)
    setSubmitError(null)
    try {
      const trigger = buildTriggerPayload(scheduleDraft)
      const allowedTools = allowedToolsText
        .split(/[\s,]+/)
        .map((item) => item.trim())
        .filter(Boolean)
      const notification = notifyEnabled && notifyChannels.length > 0
        ? { enabled: true as const, channels: notifyChannels }
        : null
      const base = {
        name: name.trim(),
        description: description.trim(),
        model: taskType === 'agent' ? model.trim() : undefined,
        permissionMode: taskType === 'agent' ? permissionMode : undefined,
        codingMode: taskType === 'agent' ? codingMode : undefined,
        folderPath: taskType === 'agent' ? folderPath.trim() : undefined,
        useWorktree: taskType === 'agent' ? useWorktree : undefined,
        notification: taskType === 'agent' ? notification : null,
        priority,
        permanent: scheduleDraft.triggerType === 'once' ? permanent : true,
        maxDurationMs: maxDurationMinutes > 0 ? maxDurationMinutes * 60_000 : 0,
        allowedTools,
        requireIdleMs: trigger.requireIdleMs ?? 0,
      }

      let payload: Record<string, unknown>
      if (taskType === 'computer') {
        const spec = buildComputerSpec()
        if (!spec) {
          setSubmitError(t('computerUse.schedule.recordingRequired'))
          return
        }
        payload = {
          ...base,
          type: 'computer',
          computer: spec,
          prompt: undefined,
          command: undefined,
          ...trigger,
        }
      } else if (taskType === 'shell') {
        payload = {
          ...base,
          type: 'shell',
          command: command.trim(),
          prompt: undefined,
          ...trigger,
        }
      } else {
        payload = {
          ...base,
          type: 'agent',
          prompt: prompt.trim(),
          command: undefined,
          ...trigger,
        }
      }

      if (isEdit && editTask) {
        await updateTask(editTask.id, payload as Partial<CronTask>)
        addToast({ type: 'success', message: t('tasks.updatedToast') })
      } else {
        await createTask({
          ...(payload as unknown as CreateTaskInput),
          enabled: true,
          recurring: trigger.triggerType !== 'session_end' && trigger.triggerType !== 'once',
        })
        addToast({ type: 'success', message: t('tasks.createdToast') })
      }
      onClose()
    } catch (err) {
      setSubmitError(err instanceof Error ? err.message : String(err))
    } finally {
      setIsSubmitting(false)
    }
  }

  const typeOptions: Array<{ value: TaskType; label: string; icon: string }> = [
    { value: 'agent', label: t('tasks.type.agent'), icon: 'smart_toy' },
    { value: 'shell', label: t('tasks.type.shell'), icon: 'terminal' },
    { value: 'computer', label: t('tasks.type.computer'), icon: 'computer' },
  ]

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={isEdit ? t('tasks.editTitle') : t('newTask.title')}
      titleClassName="text-sm font-semibold text-[var(--color-text-primary)]"
      width={680}
      bodyClassName="!py-3"
      footer={
        <>
          <Button size="sm" variant="secondary" onClick={onClose}>{t('common.cancel')}</Button>
          <Button size="sm" onClick={() => void handleSubmit()} disabled={!canSubmit} loading={isSubmitting}>
            {isEdit ? t('tasks.saveChanges') : t('newTask.create')}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Input
          size="sm"
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder={t('newTask.namePlaceholder')}
          label={t('newTask.name')}
          required
        />

        {!isEdit && (
          <div className="flex flex-wrap items-center gap-2">
            {typeOptions.map((opt) => (
              <button
                key={opt.value}
                type="button"
                onClick={() => setTaskType(opt.value)}
                className={`inline-flex h-8 items-center gap-1.5 rounded-lg border px-3 text-xs font-medium transition-colors ${
                  taskType === opt.value
                    ? 'border-[var(--color-brand)] bg-[var(--color-brand)] text-[var(--color-on-primary)]'
                    : 'border-[var(--color-border)] bg-[var(--color-surface)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
                }`}
              >
                <span className="material-symbols-outlined text-[14px]">{opt.icon}</span>
                {opt.label}
              </button>
            ))}
          </div>
        )}

        <Section title={t('newTask.sectionContent')} description={t('newTask.localWarning')}>
          {taskType === 'agent' && (
            <>
              <Input
                size="sm"
                label={t('newTask.description')}
                value={description}
                onChange={(e) => setDescription(e.target.value)}
                placeholder={t('newTask.descPlaceholder')}
              />
              <Field label={t('newTask.prompt')} required>
                <PromptEditor
                  value={prompt}
                  onChange={setPrompt}
                  placeholder={t('newTask.promptPlaceholder')}
                  codingMode={codingMode}
                  onCodingModeChange={setCodingMode}
                  permissionMode={permissionMode}
                  onPermissionModeChange={setPermissionMode}
                  modelId={model}
                  onModelChange={setModel}
                  folderPath={folderPath}
                  onFolderPathChange={setFolderPath}
                  useWorktree={useWorktree}
                  onUseWorktreeChange={setUseWorktree}
                  requireRiskAcknowledgement
                />
              </Field>
            </>
          )}

          {taskType === 'shell' && (
            <Field label={t('tasks.shellCommand')} required hint={t('tasks.shellCommandHint')}>
              <textarea
                value={command}
                onChange={(e) => setCommand(e.target.value)}
                rows={4}
                placeholder={t('tasks.shellCommandPlaceholder')}
                className="w-full resize-y rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-3 py-2 font-[var(--font-mono)] text-xs leading-relaxed text-[var(--color-text-primary)] outline-none focus:border-[var(--color-border-focus)]"
              />
            </Field>
          )}

          {taskType === 'computer' && (
            <>
              <Field label={t('computerUse.schedule.mode')}>
                <div className="flex gap-2">
                  {(['replay', 'agent'] as const).map((mode) => (
                    <button
                      key={mode}
                      type="button"
                      onClick={() => setComputerMode(mode)}
                      className={`inline-flex h-8 items-center gap-1.5 rounded-lg border px-3 text-xs font-medium transition-colors ${
                        computerMode === mode
                          ? 'border-[var(--color-brand)] bg-[var(--color-brand)] text-[var(--color-on-primary)]'
                          : 'border-[var(--color-border)] bg-[var(--color-surface)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
                      }`}
                    >
                      <span className="material-symbols-outlined text-[14px]">
                        {mode === 'replay' ? 'replay' : 'smart_toy'}
                      </span>
                      {mode === 'replay' ? t('computerUse.schedule.modeReplay') : t('computerUse.schedule.modeAgent')}
                    </button>
                  ))}
                </div>
              </Field>
              {computerMode === 'replay' ? (
                <>
                  <Field label={t('computerUse.schedule.recording')} required>
                    <input
                      type="text"
                      value={computerRecording}
                      onChange={(e) => setComputerRecording(e.target.value)}
                      className={`${FIELD_CLASS} w-full`}
                    />
                  </Field>
                  {duplicateComputer && (
                    <div className="flex items-center gap-2 rounded-lg border border-[var(--color-warning)]/35 bg-[var(--color-warning)]/10 px-3 py-2 text-xs text-[var(--color-warning)]">
                      <span className="material-symbols-outlined text-[14px]">warning</span>
                      {t('tasks.computer.duplicateWarning')}
                    </div>
                  )}
                  {recordingParameters.length > 0 && (
                    <div className="flex flex-col gap-2 rounded-lg border border-[var(--color-border)] p-2.5">
                      <div className="text-[10px] font-semibold uppercase tracking-wide text-[var(--color-text-tertiary)]">
                        {t('computerUse.skills.parameters')}
                      </div>
                      {recordingParameters.map((parameter) => (
                        <label key={parameter.id} className="flex items-center gap-2 text-xs text-[var(--color-text-secondary)]">
                          <span className="w-28 shrink-0 truncate" title={parameter.id}>
                            {parameter.label || parameter.id}
                          </span>
                          <input
                            type="text"
                            value={computerValues[parameter.id] ?? ''}
                            onChange={(e) => setComputerValues((prev) => ({ ...prev, [parameter.id]: e.target.value }))}
                            className={`${FIELD_CLASS} min-w-0 flex-1`}
                          />
                        </label>
                      ))}
                    </div>
                  )}
                  <div className="flex flex-col gap-2">
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-medium text-[var(--color-text-primary)]">{t('tasks.computer.extraParams')}</span>
                      <button
                        type="button"
                        onClick={() => setExtraParams((prev) => [...prev, { key: '', value: '' }])}
                        className="text-xs font-medium text-[var(--color-brand)] hover:opacity-80"
                      >
                        {t('tasks.computer.addParam')}
                      </button>
                    </div>
                    {extraParams.map((entry, index) => (
                      <div key={index} className="flex items-center gap-2">
                        <input
                          type="text"
                          value={entry.key}
                          onChange={(e) => setExtraParams((prev) => prev.map((row, idx) => idx === index ? { ...row, key: e.target.value } : row))}
                          placeholder={t('tasks.computer.paramKey')}
                          className={`${FIELD_CLASS} w-36`}
                        />
                        <input
                          type="text"
                          value={entry.value}
                          onChange={(e) => setExtraParams((prev) => prev.map((row, idx) => idx === index ? { ...row, value: e.target.value } : row))}
                          placeholder={t('tasks.computer.paramValue')}
                          className={`${FIELD_CLASS} min-w-0 flex-1`}
                        />
                        <button
                          type="button"
                          onClick={() => setExtraParams((prev) => prev.filter((_, idx) => idx !== index))}
                          className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)] hover:text-[var(--color-error)]"
                        >
                          delete
                        </button>
                      </div>
                    ))}
                  </div>
                  <div className="flex flex-wrap items-center gap-3">
                    <label className="flex items-center gap-1.5 text-xs text-[var(--color-text-primary)]" title={t('computerUse.skills.smartReplayHint')}>
                      <input
                        type="checkbox"
                        checked={computerSmart}
                        onChange={(e) => setComputerSmart(e.target.checked)}
                        className="accent-[var(--color-brand)]"
                      />
                      {t('computerUse.schedule.smart')}
                    </label>
                    <label className="flex items-center gap-1.5 text-xs text-[var(--color-text-secondary)]">
                      {t('computerUse.stepEditor.loopCount')}
                      <input
                        type="number"
                        min={1}
                        max={100}
                        value={loopCount}
                        onChange={(e) => setLoopCount(Math.min(100, Math.max(1, Number(e.target.value) || 1)))}
                        className={`${FIELD_CLASS} w-16`}
                      />
                    </label>
                    <label className="flex items-center gap-1.5 text-xs text-[var(--color-text-secondary)]">
                      {t('computerUse.stepEditor.loopInterval')}
                      <input
                        type="number"
                        min={0}
                        max={3600}
                        value={loopIntervalSec}
                        onChange={(e) => setLoopIntervalSec(Math.min(3600, Math.max(0, Number(e.target.value) || 0)))}
                        className={`${FIELD_CLASS} w-20`}
                      />
                    </label>
                    <label className="flex items-center gap-1.5 text-xs text-[var(--color-text-secondary)]">
                      {t('tasks.computer.maxSteps')}
                      <input
                        type="number"
                        min={0}
                        value={maxSteps}
                        onChange={(e) => setMaxSteps(Math.max(0, Number(e.target.value) || 0))}
                        className={`${FIELD_CLASS} w-20`}
                      />
                    </label>
                    <label className="flex items-center gap-1.5 text-xs text-[var(--color-text-secondary)]">
                      {t('tasks.computer.stepDelay')}
                      <input
                        type="number"
                        min={0}
                        value={stepDelaySec}
                        onChange={(e) => setStepDelaySec(Math.max(0, Number(e.target.value) || 0))}
                        className={`${FIELD_CLASS} w-20`}
                      />
                    </label>
                  </div>
                </>
              ) : (
                <Field label={t('computerUse.schedule.task')} required>
                  <textarea
                    value={computerTask}
                    onChange={(e) => setComputerTask(e.target.value)}
                    rows={4}
                    placeholder={t('computerUse.schedule.taskPlaceholder')}
                    className="w-full resize-y rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-3 py-2 text-xs leading-relaxed text-[var(--color-text-primary)] outline-none focus:border-[var(--color-border-focus)]"
                  />
                </Field>
              )}
            </>
          )}
        </Section>

        <Section title={t('newTask.sectionTrigger')}>
          <ScheduleForm draft={scheduleDraft} onChange={setScheduleDraft} />
        </Section>

        <Section title={t('newTask.sectionRun')}>
          <div className="grid gap-3 sm:grid-cols-3">
            <Field label={t('automations.priority.label')}>
              <select
                value={priority}
                onChange={(e) => setPriority(e.target.value as TaskPriority)}
                className={`${FIELD_CLASS} w-full`}
              >
                <option value="high">{t('automations.priority.high')}</option>
                <option value="normal">{t('automations.priority.normal')}</option>
                <option value="low">{t('automations.priority.low')}</option>
              </select>
            </Field>
            <Field label={t('tasks.expiry.label')}>
              <select
                value={scheduleDraft.triggerType === 'once' && !permanent ? 'delete' : 'forever'}
                onChange={(e) => setPermanent(e.target.value === 'forever')}
                className={`${FIELD_CLASS} w-full`}
              >
                <option value="forever">{t('tasks.expiry.forever')}</option>
                <option value="delete" disabled={scheduleDraft.triggerType !== 'once'}>
                  {t('tasks.expiry.deleteAfterRun')}
                </option>
              </select>
            </Field>
            <Field label={t('automations.maxDuration')} hint={t('automations.maxDurationHint')}>
              <input
                type="number"
                min={0}
                value={maxDurationMinutes}
                onChange={(e) => setMaxDurationMinutes(Math.max(0, Number(e.target.value) || 0))}
                className={`${FIELD_CLASS} w-full`}
              />
            </Field>
          </div>

          {taskType === 'agent' && (
            <>
              <Field label={t('tasks.allowedTools')} hint={t('tasks.allowedToolsHint')}>
                <input
                  type="text"
                  value={allowedToolsText}
                  onChange={(e) => setAllowedToolsText(e.target.value)}
                  placeholder="file_read, shell, web_search"
                  className={`${FIELD_CLASS} w-full font-[var(--font-mono)]`}
                />
              </Field>
              <label className="flex items-center justify-between gap-3 rounded-lg border border-[var(--color-border)] px-3 py-2.5">
                <div>
                  <div className="text-xs font-medium text-[var(--color-text-primary)]">{t('promptEditor.worktree')}</div>
                  <div className="mt-0.5 text-xs text-[var(--color-text-tertiary)]">{t('tasks.worktreeHint')}</div>
                </div>
                <input
                  type="checkbox"
                  checked={useWorktree}
                  onChange={(e) => setUseWorktree(e.target.checked)}
                  className="h-4 w-4 accent-[var(--color-brand)]"
                />
              </label>
            </>
          )}

          {taskType === 'agent' && (
          <div className="flex flex-col gap-2">
            <label className="flex items-center justify-between gap-3 rounded-lg border border-[var(--color-border)] px-3 py-2.5">
              <div className="min-w-0 flex-1">
                <div className="text-xs font-medium text-[var(--color-text-primary)]">{t('newTask.notifyOnComplete')}</div>
                <div className="mt-0.5 text-xs text-[var(--color-text-tertiary)]">{t('newTask.notifyHint')}</div>
              </div>
              <input
                type="checkbox"
                checked={notifyEnabled}
                onChange={(e) => setNotifyEnabled(e.target.checked)}
                className="h-4 w-4 accent-[var(--color-brand)]"
              />
            </label>
            {notifyEnabled && (
              <div className="flex flex-col gap-2">
                <div className="flex flex-wrap items-center gap-2">
                  <label className={`flex items-center justify-between gap-2 rounded-lg border border-[var(--color-border)] px-2.5 py-1.5 ${isFeishuConfigured ? 'cursor-pointer' : 'cursor-not-allowed opacity-60'}`}>
                    <span className="text-xs text-[var(--color-text-primary)]">{t('settings.adapters.feishu')}</span>
                    <input
                      type="checkbox"
                      checked={notifyChannels.includes('feishu')}
                      disabled={!isFeishuConfigured}
                      onChange={(e) => {
                        setNotifyChannels((prev) =>
                          e.target.checked ? [...prev, 'feishu'] : prev.filter((c) => c !== 'feishu'),
                        )
                      }}
                      className="h-4 w-4 accent-[var(--color-brand)]"
                    />
                  </label>
                  {!isFeishuConfigured && (
                    <span className="text-xs text-[var(--color-warning)]">{t('newTask.notConfigured')}</span>
                  )}
                  <label className={`flex items-center justify-between gap-2 rounded-lg border border-[var(--color-border)] px-2.5 py-1.5 ${isTelegramConfigured ? 'cursor-pointer' : 'cursor-not-allowed opacity-60'}`}>
                    <span className="text-xs text-[var(--color-text-primary)]">{t('settings.adapters.telegram')}</span>
                    <input
                      type="checkbox"
                      checked={notifyChannels.includes('telegram')}
                      disabled={!isTelegramConfigured}
                      onChange={(e) => {
                        setNotifyChannels((prev) =>
                          e.target.checked ? [...prev, 'telegram'] : prev.filter((c) => c !== 'telegram'),
                        )
                      }}
                      className="h-4 w-4 accent-[var(--color-brand)]"
                    />
                  </label>
                  {!isTelegramConfigured && (
                    <span className="text-xs text-[var(--color-warning)]">{t('newTask.notConfigured')}</span>
                  )}
                </div>
                {!isFeishuConfigured && !isTelegramConfigured && (
                  <p className="text-xs text-[var(--color-warning)]">
                    <span className="material-symbols-outlined mr-1 align-middle text-[12px]">warning</span>
                    {t('newTask.noChannelConfigured')}
                  </p>
                )}
              </div>
            )}
          </div>
          )}
        </Section>

        {submitError && (
          <div className="flex items-start gap-2 rounded-lg border border-[var(--color-error)]/30 bg-[var(--color-error)]/10 px-3 py-2 text-xs text-[var(--color-error)]">
            <span className="material-symbols-outlined text-[14px]">error</span>
            <span className="whitespace-pre-wrap">{submitError}</span>
          </div>
        )}
      </div>
    </Modal>
  )
}
