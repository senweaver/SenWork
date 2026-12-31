// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useState, useSyncExternalStore } from 'react'
import type { ReactNode } from 'react'
import { useShallow } from 'zustand/react/shallow'
import { useTranslation } from '../i18n'
import type { TranslationKey } from '../i18n'
import { CredentialsSettings } from './CredentialsSettings'
import { HooksSettings } from './HooksSettings'
import { useApprovalRulesStore } from '../stores/approvalRulesStore'
import { useTabStore } from '../stores/tabStore'
import { useSessionStore } from '../stores/sessionStore'
import { useUIStore } from '../stores/uiStore'
import {
  APPROVAL_RULES_UPDATED_EVENT,
  approvalRulesApi,
  getApprovalRuleListingMeta,
  subscribeApprovalRuleListingMeta,
} from '../api/approvalRules'
import type {
  ApprovalRule,
  ApprovalRuleDecision,
  ApprovalRuleScope,
} from '../api/approvalRules'

type SubTab = 'credentials' | 'hooks' | 'approvalRules'

const DECISIONS: ApprovalRuleDecision[] = ['allow', 'ask', 'deny']

const TOOL_SUGGESTIONS = [
  '*',
  'shell',
  'powershell',
  'file_write',
  'file_edit',
  'apply_edit',
  'patch_apply',
  'glob_edit',
  'delete_path',
  'move_path',
  'copy_path',
]

const DECISION_LABEL: Record<ApprovalRuleDecision, TranslationKey> = {
  allow: 'settings.approvalRules.decision.allow',
  ask: 'settings.approvalRules.decision.ask',
  deny: 'settings.approvalRules.decision.deny',
}

const DECISION_STYLE: Record<ApprovalRuleDecision, string> = {
  allow: 'bg-[var(--color-success)]/12 text-[var(--color-success)]',
  ask: 'bg-[var(--color-warning)]/15 text-[var(--color-warning)]',
  deny: 'bg-[var(--color-error)]/12 text-[var(--color-error)]',
}

type RuleUpdateHandler = (
  id: string,
  patch: { pattern?: string; decision?: ApprovalRuleDecision },
) => Promise<boolean>

type RuleRemoveHandler = (id: string) => Promise<boolean>

const SESSION_KEY_PREFIX = 'gw_'

function normalizeSessionKey(raw: string): string {
  const trimmed = raw.trim()
  return trimmed.startsWith(SESSION_KEY_PREFIX)
    ? trimmed.slice(SESSION_KEY_PREFIX.length)
    : trimmed
}

export function SecuritySettings() {
  const t = useTranslation()
  const [tab, setTab] = useState<SubTab>('credentials')

  return (
    <div className="space-y-4">
      <div>
        <h2 className="text-base font-semibold text-[var(--color-text-primary)]">
          {t('settings.securityTab.title')}
        </h2>
        <p className="text-xs text-[var(--color-text-secondary)] mt-1">
          {t('settings.securityTab.description')}
        </p>
      </div>

      <div className="flex items-center gap-1 border-b border-[var(--color-border)]">
        <SubTabButton
          active={tab === 'credentials'}
          onClick={() => setTab('credentials')}
          icon="key"
          label={t('settings.securityTab.subtabCredentials')}
        />
        <SubTabButton
          active={tab === 'hooks'}
          onClick={() => setTab('hooks')}
          icon="webhook"
          label={t('settings.securityTab.subtabHooks')}
        />
        <SubTabButton
          active={tab === 'approvalRules'}
          onClick={() => setTab('approvalRules')}
          icon="rule"
          label={t('settings.approvalRules.tab')}
        />
      </div>

      {tab === 'credentials' && <CredentialsSettings />}
      {tab === 'hooks' && <HooksSettings />}
      {tab === 'approvalRules' && <ApprovalRulesSettings />}
    </div>
  )
}

function formatCreatedAt(value: ApprovalRule['createdAt']): string {
  if (value === null || value === '') return ''
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return typeof value === 'string' ? value : ''
  return date.toLocaleString()
}

function ApprovalRulesSettings() {
  const t = useTranslation()
  const activeTabId = useTabStore((s) => s.activeTabId)
  const workspace = useSessionStore((s) =>
    activeTabId
      ? s.sessions.find((entry) => entry.id === activeTabId)?.workDir?.trim() || null
      : null,
  )
  const view = useApprovalRulesStore(
    useShallow((s) => ({
      rules: s.rules,
      loading: s.loading,
      loaded: s.loaded,
      error: s.error,
      busyIds: s.busyIds,
      creating: s.creating,
    })),
  )
  const load = useApprovalRulesStore((s) => s.load)
  const refresh = useApprovalRulesStore((s) => s.refresh)
  const createRule = useApprovalRulesStore((s) => s.createRule)
  const updateRule = useApprovalRulesStore((s) => s.updateRule)
  const removeRule = useApprovalRulesStore((s) => s.removeRule)
  const clearError = useApprovalRulesStore((s) => s.clearError)

  const addToast = useUIStore((s) => s.addToast)
  const sessionTitles = useSessionStore(
    useShallow((s) => {
      const titles: Record<string, string> = {}
      for (const entry of s.sessions) {
        if (entry.title) titles[entry.id] = entry.title
      }
      return titles
    }),
  )
  const listingMeta = useSyncExternalStore(
    subscribeApprovalRuleListingMeta,
    getApprovalRuleListingMeta,
  )
  const meta = listingMeta && listingMeta.workspace === workspace ? listingMeta : null

  const [tool, setTool] = useState('')
  const [pattern, setPattern] = useState('')
  const [decision, setDecision] = useState<ApprovalRuleDecision>('allow')
  const [scope, setScope] = useState<ApprovalRuleScope>(workspace ? 'project' : 'global')
  const [trusting, setTrusting] = useState(false)
  const [trustError, setTrustError] = useState<string | null>(null)

  useEffect(() => {
    void load(workspace)
  }, [load, workspace])

  useEffect(() => {
    const onRulesUpdated = () => {
      void refresh()
    }
    window.addEventListener(APPROVAL_RULES_UPDATED_EVENT, onRulesUpdated)
    return () => window.removeEventListener(APPROVAL_RULES_UPDATED_EVENT, onRulesUpdated)
  }, [refresh])

  useEffect(() => {
    if (!workspace && scope === 'project') setScope('global')
  }, [workspace, scope])

  const projectRules = view.rules.filter((r) => r.scope === 'project')
  const globalRules = view.rules.filter((r) => r.scope === 'global')
  const untrustedCount = projectRules.filter((r) => !r.active).length
  const projectTrusted = meta ? meta.projectTrusted && untrustedCount === 0 : untrustedCount === 0
  const showTrustedBadge =
    Boolean(workspace) && projectTrusted && projectRules.some((r) => r.decision === 'allow')
  const activeSessionKey = activeTabId ? normalizeSessionKey(activeTabId) : null
  const sessionRules = view.rules.filter((r) => r.scope === 'session')
  const currentSessionRules = sessionRules.filter(
    (r) =>
      !r.sessionKey ||
      (activeSessionKey !== null && normalizeSessionKey(r.sessionKey) === activeSessionKey),
  )
  const otherSessionRules = sessionRules.filter((r) => !currentSessionRules.includes(r))
  const sessionOwnerLabel = (rule: ApprovalRule): string | undefined => {
    if (!rule.sessionKey) return undefined
    const key = normalizeSessionKey(rule.sessionKey)
    return t('settings.approvalRules.sessionOwner', {
      session: sessionTitles[key] ?? sessionTitles[rule.sessionKey] ?? key,
    })
  }

  const canCreate =
    tool.trim().length > 0 && !view.creating && (scope !== 'project' || !!workspace)
  const wildcardTool = tool.trim() === '*'
  const effectiveDecision: ApprovalRuleDecision = wildcardTool ? 'deny' : decision

  const submit = async () => {
    if (!canCreate) return
    const ok = await createRule({
      tool: tool.trim(),
      pattern: wildcardTool ? undefined : pattern.trim() || undefined,
      decision: effectiveDecision,
      scope,
      ...(scope === 'project' && workspace ? { workspace } : {}),
    })
    if (ok) {
      setTool('')
      setPattern('')
      setDecision('allow')
      if (scope === 'project') void refresh()
    }
  }

  const scopeOf = (id: string): ApprovalRuleScope | undefined =>
    view.rules.find((r) => r.id === id)?.scope

  const handleUpdate = async (
    id: string,
    patch: { pattern?: string; decision?: ApprovalRuleDecision },
  ): Promise<boolean> => {
    const ruleScope = scopeOf(id)
    const ok = await updateRule(id, patch)
    if (ok && ruleScope === 'project') void refresh()
    return ok
  }

  const handleRemove = async (id: string): Promise<boolean> => {
    const ruleScope = scopeOf(id)
    const ok = await removeRule(id)
    if (ok && ruleScope === 'project') void refresh()
    return ok
  }

  const trustProject = async () => {
    if (!workspace || trusting) return
    setTrusting(true)
    setTrustError(null)
    try {
      const result = await approvalRulesApi.trustProject(workspace)
      addToast({
        type: 'success',
        message: t('settings.approvalRules.trustDone', { count: result.trustedRules }),
      })
      await refresh()
    } catch (err) {
      setTrustError(err instanceof Error ? err.message : String(err))
    } finally {
      setTrusting(false)
    }
  }

  const errorText = view.error ?? trustError
  const dismissError = () => {
    clearError()
    setTrustError(null)
  }

  return (
    <div className="space-y-4">
      <div className="flex items-start justify-between gap-3">
        <p className="text-xs text-[var(--color-text-secondary)]">
          {t('settings.approvalRules.description')}
        </p>
        <button
          type="button"
          onClick={() => void refresh()}
          disabled={view.loading}
          title={t('settings.approvalRules.refresh')}
          className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)] disabled:opacity-40"
        >
          <span className={`material-symbols-outlined text-[16px]${view.loading ? ' animate-spin' : ''}`}>
            refresh
          </span>
        </button>
      </div>

      {errorText && (
        <div className="flex items-start gap-2 rounded-lg border border-[var(--color-error)]/40 bg-[var(--color-error-container)]/40 px-3 py-2 text-xs text-[var(--color-error)]">
          <span className="material-symbols-outlined text-[14px] mt-px">error</span>
          <span className="min-w-0 flex-1 break-words">{errorText}</span>
          <button
            type="button"
            onClick={dismissError}
            title={t('common.close')}
            className="shrink-0 rounded px-1 hover:bg-[var(--color-error)]/10"
          >
            <span className="material-symbols-outlined text-[14px]">close</span>
          </button>
        </div>
      )}

      <div className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] p-3 space-y-2">
        <div className="text-xs font-semibold text-[var(--color-text-primary)]">
          {t('settings.approvalRules.addTitle')}
        </div>
        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
          <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-tertiary)]">
            {t('settings.approvalRules.toolLabel')}
            <input
              value={tool}
              onChange={(e) => setTool(e.target.value)}
              list="approval-rule-tools"
              placeholder={t('settings.approvalRules.toolPlaceholder')}
              spellCheck={false}
              className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-1.5 font-[var(--font-mono)] text-xs text-[var(--color-text-primary)] focus:border-[var(--color-brand)] focus:outline-none"
            />
            <datalist id="approval-rule-tools">
              {TOOL_SUGGESTIONS.map((name) => (
                <option key={name} value={name} />
              ))}
            </datalist>
          </label>
          <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-tertiary)]">
            {t('settings.approvalRules.patternLabel')}
            <input
              value={wildcardTool ? '' : pattern}
              disabled={wildcardTool}
              onChange={(e) => setPattern(e.target.value)}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || e.keyCode === 229) return
                if (e.key === 'Enter') {
                  e.preventDefault()
                  void submit()
                }
              }}
              placeholder={t('settings.approvalRules.patternPlaceholder')}
              spellCheck={false}
              className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-1.5 font-[var(--font-mono)] text-xs text-[var(--color-text-primary)] focus:border-[var(--color-brand)] focus:outline-none disabled:opacity-50"
            />
          </label>
          <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-tertiary)]">
            {t('settings.approvalRules.decisionLabel')}
            <select
              value={effectiveDecision}
              disabled={wildcardTool}
              onChange={(e) => setDecision(e.target.value as ApprovalRuleDecision)}
              className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-1.5 text-xs text-[var(--color-text-primary)] focus:border-[var(--color-brand)] focus:outline-none disabled:opacity-50"
            >
              {DECISIONS.map((d) => (
                <option key={d} value={d}>
                  {t(DECISION_LABEL[d])}
                </option>
              ))}
            </select>
          </label>
          <label className="flex flex-col gap-1 text-[11px] text-[var(--color-text-tertiary)]">
            {t('settings.approvalRules.scopeLabel')}
            <select
              value={scope}
              onChange={(e) => setScope(e.target.value as ApprovalRuleScope)}
              className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-1.5 text-xs text-[var(--color-text-primary)] focus:border-[var(--color-brand)] focus:outline-none"
            >
              <option value="project" disabled={!workspace}>
                {t('settings.approvalRules.scope.project')}
              </option>
              <option value="global">{t('settings.approvalRules.scope.global')}</option>
            </select>
          </label>
        </div>
        <div className="flex items-center justify-between gap-2">
          <span className="text-[11px] text-[var(--color-text-tertiary)]">
            {wildcardTool
              ? t('settings.approvalRules.wildcardHint')
              : t('settings.approvalRules.patternHint')}
          </span>
          <button
            type="button"
            onClick={() => void submit()}
            disabled={!canCreate}
            className="shrink-0 rounded-md bg-[var(--color-accent)] px-3 py-1 text-xs font-medium text-[var(--color-on-accent)] transition-opacity hover:opacity-90 disabled:opacity-40"
          >
            {view.creating ? t('settings.approvalRules.adding') : t('settings.approvalRules.add')}
          </button>
        </div>
      </div>

      {view.loading && !view.loaded && (
        <div className="py-4 text-center text-xs text-[var(--color-text-tertiary)]">
          {t('settings.approvalRules.loading')}
        </div>
      )}

      {view.loaded && (
        <RuleGroup
          title={
            workspace
              ? t('settings.approvalRules.projectGroup', { workspace })
              : t('settings.approvalRules.projectGroupNoWorkspace')
          }
          empty={
            workspace
              ? t('settings.approvalRules.emptyProject')
              : t('settings.approvalRules.noWorkspace')
          }
          rules={projectRules}
          busyIds={view.busyIds}
          onUpdate={handleUpdate}
          onRemove={handleRemove}
          caption={
            workspace && meta?.projectPath
              ? t('settings.approvalRules.rulesFile', { path: meta.projectPath })
              : undefined
          }
          badge={
            showTrustedBadge ? (
              <span
                className="inline-flex shrink-0 items-center gap-1 rounded-full bg-[var(--color-success)]/12 px-2 py-0.5 text-[10px] font-semibold text-[var(--color-success)]"
                title={t('settings.approvalRules.trustedHint')}
              >
                <span className="material-symbols-outlined text-[12px]">verified_user</span>
                {t('settings.approvalRules.trusted')}
              </span>
            ) : undefined
          }
          banner={
            workspace && untrustedCount > 0 ? (
              <div className="flex items-start gap-2 rounded-lg border border-[var(--color-warning)]/40 bg-[var(--color-warning)]/10 px-3 py-2">
                <span className="material-symbols-outlined mt-px text-[16px] text-[var(--color-warning)]">
                  gpp_maybe
                </span>
                <div className="min-w-0 flex-1">
                  <div className="text-xs font-semibold text-[var(--color-text-primary)]">
                    {t('settings.approvalRules.untrustedTitle')}
                  </div>
                  <p className="mt-0.5 text-[11px] text-[var(--color-text-secondary)]">
                    {t('settings.approvalRules.untrustedBody', { count: untrustedCount })}
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => void trustProject()}
                  disabled={trusting}
                  className="shrink-0 rounded-md bg-[var(--color-accent)] px-2.5 py-1 text-[11px] font-medium text-[var(--color-on-accent)] transition-opacity hover:opacity-90 disabled:opacity-40"
                >
                  {trusting
                    ? t('settings.approvalRules.trusting')
                    : t('settings.approvalRules.trustProject')}
                </button>
              </div>
            ) : undefined
          }
        />
      )}

      {view.loaded && (
        <RuleGroup
          title={t('settings.approvalRules.globalGroup')}
          empty={t('settings.approvalRules.emptyGlobal')}
          rules={globalRules}
          busyIds={view.busyIds}
          onUpdate={handleUpdate}
          onRemove={handleRemove}
          caption={
            meta?.globalPath
              ? t('settings.approvalRules.rulesFile', { path: meta.globalPath })
              : undefined
          }
        />
      )}

      {view.loaded && currentSessionRules.length > 0 && (
        <RuleGroup
          title={t('settings.approvalRules.sessionGroup')}
          empty=""
          rules={currentSessionRules}
          busyIds={view.busyIds}
          onUpdate={handleUpdate}
          onRemove={handleRemove}
        />
      )}

      {view.loaded && otherSessionRules.length > 0 && (
        <RuleGroup
          title={t('settings.approvalRules.otherSessionsGroup')}
          empty=""
          rules={otherSessionRules}
          busyIds={view.busyIds}
          onUpdate={handleUpdate}
          onRemove={handleRemove}
          ownerLabel={sessionOwnerLabel}
        />
      )}
    </div>
  )
}

function RuleGroup({
  title,
  empty,
  rules,
  busyIds,
  onUpdate,
  onRemove,
  caption,
  badge,
  banner,
  ownerLabel,
}: {
  title: string
  empty: string
  rules: ApprovalRule[]
  busyIds: Record<string, true>
  onUpdate: RuleUpdateHandler
  onRemove: RuleRemoveHandler
  caption?: string | undefined
  badge?: ReactNode
  banner?: ReactNode
  ownerLabel?: ((rule: ApprovalRule) => string | undefined) | undefined
}) {
  return (
    <div className="space-y-1.5">
      <div className="flex min-w-0 items-center gap-2">
        <h3
          className="min-w-0 truncate text-[11px] font-semibold uppercase tracking-wider text-[var(--color-text-tertiary)]"
          title={title}
        >
          {title}
        </h3>
        {badge}
      </div>
      {caption && (
        <div
          className="truncate font-[var(--font-mono)] text-[10px] text-[var(--color-text-tertiary)]"
          title={caption}
        >
          {caption}
        </div>
      )}
      {banner}
      {rules.length === 0 ? (
        empty ? (
          <div className="rounded-lg border border-dashed border-[var(--color-border)] px-3 py-3 text-center text-xs text-[var(--color-text-tertiary)]">
            {empty}
          </div>
        ) : null
      ) : (
        <div className="overflow-hidden rounded-lg border border-[var(--color-border)]">
          {rules.map((rule) => (
            <RuleRow
              key={rule.id}
              rule={rule}
              busy={Boolean(busyIds[rule.id])}
              owner={ownerLabel ? ownerLabel(rule) : undefined}
              onUpdate={onUpdate}
              onRemove={onRemove}
            />
          ))}
        </div>
      )}
    </div>
  )
}

function RuleRow({
  rule,
  busy,
  owner,
  onUpdate,
  onRemove,
}: {
  rule: ApprovalRule
  busy: boolean
  owner?: string | undefined
  onUpdate: RuleUpdateHandler
  onRemove: RuleRemoveHandler
}) {
  const t = useTranslation()
  const [editing, setEditing] = useState(false)
  const [pattern, setPattern] = useState(rule.pattern)
  const [decision, setDecision] = useState<ApprovalRuleDecision>(rule.decision)
  const [confirmDelete, setConfirmDelete] = useState(false)

  useEffect(() => {
    if (!editing) {
      setPattern(rule.pattern)
      setDecision(rule.decision)
    }
  }, [editing, rule.pattern, rule.decision])

  const save = async () => {
    const ok = await onUpdate(rule.id, { pattern: pattern.trim(), decision })
    if (ok) setEditing(false)
  }

  const created = formatCreatedAt(rule.createdAt)
  const inactive = !rule.active
  const dimCls = inactive ? ' opacity-60' : ''
  const wildcardRule = rule.tool.trim() === '*'

  return (
    <div className="flex flex-wrap items-center gap-2 border-b border-[var(--color-border)]/50 bg-[var(--color-surface)] px-3 py-2 last:border-b-0">
      <span
        className={`shrink-0 rounded bg-[var(--color-surface-container)] px-1.5 py-0.5 font-[var(--font-mono)] text-[11px] text-[var(--color-text-primary)]${dimCls}`}
        title={wildcardRule ? t('settings.approvalRules.wildcardHint') : undefined}
      >
        {rule.tool}
      </span>
      {editing && !wildcardRule ? (
        <>
          <input
            value={pattern}
            onChange={(e) => setPattern(e.target.value)}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.keyCode === 229) return
              if (e.key === 'Enter') {
                e.preventDefault()
                void save()
              } else if (e.key === 'Escape') {
                e.preventDefault()
                setEditing(false)
              }
            }}
            autoFocus
            spellCheck={false}
            placeholder={t('settings.approvalRules.patternPlaceholder')}
            className="min-w-[140px] flex-1 rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-1 font-[var(--font-mono)] text-[11px] text-[var(--color-text-primary)] focus:border-[var(--color-brand)] focus:outline-none"
          />
          <select
            value={decision}
            onChange={(e) => setDecision(e.target.value as ApprovalRuleDecision)}
            className="rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] px-1.5 py-1 text-[11px] text-[var(--color-text-primary)]"
          >
            {DECISIONS.map((d) => (
              <option key={d} value={d}>
                {t(DECISION_LABEL[d])}
              </option>
            ))}
          </select>
          <button
            type="button"
            onClick={() => void save()}
            disabled={busy}
            className="rounded-md bg-[var(--color-accent)] px-2 py-1 text-[11px] font-medium text-[var(--color-on-accent)] hover:opacity-90 disabled:opacity-40"
          >
            {t('common.save')}
          </button>
          <button
            type="button"
            onClick={() => setEditing(false)}
            disabled={busy}
            className="rounded-md px-2 py-1 text-[11px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-40"
          >
            {t('common.cancel')}
          </button>
        </>
      ) : (
        <>
          <span
            className={`min-w-0 flex-1 truncate font-[var(--font-mono)] text-[11px] text-[var(--color-text-secondary)]${dimCls}`}
            title={rule.pattern || t('settings.approvalRules.anyInput')}
          >
            {rule.pattern || t('settings.approvalRules.anyInput')}
          </span>
          {owner && (
            <span
              className="max-w-[160px] shrink-0 truncate rounded-full bg-[var(--color-surface-container)] px-2 py-0.5 text-[10px] text-[var(--color-text-tertiary)]"
              title={owner}
            >
              {owner}
            </span>
          )}
          {inactive && (
            <span
              className="shrink-0 rounded-full bg-[var(--color-warning)]/15 px-2 py-0.5 text-[10px] font-semibold text-[var(--color-warning)]"
              title={t('settings.approvalRules.inactiveHint')}
            >
              {t('settings.approvalRules.inactive')}
            </span>
          )}
          <span className={`shrink-0 rounded-full px-2 py-0.5 text-[10px] font-semibold ${DECISION_STYLE[rule.decision]}`}>
            {t(DECISION_LABEL[rule.decision])}
          </span>
          {created && (
            <span className="hidden shrink-0 text-[10px] text-[var(--color-text-tertiary)] sm:inline">
              {created}
            </span>
          )}
          {!wildcardRule && (
            <button
              type="button"
              onClick={() => {
                setConfirmDelete(false)
                setEditing(true)
              }}
              disabled={busy}
              title={t('settings.approvalRules.edit')}
              className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)] disabled:opacity-40"
            >
              <span className="material-symbols-outlined text-[14px]">edit</span>
            </button>
          )}
          <button
            type="button"
            onClick={() => {
              if (!confirmDelete) {
                setConfirmDelete(true)
                return
              }
              setConfirmDelete(false)
              void onRemove(rule.id)
            }}
            onBlur={() => setConfirmDelete(false)}
            disabled={busy}
            title={t('settings.approvalRules.delete')}
            className={`inline-flex h-6 shrink-0 items-center justify-center rounded px-1.5 text-[11px] disabled:opacity-40 ${
              confirmDelete
                ? 'bg-[var(--color-error)] font-semibold text-[var(--color-on-error)]'
                : 'text-[var(--color-text-tertiary)] hover:bg-[var(--color-error)]/10 hover:text-[var(--color-error)]'
            }`}
          >
            {confirmDelete ? (
              t('settings.approvalRules.confirmDelete')
            ) : busy ? (
              <span className="material-symbols-outlined animate-spin text-[14px]">progress_activity</span>
            ) : (
              <span className="material-symbols-outlined text-[14px]">delete</span>
            )}
          </button>
        </>
      )}
    </div>
  )
}

function SubTabButton({
  active,
  onClick,
  icon,
  label,
}: {
  active: boolean
  onClick: () => void
  icon: string
  label: string
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`flex items-center gap-1.5 px-2.5 py-1.5 text-xs transition-colors border-b-2 -mb-[1px] ${
        active
          ? 'border-[var(--color-brand)] text-[var(--color-text-primary)] font-medium'
          : 'border-transparent text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]'
      }`}
    >
      <span className="material-symbols-outlined text-[14px]">{icon}</span>
      {label}
    </button>
  )
}
