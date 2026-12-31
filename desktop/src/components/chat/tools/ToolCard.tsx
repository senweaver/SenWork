// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import {
  memo,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ComponentType,
  type ReactNode,
} from 'react'
import { useTranslation, type TranslationKey } from '../../../i18n'
import type { ToolRunMeta } from '../../../types/chat'
import {
  getCategoryIcon,
  getToolCategory,
  type ToolCategory,
} from '../../../utils/toolCategory'
import { Popover } from '../../shared/Popover'
import { useExpansionState } from '../../../stores/expansionStore'
import { useLiveToolOutput } from '../../../stores/liveToolOutputStore'
import {
  planToolEditUndo,
  useToolEditState,
  type ToolEditUndoPlan,
} from '../../../stores/toolEditIndex'
import { useChatStore } from '../../../stores/chatStore'
import { useUIStore } from '../../../stores/uiStore'
import type { ToolViewProps, Translator } from './ToolViewProps'
import { ReadHeader, ReadDetail, getReadVerb } from './ReadToolView'
import { SearchHeader, SearchDetail, getSearchHoverContent, getSearchVerb } from './SearchToolView'
import { ListHeader, ListDetail } from './ListToolView'
import { EditHeader, EditDetail, EditActions, getEditVerb } from './EditToolView'
import { ExecHeader, ExecDetail, ExecActions } from './ExecToolView'
import { ProcessHeader, ProcessDetail } from './ProcessToolView'
import { WebHeader, WebDetail } from './WebToolView'
import { WebSearchHeader, WebSearchDetail } from './WebSearchToolView'
import {
  extractCommand,
  hasMeaningfulContent,
  isWebSearchTool,
  normalizeToolInput,
} from '../../../utils/toolFormatters'
import { MemoryRecallHeader, MemoryRecallDetail } from './MemoryRecallView'
import { PlanHeader, PlanDetail } from './PlanToolView'
import { TaskHeader, TaskDetail } from './TaskToolView'
import { SpawnWorkersHeader, SpawnWorkersDetail } from './SpawnWorkersToolView'
import { TodoListHeader, TodoListDetail } from './TodoListToolView'
import { GenericHeader, GenericDetail } from './GenericToolView'
import { RunningToolTimer } from './RunningToolTimer'
import { GitHeader, GitDetail } from './GitToolView'
import { DiagnosticsHeader, DiagnosticsDetail } from './DiagnosticsToolView'
import { CodeIntelHeader, CodeIntelDetail } from './CodeIntelToolView'
import { SessionsHeader, SessionsDetail } from './SessionsToolView'
import { CommunicationHeader, CommunicationDetail } from './CommunicationToolView'
import { FlowHeader, FlowDetail } from './FlowToolView'
import { ModelHeader, ModelDetail } from './ModelToolView'
import { McpHeader, McpDetail } from './McpToolView'
import { MemoryOtherHeader, MemoryOtherDetail } from './MemoryOtherToolView'
import { IntegrationHeader, IntegrationDetail } from './IntegrationToolView'
import { OpsHeader, OpsDetail } from './OpsToolView'
import { DocumentHeader, DocumentDetail } from './DocumentToolView'
import { CURATOR_TOOL_NAMES, CuratorHeader, CuratorDetail } from './CuratorToolView'
import { ToolChip } from './ToolPrimitives'

type Renderer = {
  Header: ComponentType<ToolViewProps>
  Detail: ComponentType<ToolViewProps>
  Actions?: ComponentType<ToolViewProps>
  alwaysExpandable?: boolean
  getHoverContent?: (props: ToolViewProps) => ReactNode | null
  getVerb?: (props: ToolViewProps, t: Translator) => string | null
}

function WebCategoryHeader(props: ToolViewProps) {
  return isWebSearchTool(props.toolName) ? <WebSearchHeader {...props} /> : <WebHeader {...props} />
}

function WebCategoryDetail(props: ToolViewProps) {
  return isWebSearchTool(props.toolName) ? <WebSearchDetail {...props} /> : <WebDetail {...props} />
}

const RENDERERS: Record<ToolCategory, Renderer> = {
  read: { Header: ReadHeader, Detail: ReadDetail, alwaysExpandable: true, getVerb: getReadVerb },
  list: { Header: ListHeader, Detail: ListDetail },
  search: {
    Header: SearchHeader,
    Detail: SearchDetail,
    getHoverContent: getSearchHoverContent,
    getVerb: getSearchVerb,
  },
  web: { Header: WebCategoryHeader, Detail: WebCategoryDetail, alwaysExpandable: true },
  edit: { Header: EditHeader, Detail: EditDetail, Actions: EditActions, alwaysExpandable: true, getVerb: getEditVerb },
  exec: { Header: ExecHeader, Detail: ExecDetail, Actions: ExecActions, alwaysExpandable: true },
  process: { Header: ProcessHeader, Detail: ProcessDetail, alwaysExpandable: true },
  memory_recall: { Header: MemoryRecallHeader, Detail: MemoryRecallDetail },
  memory_other: { Header: MemoryOtherHeader, Detail: MemoryOtherDetail },
  plan: { Header: PlanHeader, Detail: PlanDetail, alwaysExpandable: true },
  tasks: { Header: TodoListHeader, Detail: TodoListDetail, alwaysExpandable: true },
  task: { Header: TaskHeader, Detail: TaskDetail, alwaysExpandable: true },
  mcp: { Header: McpHeader, Detail: McpDetail },
  git: { Header: GitHeader, Detail: GitDetail, alwaysExpandable: true },
  diagnostics: { Header: DiagnosticsHeader, Detail: DiagnosticsDetail },
  sessions: { Header: SessionsHeader, Detail: SessionsDetail },
  comm: { Header: CommunicationHeader, Detail: CommunicationDetail, alwaysExpandable: true },
  flow: { Header: FlowHeader, Detail: FlowDetail },
  code_intel: { Header: CodeIntelHeader, Detail: CodeIntelDetail },
  model: { Header: ModelHeader, Detail: ModelDetail, alwaysExpandable: true },
  integration: { Header: IntegrationHeader, Detail: IntegrationDetail, alwaysExpandable: true },
  ops: { Header: OpsHeader, Detail: OpsDetail, alwaysExpandable: true },
  other: { Header: GenericHeader, Detail: GenericDetail },
}

const SPAWN_WORKERS_RENDERER: Renderer = {
  Header: SpawnWorkersHeader,
  Detail: SpawnWorkersDetail,
  alwaysExpandable: true,
}

const DOCUMENT_RENDERER: Renderer = {
  Header: DocumentHeader,
  Detail: DocumentDetail,
  alwaysExpandable: true,
}

const CURATOR_RENDERER: Renderer = {
  Header: CuratorHeader,
  Detail: CuratorDetail,
  alwaysExpandable: true,
}

const VERB_KEYS: Record<ToolCategory, TranslationKey> = {
  read: 'tool.verb.read',
  list: 'tool.verb.listed',
  search: 'tool.verb.searched',
  web: 'tool.verb.fetched',
  edit: 'tool.verb.edited',
  exec: 'tool.verb.ran',
  process: 'tool.verb.process',
  memory_recall: 'tool.verb.recalled',
  memory_other: 'tool.verb.memory',
  plan: 'tool.verb.planned',
  tasks: 'tool.verb.tasks',
  task: 'tool.verb.delegated',
  mcp: 'tool.verb.mcp',
  git: 'tool.verb.git',
  diagnostics: 'tool.verb.diagnosed',
  sessions: 'tool.verb.sessionsed',
  comm: 'tool.verb.communicated',
  flow: 'tool.verb.flowed',
  code_intel: 'tool.verb.codeIntel',
  model: 'tool.verb.modelConfig',
  integration: 'tool.verb.integration',
  ops: 'tool.verb.ops',
  other: 'tool.verb.tool',
}

type Props = ToolViewProps & {
  defaultExpanded?: boolean
}

type ModeBadge = { label: string; className: string }

const AUTO_BADGE_CLASS = 'bg-[var(--color-success)]/12 text-[var(--color-success)]'
const READ_ONLY_BADGE_CLASS = 'bg-[var(--color-secondary)]/12 text-[var(--color-secondary)]'
const CHECKPOINT_BADGE_CLASS = 'bg-[var(--color-warning)]/12 text-[var(--color-warning)]'
const MODE_BADGE_CLASS = 'bg-[var(--color-primary)]/10 text-[var(--color-primary)]'
const NEUTRAL_BADGE_CLASS = 'bg-[var(--color-surface-container-high)] text-[var(--color-text-tertiary)]'

const MODE_BADGE_STYLES: Record<string, { labelKey: TranslationKey; className: string }> = {
  agent: { labelKey: 'tool.modeBadge.agent', className: AUTO_BADGE_CLASS },
  harness: { labelKey: 'tool.modeBadge.harness', className: AUTO_BADGE_CLASS },
  vibe: { labelKey: 'tool.modeBadge.vibe', className: AUTO_BADGE_CLASS },
  plan: { labelKey: 'tool.modeBadge.plan', className: READ_ONLY_BADGE_CLASS },
  ask: { labelKey: 'tool.modeBadge.ask', className: READ_ONLY_BADGE_CLASS },
  quick: { labelKey: 'tool.modeBadge.quick', className: READ_ONLY_BADGE_CLASS },
  pair: { labelKey: 'tool.modeBadge.pair', className: CHECKPOINT_BADGE_CLASS },
  debug: { labelKey: 'tool.modeBadge.debug', className: MODE_BADGE_CLASS },
  curator: { labelKey: 'tool.modeBadge.curator', className: MODE_BADGE_CLASS },
  spec: { labelKey: 'tool.modeBadge.spec', className: MODE_BADGE_CLASS },
  architect: { labelKey: 'tool.modeBadge.architect', className: MODE_BADGE_CLASS },
  tdd: { labelKey: 'tool.modeBadge.tdd', className: MODE_BADGE_CLASS },
  context: { labelKey: 'tool.modeBadge.context', className: MODE_BADGE_CLASS },
  mvai: { labelKey: 'tool.modeBadge.mvai', className: MODE_BADGE_CLASS },
  auto: { labelKey: 'tool.modeBadge.autoMode', className: MODE_BADGE_CLASS },
}

const DEBUG_SUBMODE_LABEL_KEYS: Record<string, TranslationKey> = {
  auto: 'debug.card.submode.auto',
  'code-review': 'debug.card.submode.codeReview',
  'security-review': 'debug.card.submode.securityReview',
  e2e: 'debug.card.submode.e2e',
  performance: 'debug.card.submode.performance',
}

function getModeBadge(
  mode: string | null | undefined,
  autoRouted: boolean,
  debugSubmode: string | null | undefined,
  t: Translator,
): ModeBadge | null {
  const raw = (mode ?? '').trim()
  if (!raw) return null
  const id = raw.toLowerCase()
  const style = MODE_BADGE_STYLES[id]
  const modeLabel = style ? t(style.labelKey) : raw
  const submode = (debugSubmode ?? '').trim()
  const submodeKey = submode ? DEBUG_SUBMODE_LABEL_KEYS[submode.toLowerCase()] : undefined
  const submodeLabel = submodeKey ? t(submodeKey) : submode
  const detailed = submodeLabel ? `${modeLabel} · ${submodeLabel}` : modeLabel
  return {
    label:
      autoRouted && id !== 'auto' ? t('tool.modeBadge.autoRouted', { mode: detailed }) : detailed,
    className: style?.className ?? NEUTRAL_BADGE_CLASS,
  }
}

function fileBaseName(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, '')
  const name = trimmed.split(/[\\/]/).pop()
  return name && name.length > 0 ? name : path
}

const UNDO_CONFLICT_NAME_LIMIT = 4

function summarizeFileNames(paths: readonly string[]): string {
  const names = paths.slice(0, UNDO_CONFLICT_NAME_LIMIT).map(fileBaseName)
  const rest = paths.length - names.length
  return rest > 0 ? `${names.join(', ')} +${rest}` : names.join(', ')
}

function resolveRenderer(toolName: string, category: ToolCategory): Renderer {
  if (toolName === 'spawn_workers') return SPAWN_WORKERS_RENDERER
  if (toolName === 'document_convert') return DOCUMENT_RENDERER
  if (CURATOR_TOOL_NAMES.has(toolName)) return CURATOR_RENDERER
  return RENDERERS[category]
}

function ToolCardImpl({
  toolName,
  toolUseId,
  input: rawInput,
  result,
  isStreaming = false,
  argsStreaming = false,
  interrupted = false,
  awaitingApproval = false,
  runStartedAt,
  liveOutput,
  codingMode,
  codingModeAuto = false,
  debugSubmode,
  compact = false,
  defaultExpanded,
  parentSessionId,
  toolTimestamp,
  childCalls,
  childResults,
}: Props) {
  const t = useTranslation()
  const detailId = useId()
  const input = useMemo(() => normalizeToolInput(rawInput), [rawInput])
  const category = getToolCategory(toolName)
  const renderer = resolveRenderer(toolName, category)
  const waitingApproval = awaitingApproval && !result && !interrupted
  const running = isStreaming && !result && !interrupted && !waitingApproval
  const wasInterrupted = (interrupted && !result) || result?.meta?.interrupted === true
  const receivingArgs = argsStreaming && !result
  const storedLiveOutput = useLiveToolOutput(result ? null : parentSessionId, toolUseId)
  const effectiveLiveOutput = liveOutput ?? storedLiveOutput
  const hasLiveOutput = Boolean(effectiveLiveOutput && effectiveLiveOutput.length > 0)
  const liveExpanded =
    !compact &&
    !wasInterrupted &&
    (running || waitingApproval || receivingArgs) &&
    (category === 'edit' ||
      (category === 'exec' && (extractCommand(input).length > 0 || hasLiveOutput)))
  const [expanded, setExpanded] = useExpansionState(
    parentSessionId,
    toolUseId,
    liveExpanded || (defaultExpanded ?? false),
  )
  const editState = useToolEditState(
    category === 'edit' && result && !result.isError && !compact ? parentSessionId : null,
    toolUseId,
  )
  const undoToolEdits = useChatStore((s) => s.undoToolEdits)
  const [undoing, setUndoing] = useState(false)
  const [undoPlan, setUndoPlan] = useState<ToolEditUndoPlan | null>(null)
  const undoCancelRef = useRef<HTMLButtonElement>(null)
  const undoArmed = undoPlan !== null && editState === 'active'

  useEffect(() => {
    if (undoArmed) undoCancelRef.current?.focus({ preventScroll: true })
  }, [undoArmed])

  const readUndoPlan = (): ToolEditUndoPlan =>
    planToolEditUndo(
      parentSessionId ? useChatStore.getState().sessions[parentSessionId]?.messages : undefined,
      toolUseId,
    )

  const requestUndo = () => {
    if (!parentSessionId || undoing) return
    const plan = readUndoPlan()
    if (plan.files.length === 0) return
    setUndoPlan(plan)
  }

  const cancelUndo = () => setUndoPlan(null)

  const confirmUndo = () => {
    if (!parentSessionId || undoing || !undoPlan) return
    const latest = readUndoPlan()
    if (latest.files.length === 0) {
      setUndoPlan(null)
      return
    }
    const knownConflicts = new Set(undoPlan.conflictingFiles)
    if (latest.conflictingFiles.some((file) => !knownConflicts.has(file))) {
      setUndoPlan(latest)
      return
    }
    setUndoPlan(null)
    setUndoing(true)
    undoToolEdits(parentSessionId, toolUseId)
      .catch((err: unknown) => {
        useUIStore.getState().addToast({
          type: 'error',
          message: t('tool.undo.failed', {
            message: err instanceof Error ? err.message : String(err),
          }),
          duration: 5000,
        })
      })
      .finally(() => setUndoing(false))
  }

  const childProps: ToolViewProps = {
    toolName,
    toolUseId,
    input,
    result: result ?? null,
    isStreaming: running,
    argsStreaming,
    interrupted: wasInterrupted,
    awaitingApproval: waitingApproval,
    runStartedAt,
    liveOutput: effectiveLiveOutput,
    codingMode,
    codingModeAuto,
    debugSubmode,
    compact,
    parentSessionId,
    toolTimestamp,
    childCalls,
    childResults,
  }

  const icon =
    toolName === 'spawn_workers'
      ? 'smart_toy'
      : toolName === 'document_convert'
        ? 'swap_horiz'
        : getCategoryIcon(category)
  const verb =
    toolName === 'spawn_workers'
      ? t('chat.workers.spawnVerb')
      : toolName === 'document_convert'
        ? t('tool.verb.converted')
        : renderer.getVerb?.(childProps, t) ?? t(VERB_KEYS[category])
  const modeBadge = compact ? null : getModeBadge(codingMode, codingModeAuto, debugSubmode, t)
  const hasOutput = hasMeaningfulContent(result?.content)
  const expandable = renderer.alwaysExpandable === true || hasOutput || hasLiveOutput
  const hideVerb = category === 'web'

  const suppressListCard =
    category === 'list' &&
    !running &&
    !argsStreaming &&
    !wasInterrupted &&
    result != null &&
    !result.isError &&
    !hasOutput

  const getHoverContent = renderer.getHoverContent
  const hoverContent = useMemo(
    () => (getHoverContent ? getHoverContent({ toolName, toolUseId, input, result: result ?? null }) : null),
    [getHoverContent, toolName, toolUseId, input, result],
  )

  if (suppressListCard) return null

  const detailEnabled = expandable && expanded
  const toggle = () => {
    if (expandable) setExpanded((v) => !v)
  }
  const Actions = renderer.Actions

  const header = (
    <div
      className={`flex w-full min-w-0 items-center ${compact ? 'rounded-md' : ''} ${
        expandable || hoverContent ? 'cursor-pointer hover:bg-[var(--color-surface-hover)]/50' : ''
      } transition-colors`}
      onClick={expandable ? toggle : undefined}
    >
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation()
          toggle()
        }}
        aria-expanded={expandable ? expanded : undefined}
        aria-controls={expandable ? detailId : undefined}
        disabled={!expandable}
        className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1 rounded-md py-1.5 pl-3 pr-1 text-left disabled:cursor-default focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-brand)]"
      >
        <span className="material-symbols-outlined shrink-0 text-[14px] text-[var(--color-outline)]">{icon}</span>
        {!hideVerb && (
          <span className="shrink-0 text-[11px] font-semibold text-[var(--color-text-secondary)]">{verb}</span>
        )}
        {modeBadge && (
          <span
            className={`min-w-0 max-w-full truncate rounded-full px-1.5 py-0.5 text-[11px] font-medium ${modeBadge.className}`}
            title={t('tool.modeBadge.title', { mode: modeBadge.label })}
          >
            {modeBadge.label}
          </span>
        )}
        <renderer.Header {...childProps} />
        {receivingArgs && !wasInterrupted && (
          <ToolChip tone="accent" pulse mono={false}>
            {t('tool.status.receivingArgs')}
          </ToolChip>
        )}
        {waitingApproval && !receivingArgs && (
          <ToolChip tone="warning" mono={false}>
            {t('tool.status.awaitingApproval')}
          </ToolChip>
        )}
        {wasInterrupted && (
          <ToolChip tone="warning" mono={false}>
            {t('tool.status.interrupted')}
          </ToolChip>
        )}
        {running && !receivingArgs && (
          <RunningToolTimer
            toolName={toolName}
            input={input}
            startedAt={runStartedAt ?? toolTimestamp}
          />
        )}
        {result?.isError && (
          <span
            className="material-symbols-outlined shrink-0 text-[14px] text-[var(--color-error)]"
            title={t('tool.status.failed')}
          >
            error
          </span>
        )}
      </button>
      {Actions && (
        <span className="flex shrink-0 items-center gap-1" onClick={(e) => e.stopPropagation()}>
          <Actions {...childProps} />
        </span>
      )}
      {editState === 'active' && (
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation()
            requestUndo()
          }}
          disabled={undoing || undoArmed}
          aria-expanded={undoArmed}
          title={t('tool.undo.title')}
          className="mr-1 flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[10px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)] disabled:opacity-50"
        >
          <span className="material-symbols-outlined text-[13px]" aria-hidden>
            undo
          </span>
          {undoing ? t('tool.undo.pending') : t('tool.undo.label')}
        </button>
      )}
      {editState === 'reverted' && (
        <span className="mr-1 shrink-0">
          <ToolChip tone="warning" mono={false}>
            {t('tool.undo.reverted')}
          </ToolChip>
        </span>
      )}
      {expandable ? (
        <span className="material-symbols-outlined shrink-0 pl-1 pr-2.5 text-[14px] text-[var(--color-outline)]" aria-hidden>
          {expanded ? 'expand_less' : 'expand_more'}
        </span>
      ) : (
        <span className="w-2 shrink-0" aria-hidden />
      )}
    </div>
  )

  const containerClassName = compact
    ? 'mb-1 min-w-0 last:mb-0'
    : 'mb-2 min-w-0 overflow-hidden rounded-lg border border-[var(--color-border)]/50 bg-[var(--color-surface-container-lowest)]'

  return (
    <div className={containerClassName}>
      {hoverContent ? (
        <Popover content={hoverContent} trigger="hover" minWidth={320} maxWidth={560}>
          {header}
        </Popover>
      ) : (
        header
      )}
      {undoArmed && undoPlan && (
        <div
          role="alertdialog"
          aria-live="polite"
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.stopPropagation()
              cancelUndo()
            }
          }}
          className="flex min-w-0 flex-wrap items-center justify-end gap-2 border-t border-[var(--color-warning)]/35 bg-[var(--color-warning-container)]/30 px-3 py-1.5 text-[11px] text-[var(--color-text-primary)]"
        >
          <div className="mr-auto min-w-0 [overflow-wrap:anywhere]">
            <div title={undoPlan.files.join('\n')}>
              {t('tool.undo.confirmPrompt', { count: undoPlan.files.length })}
            </div>
            {undoPlan.conflictingFiles.length > 0 && (
              <div
                className="mt-0.5 flex items-start gap-1 font-medium text-[var(--color-error)]"
                title={undoPlan.conflictingFiles.join('\n')}
              >
                <span className="material-symbols-outlined shrink-0 text-[13px] leading-[15px]" aria-hidden>
                  warning
                </span>
                <span className="min-w-0">
                  {t('tool.undo.conflictWarning', {
                    files: summarizeFileNames(undoPlan.conflictingFiles),
                  })}
                </span>
              </div>
            )}
          </div>
          <button
            ref={undoCancelRef}
            type="button"
            onClick={cancelUndo}
            className="shrink-0 rounded-md px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
          >
            {t('common.cancel')}
          </button>
          <button
            type="button"
            onClick={confirmUndo}
            className="shrink-0 rounded-md border border-[var(--color-error)]/40 px-2 py-0.5 text-[11px] font-medium text-[var(--color-error)] hover:bg-[var(--color-error)]/10"
          >
            {t('tool.undo.confirm')}
          </button>
        </div>
      )}
      {detailEnabled && (
        <div
          id={detailId}
          className={
            compact
              ? 'mt-1.5 ml-6 min-w-0 rounded-md border border-[var(--color-border)]/40 bg-[var(--color-surface-container-lowest)] px-3 py-2'
              : 'min-w-0 border-t border-[var(--color-border)]/60 px-3 py-2.5'
          }
        >
          <renderer.Detail {...childProps} />
        </div>
      )}
    </div>
  )
}

function sameMeta(a: ToolViewProps['result'], b: ToolViewProps['result']): boolean {
  const ma = a?.meta
  const mb = b?.meta
  if (ma === mb) return true
  if (!ma || !mb) return false
  return (
    ma.exitCode === mb.exitCode &&
    ma.durationMs === mb.durationMs &&
    ma.truncated === mb.truncated &&
    ma.fullOutputRef === mb.fullOutputRef &&
    ma.cwd === mb.cwd &&
    ma.timedOut === mb.timedOut &&
    ma.interrupted === mb.interrupted &&
    sameImages(ma.images, mb.images)
  )
}

function sameImages(a: ToolRunMeta['images'], b: ToolRunMeta['images']): boolean {
  if (a === b) return true
  if (!a || !b || a.length !== b.length) return false
  for (let i = 0; i < a.length; i++) {
    const x = a[i]!
    const y = b[i]!
    if (
      x.path !== y.path ||
      x.mime !== y.mime ||
      x.width !== y.width ||
      x.height !== y.height ||
      x.bytes !== y.bytes
    ) {
      return false
    }
  }
  return true
}

function areToolCardPropsEqual(prev: Props, next: Props): boolean {
  if (prev.toolName !== next.toolName) return false
  if (prev.toolUseId !== next.toolUseId) return false
  if (prev.input !== next.input) return false
  if (prev.isStreaming !== next.isStreaming) return false
  if (prev.argsStreaming !== next.argsStreaming) return false
  if (prev.interrupted !== next.interrupted) return false
  if (Boolean(prev.awaitingApproval) !== Boolean(next.awaitingApproval)) return false
  if (prev.runStartedAt !== next.runStartedAt) return false
  if (prev.liveOutput !== next.liveOutput) return false
  if (prev.codingMode !== next.codingMode) return false
  if (Boolean(prev.codingModeAuto) !== Boolean(next.codingModeAuto)) return false
  if ((prev.debugSubmode ?? null) !== (next.debugSubmode ?? null)) return false
  if (prev.compact !== next.compact) return false
  if (prev.defaultExpanded !== next.defaultExpanded) return false
  if (prev.parentSessionId !== next.parentSessionId) return false
  if (prev.toolTimestamp !== next.toolTimestamp) return false
  if (prev.result !== next.result) {
    if (!prev.result || !next.result) return false
    if (prev.result.content !== next.result.content || prev.result.isError !== next.result.isError) {
      return false
    }
    if (!sameMeta(prev.result, next.result)) return false
  }
  if (prev.childCalls !== next.childCalls) {
    if (!prev.childCalls || !next.childCalls || prev.childCalls.length !== next.childCalls.length) {
      return false
    }
    for (let i = 0; i < prev.childCalls.length; i++) {
      if (prev.childCalls[i] !== next.childCalls[i]) return false
    }
  }
  if (prev.childResults !== next.childResults) {
    if (!prev.childResults || !next.childResults || prev.childResults.size !== next.childResults.size) {
      return false
    }
    for (const [key, value] of prev.childResults) {
      if (next.childResults.get(key) !== value) return false
    }
  }
  return true
}

export const ToolCard = memo(ToolCardImpl, areToolCardPropsEqual)
