// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { api } from './client'

export type ApprovalRuleDecision = 'allow' | 'deny' | 'ask'

export type ApprovalRuleScope = 'session' | 'project' | 'global'

export type ApprovalRule = {
  id: string
  tool: string
  pattern: string
  decision: ApprovalRuleDecision
  scope: ApprovalRuleScope
  createdAt: string | number | null
  workspace?: string | null
  active: boolean
  sessionKey: string | null
}

export type ApprovalRuleInput = {
  tool: string
  pattern?: string
  decision: ApprovalRuleDecision
  scope: ApprovalRuleScope
  workspace?: string
  sessionKey?: string
}

export type ApprovalRulePatch = {
  pattern?: string
  decision?: ApprovalRuleDecision
  workspace?: string
}

export type ApprovalRuleListing = {
  rules: ApprovalRule[]
  projectTrusted: boolean
  projectPath: string | null
  globalPath: string | null
}

export type ApprovalRuleListingMeta = {
  workspace: string | null
  projectTrusted: boolean
  projectPath: string | null
  globalPath: string | null
}

export type ApprovalRuleTrustResult = {
  projectTrusted: boolean
  trustedRules: number
}

export type ApprovalRuleSuggestionKind = 'shell' | 'file' | 'tool'

export type ApprovalRuleSuggestion = {
  tool: string
  pattern: string | null
}

export type ApprovalRuleSuggestInput = {
  requestId?: string
  toolName?: string
  input?: unknown
  workspace?: string
}

export type ApprovalRuleSuggestResult = {
  toolName: string
  kind: ApprovalRuleSuggestionKind
  suggestions: ApprovalRuleSuggestion[]
  requestId: string | null
  sessionId: string | null
}

export const APPROVAL_RULES_UPDATED_EVENT = 'sen:approval-rules-updated'

function asRecord(raw: unknown): Record<string, unknown> {
  return raw && typeof raw === 'object' && !Array.isArray(raw)
    ? (raw as Record<string, unknown>)
    : {}
}

function asDecision(value: unknown): ApprovalRuleDecision {
  return value === 'deny' || value === 'ask' ? value : 'allow'
}

function asScope(value: unknown): ApprovalRuleScope {
  return value === 'session' || value === 'global' ? value : 'project'
}

function asOptionalText(value: unknown): string | null {
  return typeof value === 'string' && value.length > 0 ? value : null
}

export function normalizeApprovalRule(raw: unknown): ApprovalRule | null {
  if (!raw || typeof raw !== 'object') return null
  const obj = raw as Record<string, unknown>
  const id = typeof obj.id === 'string' ? obj.id : typeof obj.id === 'number' ? String(obj.id) : ''
  const tool = typeof obj.tool === 'string' ? obj.tool : typeof obj.toolName === 'string' ? obj.toolName : ''
  if (!id || !tool) return null
  const createdRaw = obj.createdAt ?? obj.created_at
  const workspaceRaw = obj.workspace ?? obj.workspaceRoot ?? obj.workspace_root
  return {
    id,
    tool,
    pattern: typeof obj.pattern === 'string' ? obj.pattern : '',
    decision: asDecision(obj.decision),
    scope: asScope(obj.scope),
    createdAt:
      typeof createdRaw === 'string' || typeof createdRaw === 'number' ? createdRaw : null,
    workspace: typeof workspaceRaw === 'string' ? workspaceRaw : null,
    active: obj.active !== false,
    sessionKey: asOptionalText(obj.sessionKey ?? obj.session_key),
  }
}

function normalizeRuleList(raw: unknown): ApprovalRule[] {
  const list = Array.isArray(raw)
    ? raw
    : raw && typeof raw === 'object' && Array.isArray((raw as { rules?: unknown }).rules)
      ? ((raw as { rules: unknown[] }).rules)
      : []
  const out: ApprovalRule[] = []
  for (const item of list) {
    const rule = normalizeApprovalRule(item)
    if (rule) out.push(rule)
  }
  return out
}

function normalizeRuleResponse(raw: unknown): ApprovalRule | null {
  if (raw && typeof raw === 'object' && 'rule' in raw) {
    return normalizeApprovalRule((raw as { rule?: unknown }).rule)
  }
  return normalizeApprovalRule(raw)
}

function normalizeListing(raw: unknown): ApprovalRuleListing {
  const obj = asRecord(raw)
  const rules = normalizeRuleList(raw)
  const trustedRaw = obj.projectTrusted ?? obj.project_trusted
  return {
    rules,
    projectTrusted:
      typeof trustedRaw === 'boolean'
        ? trustedRaw
        : rules.every((rule) => rule.scope !== 'project' || rule.active),
    projectPath: asOptionalText(obj.projectPath ?? obj.project_path),
    globalPath: asOptionalText(obj.globalPath ?? obj.global_path),
  }
}

function normalizeSuggestResult(raw: unknown): ApprovalRuleSuggestResult {
  const obj = asRecord(raw)
  const suggestions: ApprovalRuleSuggestion[] = []
  if (Array.isArray(obj.suggestions)) {
    for (const item of obj.suggestions) {
      const entry = asRecord(item)
      if (typeof entry.tool !== 'string' || !entry.tool) continue
      suggestions.push({
        tool: entry.tool,
        pattern: typeof entry.pattern === 'string' ? entry.pattern : null,
      })
    }
  }
  const kind = obj.kind === 'shell' || obj.kind === 'file' ? obj.kind : 'tool'
  const toolNameRaw = obj.toolName ?? obj.tool_name
  return {
    toolName: typeof toolNameRaw === 'string' ? toolNameRaw : '',
    kind,
    suggestions,
    requestId: asOptionalText(obj.requestId ?? obj.request_id),
    sessionId: asOptionalText(obj.sessionId ?? obj.session_id),
  }
}

function listQuery(workspace?: string | null, sessionKey?: string | null): string {
  const params = new URLSearchParams()
  if (workspace) params.set('workspace', workspace)
  if (sessionKey) params.set('sessionKey', sessionKey)
  const query = params.toString()
  return query ? `?${query}` : ''
}

let listingMeta: ApprovalRuleListingMeta | null = null
const listingMetaListeners = new Set<() => void>()

function publishListingMeta(next: ApprovalRuleListingMeta): void {
  listingMeta = next
  for (const listener of Array.from(listingMetaListeners)) listener()
}

export function subscribeApprovalRuleListingMeta(listener: () => void): () => void {
  listingMetaListeners.add(listener)
  return () => {
    listingMetaListeners.delete(listener)
  }
}

export function getApprovalRuleListingMeta(): ApprovalRuleListingMeta | null {
  return listingMeta
}

export const approvalRulesApi = {
  async listing(
    workspace?: string | null,
    sessionKey?: string | null,
  ): Promise<ApprovalRuleListing> {
    const res = await api.get<unknown>(`/api/approval-rules${listQuery(workspace, sessionKey)}`)
    const listing = normalizeListing(res)
    publishListingMeta({
      workspace: workspace || null,
      projectTrusted: listing.projectTrusted,
      projectPath: listing.projectPath,
      globalPath: listing.globalPath,
    })
    return listing
  },

  async list(workspace?: string | null): Promise<ApprovalRule[]> {
    const listing = await approvalRulesApi.listing(workspace)
    return listing.rules
  },

  async create(rule: ApprovalRuleInput): Promise<ApprovalRule | null> {
    const res = await api.post<unknown>('/api/approval-rules', rule)
    return normalizeRuleResponse(res)
  },

  async update(id: string, patch: ApprovalRulePatch): Promise<ApprovalRule | null> {
    const res = await api.put<unknown>(`/api/approval-rules/${encodeURIComponent(id)}`, patch)
    return normalizeRuleResponse(res)
  },

  async remove(id: string, workspace?: string | null): Promise<void> {
    await api.delete<unknown>(
      `/api/approval-rules/${encodeURIComponent(id)}${listQuery(workspace)}`,
    )
  },

  async trustProject(workspace: string): Promise<ApprovalRuleTrustResult> {
    const res = await api.post<unknown>('/api/approval-rules/trust', { workspace })
    const obj = asRecord(res)
    const trustedRaw = obj.trustedRules ?? obj.trusted_rules
    return {
      projectTrusted: (obj.projectTrusted ?? obj.project_trusted) !== false,
      trustedRules: typeof trustedRaw === 'number' ? trustedRaw : 0,
    }
  },

  async suggest(input: ApprovalRuleSuggestInput): Promise<ApprovalRuleSuggestResult> {
    const res = await api.post<unknown>('/api/approval-rules/suggest', input)
    return normalizeSuggestResult(res)
  },
}
