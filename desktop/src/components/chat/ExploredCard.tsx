// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { memo, useState } from 'react'
import { ToolCard } from './tools/ToolCard'
import { ThinkingBlock, ActiveThinkingBlock } from './ThinkingBlock'
import { useTranslation } from '../../i18n'
import type { TranslationKey } from '../../i18n'
import type { UIMessage } from '../../types/chat'
import type { InFlightTool } from '../../stores/chatStore'
import { getToolCategory } from '../../utils/toolCategory'
import { useExpansionState } from '../../stores/expansionStore'

type ToolUse = Extract<UIMessage, { type: 'tool_use' }>
type ToolResult = Extract<UIMessage, { type: 'tool_result' }>
type Thinking = Extract<UIMessage, { type: 'thinking' }>

export type ExploredSummary = {
  reads: number
  lists: number
  searches: number
  recalls: number
  codeIntel: number
  thinkingCount: number
}

type Props = {
  items: UIMessage[]
  resultMap: Map<string, ToolResult>
  summary: ExploredSummary

  isStreaming?: boolean

  inFlightTools?: Readonly<Record<string, InFlightTool>>

  awaitingApprovalTools?: Readonly<Record<string, string>>

  activeThinkingId?: string | null

  sessionId?: string | null

  onLiveThinkingGrow?: () => void
}

const EXPANDED_TAIL_ITEMS = 30

const COUNTERS: Array<{
  key: keyof ExploredSummary
  one: TranslationKey
  many: TranslationKey
}> = [
  { key: 'reads', one: 'explored.readOne', many: 'explored.readMany' },
  { key: 'lists', one: 'explored.listedOne', many: 'explored.listedMany' },
  { key: 'searches', one: 'explored.searchedOne', many: 'explored.searchedMany' },
  { key: 'codeIntel', one: 'explored.codeIntelOne', many: 'explored.codeIntelMany' },
  { key: 'recalls', one: 'explored.recalledOne', many: 'explored.recalledMany' },
  { key: 'thinkingCount', one: 'explored.thoughtOne', many: 'explored.thoughtMany' },
]

export function buildExploredSummary(items: UIMessage[]): ExploredSummary {
  let reads = 0
  let lists = 0
  let searches = 0
  let recalls = 0
  let codeIntel = 0
  let thinkingCount = 0
  for (const item of items) {
    if (item.type === 'thinking') {
      thinkingCount++
      continue
    }
    if (item.type !== 'tool_use') continue
    const cat = getToolCategory(item.toolName)
    if (cat === 'read') reads++
    else if (cat === 'list') lists++
    else if (cat === 'search') searches++
    else if (cat === 'memory_recall') recalls++
    else if (cat === 'code_intel') codeIntel++
  }
  return { reads, lists, searches, recalls, codeIntel, thinkingCount }
}

function isEmptyInput(input: unknown): boolean {
  return input === null || input === undefined || (typeof input === 'object' && Object.keys(input as object).length === 0)
}

function groupIdOf(items: UIMessage[]): string {
  const firstTool = items.find((m): m is ToolUse => m.type === 'tool_use')
  return `explored-${firstTool ? firstTool.toolUseId : items[0]?.id ?? 'empty'}`
}

function ExploredCardImpl({
  items,
  resultMap,
  summary,
  isStreaming = false,
  inFlightTools,
  awaitingApprovalTools,
  activeThinkingId,
  sessionId,
  onLiveThinkingGrow,
}: Props) {
  const t = useTranslation()
  const tracksToolRuns = inFlightTools !== undefined
  const [expanded, setExpanded] = useExpansionState(sessionId, groupIdOf(items), isStreaming)
  const [showEarlier, setShowEarlier] = useState(false)

  const hiddenCount =
    !showEarlier && items.length > EXPANDED_TAIL_ITEMS
      ? items.length - EXPANDED_TAIL_ITEMS
      : 0
  const visibleItems = hiddenCount > 0 ? items.slice(hiddenCount) : items

  const summaryParts = COUNTERS.flatMap(({ key, one, many }) => {
    const n = summary[key]
    if (n <= 0) return []
    return [n === 1 ? t(one) : t(many, { count: n })]
  })
  const summaryText =
    summaryParts.length > 0 ? summaryParts.join(t('explored.join')) : t('explored.empty')

  return (
    <div className="mb-2 min-w-0">
      <button
        type="button"
        onClick={() => setExpanded((v) => !v)}
        aria-expanded={expanded}
        className="flex w-full min-w-0 items-center gap-2 rounded-lg border border-[var(--color-border)]/40 bg-[var(--color-surface-container-low)] px-3 py-1.5 text-left transition-colors hover:bg-[var(--color-surface-container-high)]"
      >
        <span className="material-symbols-outlined shrink-0 text-[14px] text-[var(--color-outline)]">
          travel_explore
        </span>
        <span className="shrink-0 text-[11px] font-semibold text-[var(--color-text-secondary)]">
          {isStreaming ? t('explored.exploring') : t('explored.prefix')}
        </span>
        <span className="min-w-0 flex-1 truncate text-[12px] text-[var(--color-text-secondary)]" title={summaryText}>
          {summaryText}
        </span>
        {isStreaming && (
          <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--color-brand)] animate-pulse-dot" />
        )}
        <span className="material-symbols-outlined shrink-0 text-[14px] text-[var(--color-outline)]">
          {expanded ? 'expand_less' : 'expand_more'}
        </span>
      </button>

      {expanded && (
        <div className="mt-1.5 ml-2 min-w-0 space-y-1.5 border-l border-[var(--color-border)]/40 pl-3">
          {hiddenCount > 0 && (
            <button
              type="button"
              onClick={() => setShowEarlier(true)}
              className="rounded border border-[var(--color-border)]/40 bg-[var(--color-surface-container-low)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-container-high)]"
            >
              {t('explored.showEarlier', { count: hiddenCount })}
            </button>
          )}
          {visibleItems.map((item) => {
            if (item.type === 'thinking') {
              const thinking = item as Thinking
              if (thinking.id === activeThinkingId) {
                return (
                  <ActiveThinkingBlock
                    key={thinking.id}
                    sessionId={sessionId ?? null}
                    onContentGrow={onLiveThinkingGrow}
                    compact
                  />
                )
              }
              return (
                <ThinkingBlock
                  key={thinking.id}
                  content={thinking.content}
                  isActive={false}
                  startedAt={thinking.startedAt}
                  completedAt={thinking.completedAt}
                  sessionId={sessionId ?? null}
                  expansionId={thinking.id}
                  compact
                />
              )
            }
            if (item.type === 'tool_use') {
              const tu = item as ToolUse
              const r = resultMap.get(tu.toolUseId)
              const flight = inFlightTools?.[tu.toolUseId]
              const live = !r && (tracksToolRuns ? flight !== undefined : isStreaming)
              const awaitingApproval =
                live && awaitingApprovalTools !== undefined && tu.toolUseId in awaitingApprovalTools
              const argsStreaming = live && typeof tu.pendingArgs === 'string'
              return (
                <ToolCard
                  key={tu.id}
                  toolName={tu.toolName}
                  toolUseId={tu.toolUseId}
                  input={argsStreaming && isEmptyInput(tu.input) ? tu.pendingArgs : tu.input}
                  result={r ? { content: r.content, isError: r.isError, meta: r.meta } : null}
                  isStreaming={live && !awaitingApproval}
                  argsStreaming={argsStreaming}
                  interrupted={!r && !live}
                  awaitingApproval={awaitingApproval}
                  runStartedAt={flight?.startedAt}
                  codingMode={tu.codingMode}
                  codingModeAuto={tu.codingModeAuto === true}
                  debugSubmode={tu.debugSubmode ?? null}
                  parentSessionId={sessionId}
                  toolTimestamp={tu.timestamp}
                  compact
                />
              )
            }
            return null
          })}
        </div>
      )}
    </div>
  )
}

function areExploredCardPropsEqual(prev: Props, next: Props): boolean {
  if (prev.isStreaming !== next.isStreaming) return false
  if (prev.sessionId !== next.sessionId) return false
  if (prev.onLiveThinkingGrow !== next.onLiveThinkingGrow) return false
  if (prev.items !== next.items) {
    if (prev.items.length !== next.items.length) return false
    for (let i = 0; i < prev.items.length; i++) {
      if (prev.items[i] !== next.items[i]) return false
    }
  }
  const prevActiveInside =
    prev.activeThinkingId != null &&
    prev.items.some((m) => m.type === 'thinking' && m.id === prev.activeThinkingId)
  const nextActiveInside =
    next.activeThinkingId != null &&
    next.items.some((m) => m.type === 'thinking' && m.id === next.activeThinkingId)
  if (prevActiveInside !== nextActiveInside) return false
  if (nextActiveInside && prev.activeThinkingId !== next.activeThinkingId) return false
  if (prev.resultMap !== next.resultMap) {
    for (const item of next.items) {
      if (item.type === 'tool_use') {
        if (prev.resultMap.get(item.toolUseId) !== next.resultMap.get(item.toolUseId)) {
          return false
        }
      }
    }
  }
  if (
    prev.inFlightTools !== next.inFlightTools ||
    prev.awaitingApprovalTools !== next.awaitingApprovalTools
  ) {
    if ((prev.inFlightTools === undefined) !== (next.inFlightTools === undefined)) return false
    for (const item of next.items) {
      if (item.type !== 'tool_use') continue
      if (prev.inFlightTools?.[item.toolUseId] !== next.inFlightTools?.[item.toolUseId]) {
        return false
      }
      if (
        prev.awaitingApprovalTools?.[item.toolUseId] !==
        next.awaitingApprovalTools?.[item.toolUseId]
      ) {
        return false
      }
    }
  }
  if (prev.summary !== next.summary) {
    if (
      prev.summary.reads !== next.summary.reads ||
      prev.summary.lists !== next.summary.lists ||
      prev.summary.searches !== next.summary.searches ||
      prev.summary.recalls !== next.summary.recalls ||
      prev.summary.codeIntel !== next.summary.codeIntel ||
      prev.summary.thinkingCount !== next.summary.thinkingCount
    ) {
      return false
    }
  }
  return true
}

export const ExploredCard = memo(ExploredCardImpl, areExploredCardPropsEqual)
