// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useState } from 'react'
import { Button } from '../shared/Button'
import { Input } from '../shared/Input'
import { Modal } from '../shared/Modal'
import { useTranslation } from '../../i18n'
import { useMcpStore } from '../../stores/mcpStore'
import type { McpEditableConfig, McpServerRecord, McpUpsertPayload } from '../../types/mcp'

type TransportKind = 'stdio' | 'http' | 'sse'
type EditorMode = 'form' | 'json'

type StringRow = { id: string; value: string }
type KeyValueRow = { id: string; key: string; value: string }

type McpDraft = {
  name: string
  transport: TransportKind
  command: string
  args: StringRow[]
  env: KeyValueRow[]
  url: string
  headers: KeyValueRow[]
  headersHelper: string
  oauthClientId: string
  oauthCallbackPort: string
}

export type McpEditorSeed = {
  mode: 'create' | 'edit'
  server?: McpServerRecord
  draft?: {
    name: string
    config: McpEditableConfig
  }
  missingFields?: string[]
}

type Props = {
  open: boolean
  seed: McpEditorSeed | null
  cwd?: string
  configLocation?: string | null
  onClose: () => void
  onBack?: () => void
  onSaved: (server: McpServerRecord) => void
}

function createId() {
  if (typeof crypto !== 'undefined' && 'randomUUID' in crypto) return crypto.randomUUID()
  return `${Date.now()}-${Math.random().toString(16).slice(2)}`
}

function createStringRow(value = ''): StringRow {
  return { id: createId(), value }
}

function createKeyValueRow(key = '', value = ''): KeyValueRow {
  return { id: createId(), key, value }
}

function createEmptyDraft(): McpDraft {
  return {
    name: '',
    transport: 'stdio',
    command: '',
    args: [createStringRow('')],
    env: [createKeyValueRow()],
    url: '',
    headers: [createKeyValueRow()],
    headersHelper: '',
    oauthClientId: '',
    oauthCallbackPort: '',
  }
}

function normalizeTransport(value: string | undefined): TransportKind {
  const lower = (value ?? '').trim().toLowerCase()
  if (lower === 'sse' || lower === 'server-sent-events') return 'sse'
  if (lower === 'http' || lower === 'streamable' || lower === 'streamable-http') return 'http'
  return 'stdio'
}

function draftFromConfig(name: string, config: McpEditableConfig): McpDraft {
  const base = createEmptyDraft()
  base.name = name
  if (config.type === 'stdio' && 'command' in config) {
    return {
      ...base,
      transport: 'stdio',
      command: config.command ?? '',
      args: (config.args?.length ? config.args : ['']).map((value) => createStringRow(value)),
      env: Object.entries(config.env ?? {})
        .map(([key, value]) => createKeyValueRow(key, value))
        .concat(Object.keys(config.env ?? {}).length === 0 ? [createKeyValueRow()] : []),
    }
  }
  const remote = config as Extract<McpEditableConfig, { type: string }> & {
    url?: string
    headers?: Record<string, string>
    headersHelper?: string
    oauth?: { clientId?: string; callbackPort?: number }
  }
  if ('url' in remote || normalizeTransport(remote.type) !== 'stdio') {
    return {
      ...base,
      transport: normalizeTransport(remote.type),
      url: remote.url ?? '',
      headers: Object.entries(remote.headers ?? {})
        .map(([key, value]) => createKeyValueRow(key, value))
        .concat(Object.keys(remote.headers ?? {}).length === 0 ? [createKeyValueRow()] : []),
      headersHelper: remote.headersHelper ?? '',
      oauthClientId: remote.oauth?.clientId ?? '',
      oauthCallbackPort: remote.oauth?.callbackPort ? String(remote.oauth.callbackPort) : '',
    }
  }
  return base
}

function draftFromServer(server: McpServerRecord): McpDraft {
  return draftFromConfig(server.name, server.config)
}

function rowsToRecord(rows: KeyValueRow[]) {
  const entries: Array<[string, string]> = []
  for (const row of rows) {
    const key = row.key.trim()
    if (!key) continue
    entries.push([key, row.value])
  }
  return Object.fromEntries(entries)
}

function rowsToList(rows: StringRow[]) {
  return rows.map((row) => row.value.trim()).filter(Boolean)
}

function buildPayload(draft: McpDraft, enabled: boolean): McpUpsertPayload {
  if (draft.transport === 'stdio') {
    return {
      scope: 'user',
      enabled,
      config: {
        type: 'stdio',
        command: draft.command.trim(),
        args: rowsToList(draft.args),
        env: rowsToRecord(draft.env),
      },
    }
  }
  const oauthCallbackPort = draft.oauthCallbackPort.trim()
  const callbackPortNumber = oauthCallbackPort ? Number(oauthCallbackPort) : undefined
  const oauthClientId = draft.oauthClientId.trim()
  return {
    scope: 'user',
    enabled,
    config: {
      type: draft.transport,
      url: draft.url.trim(),
      headers: rowsToRecord(draft.headers),
      ...(draft.headersHelper.trim() ? { headersHelper: draft.headersHelper.trim() } : {}),
      ...(oauthClientId || callbackPortNumber
        ? {
            oauth: {
              ...(oauthClientId ? { clientId: oauthClientId } : {}),
              ...(callbackPortNumber ? { callbackPort: callbackPortNumber } : {}),
            },
          }
        : {}),
    },
  }
}

function isDraftValid(draft: McpDraft) {
  if (!draft.name.trim()) return false
  if (draft.transport === 'stdio') return draft.command.trim().length > 0
  if (!draft.url.trim()) return false
  if (draft.oauthCallbackPort.trim()) {
    const port = Number(draft.oauthCallbackPort.trim())
    if (!Number.isInteger(port) || port <= 0 || port > 65535) return false
  }
  return true
}

function isSecretFieldName(key: string) {
  const upper = key.toUpperCase()
  if (['AUTHORIZATION', 'COOKIE', 'X-API-KEY', 'API-KEY', 'APIKEY', 'API_KEY', 'TOKEN', 'SECRET', 'PASSWORD', 'PASSWD', 'X-AUTH-TOKEN'].includes(upper)) return true
  return ['_API_KEY', '_APIKEY', '_ACCESS_KEY', '_SECRET', '_TOKEN', '_PASSWORD', '_PASSWD', '_CREDENTIAL', '_CREDENTIALS', '_PRIVATE_KEY', '_AUTH_KEY', '_AUTH_TOKEN'].some((suffix) => upper.endsWith(suffix))
}

function hasPlaceholderValue(value: string) {
  const lower = value.trim().toLowerCase()
  if (!lower) return true
  if (value.trim().startsWith('<') && value.trim().endsWith('>')) return true
  if (value.trim().startsWith('${') || value.includes('{{') || value.includes('}}')) return true
  return ['your_', 'your-', 'your ', 'replace_me', 'replace-me', 'changeme', 'change_me', 'placeholder', 'path/to', '/users/', 'c:\\users\\', 'xxxx'].some((needle) => lower.includes(needle))
}

function missingFieldsSatisfied(draft: McpDraft, missingFields: string[]) {
  if (missingFields.length === 0) return true
  const env = rowsToRecord(draft.env)
  const headers = rowsToRecord(draft.headers)
  const hasAuth = Object.entries(env).some(([key, value]) => isSecretFieldName(key) && value.trim().length > 0)
    || Object.entries(headers).some(([key, value]) => isSecretFieldName(key) && value.trim().length > 0)
    || draft.oauthClientId.trim().length > 0
  for (const field of missingFields) {
    if (field.startsWith('env.')) {
      const key = field.slice(4)
      if (!(env[key] ?? '').trim()) return false
    } else if (field.startsWith('headers.')) {
      const key = field.slice(8)
      if (!(headers[key] ?? '').trim()) return false
    } else if (field === 'oauth') {
      if (!hasAuth) return false
    } else if (field === 'apiKey') {
      if (!hasAuth) return false
    } else if (field === 'headersHelper') {
      if (!draft.headersHelper.trim()) return false
    } else if (field === 'args') {
      const values = rowsToList(draft.args)
      if (values.length === 0 || values.some((value) => hasPlaceholderValue(value))) return false
    }
  }
  return true
}

function configToServerObject(config: McpEditableConfig) {
  if (config.type === 'stdio' && 'command' in config) {
    return {
      command: config.command,
      args: config.args,
      ...(Object.keys(config.env ?? {}).length ? { env: config.env } : {}),
    }
  }
  const remote = config as Extract<McpEditableConfig, { type: string }> & {
    url?: string
    headers?: Record<string, string>
    headersHelper?: string
    oauth?: { clientId?: string; callbackPort?: number }
  }
  return {
    type: remote.type || 'http',
    url: remote.url ?? '',
    ...(remote.headers && Object.keys(remote.headers).length ? { headers: remote.headers } : {}),
    ...(remote.headersHelper ? { headersHelper: remote.headersHelper } : {}),
    ...(remote.oauth ? { oauth: remote.oauth } : {}),
  }
}

function draftToJson(draft: McpDraft) {
  const name = draft.name.trim()
  if (!name && !draft.command.trim() && !draft.url.trim()) {
    return JSON.stringify({ mcpServers: {} }, null, 2)
  }
  const payload = buildPayload(draft, true)
  return JSON.stringify({ mcpServers: { [name || 'my-mcp-server']: configToServerObject(payload.config) } }, null, 2)
}

function parseJsonDraft(text: string): { name: string; draft: McpDraft } {
  let parsed: unknown
  try {
    parsed = JSON.parse(text)
  } catch {
    throw new Error('invalid-json')
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error('invalid-json')
  }
  const record = parsed as Record<string, unknown>
  const serversValue = record.mcpServers ?? record.mcp_servers ?? record.servers
  let servers: Record<string, unknown>
  if (serversValue && typeof serversValue === 'object' && !Array.isArray(serversValue)) {
    servers = serversValue as Record<string, unknown>
  } else if ('command' in record || 'url' in record) {
    servers = { 'my-mcp-server': record }
  } else {
    throw new Error('missing-servers')
  }
  const entries = Object.entries(servers).filter(([, value]) => value && typeof value === 'object' && !Array.isArray(value))
  if (entries.length === 0) throw new Error('missing-servers')
  if (entries.length > 1) throw new Error('multiple-servers')
  const [name, value] = entries[0]!
  const server = value as Record<string, unknown>
  const transport = normalizeTransport(
    typeof server.type === 'string'
      ? server.type
      : typeof server.transport === 'string'
        ? server.transport
        : typeof server.url === 'string'
          ? 'http'
          : 'stdio',
  )
  const toRecord = (input: unknown) => {
    if (!input || typeof input !== 'object' || Array.isArray(input)) return {}
    const out: Record<string, string> = {}
    for (const [key, item] of Object.entries(input as Record<string, unknown>)) {
      if (typeof item === 'string' || typeof item === 'number' || typeof item === 'boolean') {
        out[key] = String(item)
      }
    }
    return out
  }
  const toArgs = (input: unknown) => {
    if (!Array.isArray(input)) return []
    return input
      .filter((item) => typeof item === 'string' || typeof item === 'number' || typeof item === 'boolean')
      .map((item) => String(item))
  }
  const oauthValue = server.oauth && typeof server.oauth === 'object' ? (server.oauth as Record<string, unknown>) : null
  const config: McpEditableConfig =
    transport === 'stdio'
      ? {
          type: 'stdio',
          command: typeof server.command === 'string' ? server.command : '',
          args: toArgs(server.args),
          env: toRecord(server.env),
        }
      : {
          type: transport,
          url: typeof server.url === 'string' ? server.url : '',
          headers: toRecord(server.headers),
          ...(typeof server.headersHelper === 'string'
            ? { headersHelper: server.headersHelper }
            : typeof server.headers_helper === 'string'
              ? { headersHelper: server.headers_helper }
              : {}),
          ...(oauthValue
            ? {
                oauth: {
                  ...(typeof oauthValue.clientId === 'string'
                    ? { clientId: oauthValue.clientId }
                    : typeof oauthValue.client_id === 'string'
                      ? { clientId: oauthValue.client_id }
                      : {}),
                  ...(typeof oauthValue.callbackPort === 'number'
                    ? { callbackPort: oauthValue.callbackPort }
                    : typeof oauthValue.callback_port === 'number'
                      ? { callbackPort: oauthValue.callback_port }
                      : {}),
                },
              }
            : {}),
        }
  const draft = draftFromConfig(name, config)
  if (!isDraftValid(draft)) throw new Error('missing-required')
  return { name, draft }
}

function missingFieldLabel(field: string, t: ReturnType<typeof useTranslation>) {
  if (field === 'env' || field.startsWith('env.')) return field
  if (field === 'headers' || field.startsWith('headers.')) return field
  if (field === 'apiKey') return t('mcp.editor.missingApiKey')
  if (field === 'oauth') return t('mcp.editor.missingOAuth')
  if (field === 'args') return t('settings.mcp.form.arguments')
  if (field === 'command') return t('settings.mcp.form.command')
  if (field === 'url') return t('settings.mcp.form.url')
  if (field === 'headersHelper') return t('settings.mcp.form.headersHelper')
  return t('mcp.editor.missingConfig')
}

function KeyValueRows({
  title,
  rows,
  onChange,
  onAdd,
  onRemove,
  keyPlaceholder,
  valuePlaceholder,
  addLabel,
}: {
  title: string
  rows: KeyValueRow[]
  onChange: (id: string, field: 'key' | 'value', value: string) => void
  onAdd: () => void
  onRemove: (id: string) => void
  keyPlaceholder: string
  valuePlaceholder: string
  addLabel: string
}) {
  return (
    <section className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4">
      <div className="mb-3 text-xs font-semibold text-[var(--color-text-primary)]">{title}</div>
      <div className="space-y-2.5">
        {rows.map((row) => (
          <div key={row.id} className="grid grid-cols-[minmax(0,0.85fr)_minmax(0,1.15fr)_32px] gap-2">
            <Input
              value={row.key}
              onChange={(event) => onChange(row.id, 'key', event.target.value)}
              placeholder={keyPlaceholder}
            />
            <Input
              value={row.value}
              onChange={(event) => onChange(row.id, 'value', event.target.value)}
              placeholder={valuePlaceholder}
              type={row.key.toUpperCase().includes('TOKEN') || row.key.toUpperCase().includes('KEY') || row.key.toUpperCase().includes('SECRET') ? 'password' : 'text'}
            />
            <button
              type="button"
              onClick={() => onRemove(row.id)}
              className="mt-1 flex h-8 w-8 items-center justify-center rounded-lg text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
              aria-label={addLabel}
            >
              <span className="material-symbols-outlined text-[16px]">delete</span>
            </button>
          </div>
        ))}
        <button
          type="button"
          onClick={onAdd}
          className="flex h-9 w-full items-center justify-center gap-2 rounded-lg bg-[var(--color-surface-hover)] text-xs text-[var(--color-text-secondary)] transition-colors hover:text-[var(--color-text-primary)]"
        >
          <span className="material-symbols-outlined text-[16px]">add</span>
          {addLabel}
        </button>
      </div>
    </section>
  )
}

export function McpEditorModal({ open, seed, cwd, configLocation, onClose, onBack, onSaved }: Props) {
  const t = useTranslation()
  const createServer = useMcpStore((s) => s.createServer)
  const updateServer = useMcpStore((s) => s.updateServer)
  const backendError = useMcpStore((s) => s.error)
  const [draft, setDraft] = useState<McpDraft>(createEmptyDraft)
  const [mode, setMode] = useState<EditorMode>('json')
  const [jsonText, setJsonText] = useState('{\n  "mcpServers": {}\n}')
  const [jsonError, setJsonError] = useState<string | null>(null)
  const [enabled, setEnabled] = useState(true)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const editing = seed?.mode === 'edit'
  const editingServer = editing ? seed?.server : undefined
  const missingFields = seed?.missingFields ?? []

  useEffect(() => {
    if (!open || !seed) return
    const initialDraft = seed.mode === 'edit' && seed.server
      ? draftFromServer(seed.server)
      : seed.draft
        ? draftFromConfig(seed.draft.name, seed.draft.config)
        : createEmptyDraft()
    setDraft(initialDraft)
    setEnabled(seed.mode === 'edit' && seed.server ? seed.server.enabled : true)
    const initialMode: EditorMode = seed.mode === 'create' && !seed.draft && !seed.missingFields?.length ? 'json' : 'form'
    setMode(initialMode)
    if (initialMode === 'json') setJsonText(draftToJson(initialDraft))
    else setJsonText(initialDraft.name || initialDraft.command || initialDraft.url ? draftToJson(initialDraft) : '{\n  "mcpServers": {}\n}')
    setJsonError(null)
    setError(null)
  }, [open, seed])

  const parsedJson = useMemo(() => {
    if (mode !== 'json') return null
    try {
      return parseJsonDraft(jsonText)
    } catch {
      return null
    }
  }, [jsonText, mode])

  const setDraftField = <K extends keyof McpDraft>(key: K, value: McpDraft[K]) => {
    setDraft((current) => ({ ...current, [key]: value }))
    setError(null)
  }

  const updateStringRows = (id: string, value: string) => {
    setDraft((current) => ({
      ...current,
      args: current.args.map((row) => (row.id === id ? { ...row, value } : row)),
    }))
  }

  const updateKeyValueRows = (key: 'env' | 'headers', id: string, field: 'key' | 'value', value: string) => {
    setDraft((current) => ({
      ...current,
      [key]: current[key].map((row) => (row.id === id ? { ...row, [field]: value } : row)),
    }))
  }

  const addRow = (key: 'args' | 'env' | 'headers') => {
    setDraft((current) => ({
      ...current,
      [key]: [...current[key], key === 'args' ? createStringRow() : createKeyValueRow()],
    }))
  }

  const removeRow = (key: 'args' | 'env' | 'headers', id: string) => {
    setDraft((current) => {
      const next = current[key].filter((row) => row.id !== id)
      return {
        ...current,
        [key]: next.length > 0 ? next : [key === 'args' ? createStringRow() : createKeyValueRow()],
      }
    })
  }

  const switchMode = (next: EditorMode) => {
    if (next === mode) return
    setError(null)
    if (next === 'json') {
      setJsonText(draftToJson(draft))
      setJsonError(null)
      setMode('json')
      return
    }
    try {
      const parsed = parseJsonDraft(jsonText)
      setDraft({ ...parsed.draft, name: editingServer ? editingServer.name : parsed.name })
      setJsonError(null)
      setMode('form')
    } catch (err) {
      const blank = !jsonText.trim() || /"mcpServers"\s*:\s*\{\s*\}/.test(jsonText)
      if (blank) {
        setJsonError(null)
        setMode('form')
        return
      }
      if (err instanceof Error && err.message === 'multiple-servers') {
        setJsonError(t('mcp.editor.jsonMultipleServers'))
      } else if (err instanceof Error && err.message === 'missing-servers') {
        setJsonError(t('mcp.editor.jsonMissingServers'))
      } else if (err instanceof Error && err.message === 'missing-required') {
        setJsonError(t('mcp.editor.jsonMissingRequired'))
      } else {
        setJsonError(t('mcp.editor.jsonInvalid'))
      }
    }
  }

  const handleSave = async () => {
    let nextDraft = draft
    if (mode === 'json') {
      try {
        const parsed = parseJsonDraft(jsonText)
        nextDraft = { ...parsed.draft, name: editingServer ? editingServer.name : parsed.name }
        setDraft(nextDraft)
        setJsonError(null)
      } catch (err) {
        if (err instanceof Error && err.message === 'multiple-servers') setJsonError(t('mcp.editor.jsonMultipleServers'))
        else if (err instanceof Error && err.message === 'missing-servers') setJsonError(t('mcp.editor.jsonMissingServers'))
        else if (err instanceof Error && err.message === 'missing-required') setJsonError(t('mcp.editor.jsonMissingRequired'))
        else setJsonError(t('mcp.editor.jsonInvalid'))
        return
      }
    }
    if (!isDraftValid(nextDraft)) {
      setError(t('mcp.editor.invalid'))
      return
    }
    if (!missingFieldsSatisfied(nextDraft, missingFields)) {
      setError(t('mcp.editor.missingRequired'))
      return
    }
    setSaving(true)
    setError(null)
    try {
      const payload = buildPayload(nextDraft, enabled)
      const saved = editingServer
        ? await updateServer(editingServer, payload, cwd ?? editingServer.projectPath)
        : await createServer(nextDraft.name.trim(), payload, cwd)
      onSaved(saved)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setSaving(false)
    }
  }

  if (!seed) return null
  const location = editingServer?.configLocation || configLocation || '~/.senwork/config.toml'
  const jsonLines = jsonText.split('\n')
  const canSave = mode === 'json' ? Boolean(parsedJson) && !saving : isDraftValid(draft) && !saving

  return (
    <Modal
      open={open}
      onClose={saving ? () => {} : onClose}
      title={t('settings.mcp.managerTitle')}
      width={820}
      bodyClassName="px-0 pb-0"
    >
      <div className="flex min-h-0 flex-col">
        <div className="flex shrink-0 flex-wrap items-center justify-between gap-3 px-6 pb-3">
          <button
            type="button"
            onClick={onBack ?? onClose}
            disabled={saving}
            className="inline-flex items-center gap-1.5 rounded-lg px-2 py-1 text-xs text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
          >
            <span className="material-symbols-outlined text-[15px]">arrow_back</span>
            {t('mcp.editor.backToList')}
          </button>
          <div className="flex items-center gap-2">
            <Button variant="secondary" size="sm" onClick={onBack ?? onClose} disabled={saving}>
              {t('settings.mcp.form.cancel')}
            </Button>
            <Button size="sm" onClick={() => void handleSave()} loading={saving} disabled={!canSave}>
              {t('settings.mcp.form.save')}
            </Button>
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-2 border-y border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-6 py-2 text-[11px] text-[var(--color-text-tertiary)]">
          <span className="font-medium text-[var(--color-text-secondary)]">{t('mcp.editor.configPath')}</span>
          <code className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[var(--color-text-secondary)]">{location}</code>
          <div className="inline-flex rounded-lg bg-[var(--color-surface-container-high)] p-0.5">
            <button
              type="button"
              onClick={() => switchMode('json')}
              className={`rounded-md px-2 py-1 text-[11px] font-medium ${
                mode === 'json'
                  ? 'bg-[var(--color-surface)] text-[var(--color-text-primary)] shadow-sm'
                  : 'text-[var(--color-text-secondary)]'
              }`}
            >
              JSON
            </button>
            <button
              type="button"
              onClick={() => switchMode('form')}
              className={`rounded-md px-2 py-1 text-[11px] font-medium ${
                mode === 'form'
                  ? 'bg-[var(--color-surface)] text-[var(--color-text-primary)] shadow-sm'
                  : 'text-[var(--color-text-secondary)]'
              }`}
            >
              {t('mcp.editor.formMode')}
            </button>
          </div>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-4">
          {missingFields.length > 0 && (
            <div className="mb-4 rounded-xl border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs text-amber-700">
              <div className="font-medium">{t('mcp.editor.missingTitle')}</div>
              <div className="mt-1.5 flex flex-wrap gap-1.5">
                {missingFields.map((field) => (
                  <span key={field} className="rounded-full bg-amber-500/15 px-2 py-0.5 text-[11px]">
                    {missingFieldLabel(field, t)}
                  </span>
                ))}
              </div>
            </div>
          )}
          {error && (
            <div className="mb-4 rounded-lg border border-[var(--color-error)]/20 bg-[var(--color-error)]/5 px-3 py-2 text-xs text-[var(--color-error)]">
              {error}
            </div>
          )}

          {mode === 'json' ? (
            <div className="space-y-3">
              <div className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-3 py-2 text-[11px] text-[var(--color-text-tertiary)]">
                {t('mcp.editor.jsonHint')}
              </div>
              <div className="overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)]">
                <div className="flex max-h-[420px] min-h-[300px] overflow-auto font-[var(--font-mono)] text-xs leading-6">
                  <div className="shrink-0 select-none border-r border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-2.5 py-2 text-right text-[var(--color-text-tertiary)]">
                    {jsonLines.map((_, index) => (
                      <div key={index}>{index + 1}</div>
                    ))}
                  </div>
                  <textarea
                    value={jsonText}
                    rows={Math.max(12, jsonLines.length)}
                    onChange={(event) => {
                      setJsonText(event.target.value)
                      setJsonError(null)
                    }}
                    spellCheck={false}
                    className="min-h-[300px] min-w-0 flex-1 resize-none overflow-hidden bg-transparent px-3 py-2 font-[var(--font-mono)] text-xs leading-6 text-[var(--color-text-primary)] outline-none"
                  />
                </div>
              </div>
              {jsonError && (
                <div className="rounded-lg border border-[var(--color-error)]/20 bg-[var(--color-error)]/5 px-3 py-2 text-xs text-[var(--color-error)]">
                  {jsonError}
                </div>
              )}
              {editingServer && (
                <div className="text-xs text-[var(--color-text-tertiary)]">
                  {t('settings.mcp.form.editTitle', { name: editingServer.name })}
                </div>
              )}
            </div>
          ) : (
            <div className="space-y-4">
              <section className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4">
                <Input
                  label={t('settings.mcp.form.name')}
                  value={draft.name}
                  onChange={(event) => setDraftField('name', event.target.value)}
                  placeholder={t('settings.mcp.form.namePlaceholder')}
                  disabled={Boolean(editingServer)}
                  required
                />
              </section>

              <section className="overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)]">
                <div className="grid grid-cols-3">
                  {(['stdio', 'http', 'sse'] as TransportKind[]).map((transport) => {
                    const active = draft.transport === transport
                    return (
                      <button
                        key={transport}
                        type="button"
                        disabled={Boolean(editingServer)}
                        onClick={() => setDraftField('transport', transport)}
                        className={`h-9 text-xs font-semibold transition-colors ${
                          active
                            ? 'bg-[var(--color-surface-selected)] text-[var(--color-text-primary)]'
                            : 'bg-[var(--color-surface)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
                        } ${editingServer ? 'cursor-not-allowed opacity-70' : ''}`}
                      >
                        {transport === 'stdio' ? 'STDIO' : transport === 'http' ? 'Streamable HTTP' : 'SSE'}
                      </button>
                    )
                  })}
                </div>
              </section>

              {draft.transport === 'stdio' ? (
                <>
                  <section className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4">
                    <Input
                      label={t('settings.mcp.form.command')}
                      value={draft.command}
                      onChange={(event) => setDraftField('command', event.target.value)}
                      placeholder={t('settings.mcp.form.commandPlaceholder')}
                      required
                    />
                    <p className="mt-2 text-[11px] leading-5 text-[var(--color-text-tertiary)]">
                      {t('settings.mcp.form.commandHostHint')}
                    </p>
                  </section>
                  <section className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4">
                    <div className="mb-3 text-xs font-semibold text-[var(--color-text-primary)]">{t('settings.mcp.form.arguments')}</div>
                    <div className="space-y-2.5">
                      {draft.args.map((row) => (
                        <div key={row.id} className="grid grid-cols-[minmax(0,1fr)_32px] gap-2">
                          <Input
                            value={row.value}
                            onChange={(event) => updateStringRows(row.id, event.target.value)}
                            placeholder={t('settings.mcp.form.argumentPlaceholder')}
                          />
                          <button
                            type="button"
                            onClick={() => removeRow('args', row.id)}
                            className="mt-1 flex h-8 w-8 items-center justify-center rounded-lg text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)]"
                            aria-label={t('settings.mcp.form.addArgument')}
                          >
                            <span className="material-symbols-outlined text-[16px]">delete</span>
                          </button>
                        </div>
                      ))}
                      <button
                        type="button"
                        onClick={() => addRow('args')}
                        className="flex h-9 w-full items-center justify-center gap-2 rounded-lg bg-[var(--color-surface-hover)] text-xs text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]"
                      >
                        <span className="material-symbols-outlined text-[16px]">add</span>
                        {t('settings.mcp.form.addArgument')}
                      </button>
                    </div>
                  </section>
                  <KeyValueRows
                    title={t('settings.mcp.form.environmentVariables')}
                    rows={draft.env}
                    onChange={(id, field, value) => updateKeyValueRows('env', id, field, value)}
                    onAdd={() => addRow('env')}
                    onRemove={(id) => removeRow('env', id)}
                    keyPlaceholder={t('settings.mcp.form.keyPlaceholder')}
                    valuePlaceholder={t('settings.mcp.form.valuePlaceholder')}
                    addLabel={t('settings.mcp.form.addEnv')}
                  />
                </>
              ) : (
                <>
                  <section className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4">
                    <Input
                      label={draft.transport === 'http' ? t('settings.mcp.form.url') : t('settings.mcp.form.sseUrl')}
                      value={draft.url}
                      onChange={(event) => setDraftField('url', event.target.value)}
                      placeholder={t('settings.mcp.form.urlPlaceholder')}
                      required
                    />
                  </section>
                  <KeyValueRows
                    title={t('settings.mcp.form.headers')}
                    rows={draft.headers}
                    onChange={(id, field, value) => updateKeyValueRows('headers', id, field, value)}
                    onAdd={() => addRow('headers')}
                    onRemove={(id) => removeRow('headers', id)}
                    keyPlaceholder={t('settings.mcp.form.keyPlaceholder')}
                    valuePlaceholder={t('settings.mcp.form.valuePlaceholder')}
                    addLabel={t('settings.mcp.form.addHeader')}
                  />
                  <section className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4">
                    <div className="grid gap-4 md:grid-cols-2">
                      <Input
                        label={t('settings.mcp.form.oauthClientId')}
                        value={draft.oauthClientId}
                        onChange={(event) => setDraftField('oauthClientId', event.target.value)}
                        placeholder={t('settings.mcp.form.oauthClientIdPlaceholder')}
                      />
                      <Input
                        label={t('settings.mcp.form.oauthCallbackPort')}
                        value={draft.oauthCallbackPort}
                        onChange={(event) => setDraftField('oauthCallbackPort', event.target.value)}
                        placeholder={t('settings.mcp.form.oauthCallbackPortPlaceholder')}
                      />
                    </div>
                    <div className="mt-4">
                      <Input
                        label={t('settings.mcp.form.headersHelper')}
                        value={draft.headersHelper}
                        onChange={(event) => setDraftField('headersHelper', event.target.value)}
                        placeholder={t('settings.mcp.form.headersHelperPlaceholder')}
                      />
                    </div>
                  </section>
                </>
              )}

              <label className="flex items-center gap-2 text-xs text-[var(--color-text-secondary)]">
                <input
                  type="checkbox"
                  checked={enabled}
                  onChange={(event) => setEnabled(event.target.checked)}
                />
                {t('mcp.editor.enableOnSave')}
              </label>
              {backendError && (
                <div className="text-xs text-[var(--color-error)]">{backendError}</div>
              )}
            </div>
          )}
        </div>
      </div>
    </Modal>
  )
}
