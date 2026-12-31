// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useChatStore } from '../stores/chatStore'
import { useSessionStore } from '../stores/sessionStore'
import { useWorkspaceFilesStore } from '../stores/workspaceFilesStore'
import type { PerSessionState } from '../stores/chatStore'
import type { UIMessage } from '../types/chat'
import { canonicalToolName } from '../utils/toolCategory'
import { extractTextContent, normalizeToolInput } from '../utils/toolFormatters'
import { directoryChangeOfDiff, parseEditReport, parsePatchText, patchTextFromInput } from './diffParse'
import { workspaceRelPath } from './fileLinks'

function normalizeDirForCompare(dir: string): string {
  return dir.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase()
}

type SessionWatchState = { seen: Set<string>; scannedLen: number }
const watchStateBySession: Map<string, SessionWatchState> = new Map()

type ToolCallInfo = { tool: string; input: unknown }

const MUTATION_TOOLS = new Set([
  'file_write',
  'file_create',
  'file_edit',
  'fileedit',
  'apply_edit',
  'patch_apply',
  'glob_edit',
  'notebook_edit',
  'notebookedit',
  'lsp_format',
  'lsp_rename',
  'code_xfile_refactor',
  'restore_file',
  'copy_path',
  'move_path',
  'delete_path',
])
const PATH_ONLY_TOOLS = new Set(['copy_path', 'move_path', 'delete_path', 'restore_file'])
const REPORT_ONLY_TOOLS = new Set(['glob_edit', 'code_xfile_refactor'])
const DRY_RUN_ACTIONS = new Set(['preview', 'stats', 'check', 'dry_run', 'dry-run'])
const INPUT_PATH_KEYS = [
  'path',
  'file_path',
  'filePath',
  'filepath',
  'target_file',
  'notebook_path',
  'target_notebook',
] as const

function mutationToolName(name: string): string {
  return canonicalToolName(name).toLowerCase()
}

function pushPath(paths: string[], value: unknown): void {
  if (typeof value !== 'string') return
  const path = value.trim()
  if (path && path !== '/dev/null' && !paths.includes(path)) paths.push(path)
}

function pushPatchPaths(paths: string[], patch: string): void {
  if (!patch) return
  for (const file of parsePatchText(patch)) {
    pushPath(paths, file.path)
    pushPath(paths, file.oldPath)
    pushPath(paths, file.newPath)
  }
}

function isPreviewCall(tool: string, obj: Record<string, unknown>): boolean {
  if (obj.dry_run === true || obj.dry_run === 'true') return true
  if (tool === 'code_xfile_refactor') {
    return typeof obj.mode !== 'string' || obj.mode.trim().toLowerCase() !== 'apply'
  }
  if (tool === 'glob_edit') {
    return typeof obj.confirm_token !== 'string' || obj.confirm_token.trim().length === 0
  }
  if (tool === 'patch_apply' && typeof obj.action === 'string') {
    return DRY_RUN_ACTIONS.has(obj.action.trim().toLowerCase())
  }
  return false
}

function inputMutationPaths(tool: string, obj: Record<string, unknown>): string[] {
  const paths: string[] = []
  if (REPORT_ONLY_TOOLS.has(tool)) return paths
  const isPatch = tool === 'patch_apply'
  if (isPatch) pushPatchPaths(paths, patchTextFromInput(obj))
  for (const listKey of ['files', 'edits'] as const) {
    const list = obj[listKey]
    if (!Array.isArray(list)) continue
    for (const item of list) {
      if (!item || typeof item !== 'object') continue
      const entry = item as Record<string, unknown>
      for (const key of INPUT_PATH_KEYS) pushPath(paths, entry[key])
      if (isPatch) pushPatchPaths(paths, patchTextFromInput(entry))
    }
  }
  for (const key of INPUT_PATH_KEYS) pushPath(paths, obj[key])
  pushPath(paths, obj.destination)
  if (tool === 'move_path') pushPath(paths, obj.source)
  return paths
}

function reportMutationPaths(text: string): { paths: string[]; skip: boolean } {
  const paths: string[] = []
  if (!text.trim()) return { paths, skip: false }
  const report = parseEditReport(text)
  if (report.preview !== undefined || report.glob?.kind === 'preview') return { paths, skip: true }
  if (report.files.length > 0 && report.files.every((file) => file.unchanged === true)) {
    return { paths, skip: true }
  }
  for (const file of report.files) {
    if (file.unchanged) continue
    pushPath(paths, file.path)
    pushPath(paths, file.oldPath)
    for (const diff of file.diffs) {
      pushPath(paths, diff.path)
      pushPath(paths, diff.oldPath)
    }
  }
  return { paths, skip: false }
}

function collectMutationPaths(call: ToolCallInfo, resultText: string): string[] {
  const input = normalizeToolInput(call.input)
  const obj: Record<string, unknown> =
    input && typeof input === 'object' && !Array.isArray(input) ? (input as Record<string, unknown>) : {}
  if (isPreviewCall(call.tool, obj)) return []
  const paths = inputMutationPaths(call.tool, obj)
  if (PATH_ONLY_TOOLS.has(call.tool)) return paths
  const report = reportMutationPaths(resultText)
  if (report.skip) return []
  for (const path of report.paths) pushPath(paths, path)
  return paths
}

function buildToolCallIndex(messages: readonly UIMessage[]): Map<string, ToolCallInfo> {
  const map = new Map<string, ToolCallInfo>()
  for (const msg of messages) {
    if (msg.type !== 'tool_use') continue
    const tool = mutationToolName(msg.toolName)
    if (!MUTATION_TOOLS.has(tool)) continue
    map.set(msg.toolUseId, { tool, input: msg.input })
  }
  return map
}

let unsubscribe: (() => void) | null = null

export function startAiWriteWatcher(): () => void {
  if (unsubscribe) return unsubscribe

  const initial = useChatStore.getState().sessions
  for (const [sessionId, state] of Object.entries(initial)) {
    primeSeenIds(sessionId, state.messages)
  }

  unsubscribe = useChatStore.subscribe((state, prev) => {
    handleSessions(state.sessions, prev.sessions)
  })

  return () => {
    if (unsubscribe) {
      unsubscribe()
      unsubscribe = null
    }
  }
}

function primeSeenIds(sessionId: string, messages: readonly UIMessage[]) {
  let ws = watchStateBySession.get(sessionId)
  if (!ws) {
    ws = { seen: new Set(), scannedLen: 0 }
    watchStateBySession.set(sessionId, ws)
  }
  for (const msg of messages) {
    if (msg.type === 'file_edit') {
      ws.seen.add(msg.id)
    }
    if (msg.type === 'tool_result') {
      ws.seen.add(`tool_result:${msg.toolUseId}`)
    }
  }
  ws.scannedLen = messages.length
}

function handleSessions(
  sessions: Record<string, PerSessionState>,
  prevSessions: Record<string, PerSessionState>,
) {
  const root = useWorkspaceFilesStore.getState().root
  if (!root) return

  const notify = useWorkspaceFilesStore.getState().notifyAiFileChanged
  const rootNorm = normalizeDirForCompare(root)
  const sessionList = useSessionStore.getState().sessions

  for (const [sessionId, state] of Object.entries(sessions)) {
    const messages = state.messages
    const prevMessages = prevSessions[sessionId]?.messages
    if (messages === prevMessages) continue

    const sessionWorkDir = sessionList.find((entry) => entry.id === sessionId)?.workDir
    const sessionMatchesRoot =
      typeof sessionWorkDir === 'string' &&
      sessionWorkDir.length > 0 &&
      normalizeDirForCompare(sessionWorkDir) === rootNorm

    let ws = watchStateBySession.get(sessionId)
    if (!ws) {
      ws = { seen: new Set(), scannedLen: 0 }
      watchStateBySession.set(sessionId, ws)
    }
    let start = ws.scannedLen
    if (start > messages.length) {
      start = 0
    }

    let toolCalls: Map<string, ToolCallInfo> | null = null

    for (let i = start; i < messages.length; i++) {
      const msg = messages[i]
      if (!msg) continue
      if (msg.type === 'file_edit') {
        if (ws.seen.has(msg.id)) continue
        ws.seen.add(msg.id)
        if (!sessionMatchesRoot) continue
        if (directoryChangeOfDiff(msg.diff)) continue
        const rel = workspaceRelPath(msg.path, root)
        if (rel) {
          notify(rel)
        }
        continue
      }

      if (msg.type === 'tool_result') {
        const key = `tool_result:${msg.toolUseId}`
        if (ws.seen.has(key)) continue
        if (msg.isError) continue
        ws.seen.add(key)
        if (!sessionMatchesRoot) continue
        if (!toolCalls) toolCalls = buildToolCallIndex(messages)
        const call = toolCalls.get(msg.toolUseId)
        if (!call) continue
        for (const rawPath of collectMutationPaths(call, extractTextContent(msg.content))) {
          const rel = workspaceRelPath(rawPath, root)
          if (rel) {
            notify(rel)
          }
        }
      }
    }
    ws.scannedLen = messages.length
  }

  if (watchStateBySession.size > Object.keys(sessions).length) {
    for (const key of watchStateBySession.keys()) {
      if (!(key in sessions)) {
        watchStateBySession.delete(key)
      }
    }
  }
}
