// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useState, useRef, useEffect, useCallback, useMemo } from 'react'
import { useShallow } from 'zustand/react/shallow'
import { useTranslation } from '../../i18n'
import { useChatStore, isAskQuestionToolName } from '../../stores/chatStore'
import { useTabStore } from '../../stores/tabStore'
import { useUIStore } from '../../stores/uiStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useSessionRuntimeStore, DRAFT_RUNTIME_SELECTION_KEY } from '../../stores/sessionRuntimeStore'
import { useWorkTopicStore } from '../../stores/workTopicStore'
import { buildMediaDirective } from '../../lib/mediaDirective'
import { sessionContextReady, useActiveContentScene, useSessionContextStore } from '../../stores/sessionContextStore'
import { skillsApi } from '../../api/skills'
import { useTeamStore } from '../../stores/teamStore'
import { useProviderStore } from '../../stores/providerStore'
import { sessionsApi } from '../../api/sessions'
import { anyProviderHasModel } from '../../utils/modelAvailability'
import { isValidRuntimeSelection } from '../../utils/runtimeSelection'
import { CodingModeSelector } from '../controls/CodingModeSelector'
import { ModelSelector } from '../controls/ModelSelector'
import { PermissionModeSelector } from '../controls/PermissionModeSelector'
import { ComposerDictation } from './ComposerDictation'
import { CODING_MODE_ACCENT } from '../../types/codingMode'
import type { AttachmentRef } from '../../types/chat'
import { AttachmentGallery } from './AttachmentGallery'
import { ProjectContextChip } from '../shared/ProjectContextChip'
import { DirectoryPicker } from '../shared/DirectoryPicker'
import { DebugInlineControls } from '../debug/DebugInlineControls'
import { useDebugStore } from '../../stores/debugStore'
import { SessionContextBar } from './SessionContextBar'
import { openPage, openWorkCenter } from '../../lib/navigation'
import { ComposerActions } from './ComposerActions'
import { ComposerReferences } from './ComposerReferences'
import { FileSearchMenu, type FileSearchMenuHandle } from './FileSearchMenu'
import { RichComposer, type RichComposerHandle } from './RichComposer'
import { registerComposerFocus } from './composerFocus'
import { SESSION_REF_PREFIX, extractSkillRequests, buildSkillPrefill, isSessionRef, makeCredToken, parseRefSegments, sessionIdFromRef, skillPlaceholderSelection, toRelativeRefPath } from './composerRefs'
import { isImageFileName } from '../../lib/clipboardImage'
import { useFileDragStore } from '../../stores/fileDragStore'
import { LocalSlashCommandPanel, type LocalSlashCommandName } from './LocalSlashCommandPanel'
import { PrivacyBanner } from './PrivacyBanner'
import { ReviewCard } from './ReviewCard'
import { WorkersStrip } from './WorkersStrip'
import { TokenUsageRing } from './TokenUsageRing'
import { WorkspaceQueuePanel } from './WorkspaceQueuePanel'
import {
  filterSlashCommands,
  findSlashTrigger,
  localizedFallbackSlashCommands,
  mergeSlashCommands,
  replaceSlashToken,
  resolveSlashUiAction,
} from './composerUtils'
import {
  NEW_SESSION_DRAFT_KEY,
  useDraftStore,
  type DraftAttachment,
} from '../../stores/draftStore'
import { ensureSessionStateCleanup } from '../../lib/sessionStateCleanup'
import { useSpaceAbove } from '../../lib/useSpaceAbove'
import { isCredentialGroup } from '../../api/credentials'
import { useCredentialsStore } from '../../stores/credentialsStore'
import { useBrowserPanelStore } from '../../stores/browserPanelStore'
import { dockListTabs, type BrowserDockTabInfo } from '../../lib/browserDock'
import { bindDebugTab, unbindDebugTab, bindPrototypeRef, bindPrototypeFigma, unbindPrototypeRef } from '../../lib/debugTabBind'
import { resolveReplacedSessionId, switchEmptySessionWorkDir } from '../../lib/sessionWorkDir'
import { COMPOSER_FILL_EVENT, takePendingFill, type ComposerFillDetail } from '../../lib/composerBus'
import {
  MINIMAL_EVENT_WORKDIR_CHANGE,
  emitMinimalEvent,
  type MinimalWorkDirChangePayload,
} from '../../lib/minimalMode'

type GitInfo = { branch: string | null; repoName: string | null; workDir: string; changedFiles: number }

type Attachment = {
  id: string
  name: string
  type: 'image' | 'file'
  mimeType?: string
  previewUrl?: string
  data?: string
  path?: string
}


type SendMessage = ReturnType<typeof useChatStore.getState>['sendMessage']

type ComposerSubmit = (...args: Parameters<SendMessage>) => void | Promise<boolean>

function mediaGenerationPrompt(scene: string, request: string): string | null {
  if (scene !== 'work' && scene !== 'create') return null
  return buildMediaDirective(useWorkTopicStore.getState().topic, request)
}

type ChatInputProps = {
  variant?: 'default' | 'hero'
  embedded?: boolean
  onSubmit?: ComposerSubmit
  draftWorkDir?: string
  onDraftWorkDirChange?: (path: string) => void
  draftHandoffRef?: { current: string | null }
}

const EMPTY_DOCK_TABS: BrowserDockTabInfo[] = []
const EMPTY_SLASH_COMMANDS: Array<{ name: string; description: string }> = []
const DRAFT_SAVE_DEBOUNCE_MS = 300
const SLASH_LIST_MAX_HEIGHT = 300
const SLASH_LIST_MIN_HEIGHT = 96
const SLASH_MENU_CHROME_HEIGHT = 44

ensureSessionStateCleanup()

function toDraftAttachments(list: Attachment[]): DraftAttachment[] {
  return list.map((attachment) => {
    const out: DraftAttachment = { type: attachment.type, name: attachment.name }
    if (attachment.path) out.path = attachment.path
    if (attachment.mimeType) out.mimeType = attachment.mimeType
    if (attachment.data) out.data = attachment.data
    return out
  })
}

const EMPTY_SKILLS: string[] = []

function referenceTokenSignature(value: string): string {
  let signature = ''
  for (const segment of parseRefSegments(value)) {
    if (segment.type === 'ref') signature += `${segment.name}\u0000${segment.relPath}\u0001`
  }
  return signature
}

function fromDraftAttachments(key: string, list: DraftAttachment[]): Attachment[] {
  const stamp = Date.now()
  return list
    .filter((attachment) => Boolean(attachment.data || attachment.path))
    .map((attachment, index) => ({
      id: `draft-${key}-${index}-${stamp}`,
      name: attachment.name,
      type: attachment.type,
      mimeType: attachment.mimeType,
      previewUrl: attachment.type === 'image' ? attachment.data : undefined,
      data: attachment.data,
      path: attachment.path,
    }))
}

export function ChatInput({
  variant = 'default',
  embedded = false,
  onSubmit,
  draftWorkDir,
  onDraftWorkDirChange,
  draftHandoffRef,
}: ChatInputProps) {
  const t = useTranslation()
  const zhComposer = useSettingsStore(s => s.locale).startsWith('zh')
  const inputRef = useRef('')
  const [hasText, setHasText] = useState(false)
  const [referenceText, setReferenceText] = useState('')
  const setInput = useCallback((value: string) => {
    inputRef.current = value
    const nonEmpty = value.trim().length > 0
    setHasText((prev) => (prev === nonEmpty ? prev : nonEmpty))
    const signature = referenceTokenSignature(value)
    setReferenceText((prev) => (referenceTokenSignature(prev) === signature ? prev : value))
  }, [])
  const [attachments, setAttachments] = useState<Attachment[]>([])
  const [slashMenuOpen, setSlashMenuOpen] = useState(false)
  const [fileSearchOpen, setFileSearchOpen] = useState(false)
  const [localSlashPanel, setLocalSlashPanel] = useState<LocalSlashCommandName | null>(null)
  const [atFilter, setAtFilter] = useState('')
  const [atCursorPos, setAtCursorPos] = useState(-1)
  const [atStartPos, setAtStartPos] = useState(-1)
  const [slashFilter, setSlashFilter] = useState('')
  const [slashSelectedIndex, setSlashSelectedIndex] = useState(0)
  const slashNavigatedRef = useRef(false)
  const composingRef = useRef(false)
  const composerRef = useRef<RichComposerHandle>(null)
  const pendingHiddenPromptRef = useRef<string | null>(null)
  const caretRef = useRef(0)
  const historyCursorRef = useRef(-1)
  const historyDraftRef = useRef<string | null>(null)
  const slashMenuRef = useRef<HTMLDivElement | null>(null)
  const slashMenuAnchorRef = useRef<HTMLDivElement | null>(null)
  const fileSearchRef = useRef<FileSearchMenuHandle>(null)
  const slashItemRefs = useRef<(HTMLButtonElement | null)[]>([])
  const composerRootRef = useRef<HTMLDivElement>(null)
  const composerCardRef = useRef<HTMLDivElement>(null)
  const storeSendMessage = useChatStore((s) => s.sendMessage)
  const sendMessage: ComposerSubmit = onSubmit ?? storeSendMessage
  const stopGeneration = useChatStore((s) => s.stopGeneration)
  const activeTabId = useTabStore((s) => s.activeTabId)
  const sessionView = useChatStore(
    useShallow((s) => {
      const st = activeTabId ? s.sessions[activeTabId] : undefined
      return {
        chatState: st?.chatState ?? 'idle',
        stopRequested: st?.stopRequested ?? false,
        slashCommands: st?.slashCommands,
        composerPrefill: st?.composerPrefill ?? null,
        pendingPermission: st?.pendingPermission ?? null,
      }
    }),
  )
  const chatState = sessionView.chatState
  const stopRequested = sessionView.stopRequested
  const [workspaceSkills, setWorkspaceSkills] = useState<Array<{ name: string; description: string }>>(EMPTY_SLASH_COMMANDS)
  const slashCommands = useMemo(() => {
    const commands = sessionView.slashCommands ?? EMPTY_SLASH_COMMANDS
    return [...commands, ...workspaceSkills.filter(skill => !commands.some(command => command.name === skill.name))]
  }, [sessionView.slashCommands, workspaceSkills])
  const composerPrefill = sessionView.composerPrefill
  const globalCodingMode = useSettingsStore((s) => s.codingMode)
  const globalPermissionMode = useSettingsStore((s) => s.permissionMode)
  const sessionPermissionMode = useChatStore((s) =>
    activeTabId ? s.sessions[activeTabId]?.permissionMode : undefined,
  )
  const permissionMode = sessionPermissionMode ?? globalPermissionMode
  const attachmentPicker = useRef<HTMLInputElement>(null)
  const sessionCodingMode = useChatStore((s) =>
    activeTabId ? s.sessionCodingMode[activeTabId] : undefined,
  )
  const codingMode = sessionCodingMode ?? globalCodingMode
  const isPlanMode = codingMode === 'plan'
  const modeAccent = CODING_MODE_ACCENT[codingMode]
  const credentialsList = useCredentialsStore((s) => s.credentials)
  const credentialsHasFetched = useCredentialsStore((s) => s.hasFetched)
  const credentialsIsLoading = useCredentialsStore((s) => s.isLoading)
  const fetchCredentials = useCredentialsStore((s) => s.fetchAll)
  const [credPanelOpen, setCredPanelOpen] = useState(false)
  const credPanelRef = useRef<HTMLDivElement>(null)
  const [tabBindOpen, setTabBindOpen] = useState(false)
  const tabBindRef = useRef<HTMLDivElement>(null)
  const [refreshedDockTabs, setRefreshedDockTabs] = useState<BrowserDockTabInfo[] | null>(null)
  const [protoBindOpen, setProtoBindOpen] = useState(false)
  const protoBindRef = useRef<HTMLDivElement>(null)
  const [refreshedProtoTabs, setRefreshedProtoTabs] = useState<BrowserDockTabInfo[] | null>(null)
  const boundTabId = useBrowserPanelStore((s) =>
    activeTabId ? s.panels[activeTabId]?.preferredTestTabId ?? null : null,
  )
  const protoTabId = useBrowserPanelStore((s) =>
    activeTabId ? s.panels[activeTabId]?.prototypeRefTabId ?? null : null,
  )
  const protoFigmaUrl = useBrowserPanelStore((s) =>
    activeTabId ? s.panels[activeTabId]?.prototypeRefFigmaUrl ?? null : null,
  )
  const [protoFigmaDraft, setProtoFigmaDraft] = useState('')
  const dockTabsFromPanel = useBrowserPanelStore((s) =>
    activeTabId ? s.panels[activeTabId]?.tabs ?? EMPTY_DOCK_TABS : EMPTY_DOCK_TABS,
  )
  const activeSession = useSessionStore((state) => activeTabId ? state.sessions.find((session) => session.id === activeTabId) ?? null : null)
  const memberInfo = useTeamStore((s) => activeTabId ? s.getMemberBySessionId(activeTabId) : null)
  const [gitInfo, setGitInfo] = useState<GitInfo | null>(null)
  const hasMessages = useChatStore((s) => activeTabId ? (s.sessions[activeTabId]?.messages?.length ?? 0) > 0 : false)
  const providers = useProviderStore((s) => s.providers)
  const settingsCurrentModel = useSettingsStore((s) => s.currentModel)
  const settingsAvailableModels = useSettingsStore((s) => s.availableModels)
  const sessionRuntimeSelection = useSessionRuntimeStore((s) =>
    s.selections[activeTabId ?? DRAFT_RUNTIME_SELECTION_KEY],
  )
  const openSettingsOverlay = useUIStore((s) => s.openSettingsOverlay)
  const effectiveScene = useActiveContentScene(activeTabId)
  const hasContext = useSessionContextStore(s => !activeTabId || (!!s.contexts[activeTabId] && !s.errors[activeTabId] && !s.loading[activeTabId] && !s.saving[activeTabId] && !s.replacing[activeTabId]))
  const usesCodingModes = effectiveScene === 'code' && hasContext
  const isDebugMode = usesCodingModes && codingMode === 'debug'
  const contextSaving = useSessionContextStore((s) => !!activeTabId && !!(s.saving[activeTabId] || s.replacing[activeTabId] || s.connectorSaving[activeTabId]))
  const contextLoading = useSessionContextStore((s) => !!activeTabId && !!s.loading[activeTabId])
  const contextError = useSessionContextStore((s) => activeTabId ? s.errors[activeTabId] : undefined)
  const contextLoaded = useSessionContextStore((s) => !!activeTabId && !!s.contexts[activeTabId])
  const connectorError = useSessionContextStore((s) => !!activeTabId && !!s.connectorErrors[activeTabId])
  const isMemberSession = !!memberInfo || !!activeTabId?.startsWith('team-member:')
  const contextBlocked = !!activeTabId && !isMemberSession && (contextSaving || contextLoading || !contextLoaded || !!contextError || connectorError)
  const fileDragActive = useFileDragStore((s) => s.payload != null)
  const fileDragOverComposer = useFileDragStore((s) => s.activeZoneId === 'chat-composer')
  const isActive = chatState !== 'idle' || !!sessionView.pendingPermission
  const hasModel = useMemo(() => {
    if (isMemberSession) return true
    if (
      sessionRuntimeSelection &&
      isValidRuntimeSelection(sessionRuntimeSelection, providers)
    ) {
      return true
    }
    if (anyProviderHasModel(providers)) return true
    if ((settingsAvailableModels?.length ?? 0) > 0) return true
    if (settingsCurrentModel) return true
    return false
  }, [
    isMemberSession,
    sessionRuntimeSelection,
    providers,
    settingsAvailableModels,
    settingsCurrentModel,
  ])
  const [stopCooldown, setStopCooldown] = useState(false)
  const [sendButtonHover, setSendButtonHover] = useState(false)
  const [externalDragActive, setExternalDragActive] = useState(false)
  const [externalDragOver, setExternalDragOver] = useState(false)
  const stopCooldownTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  useEffect(() => {
    if (!isActive && !stopRequested) {
      setStopCooldown(false)
      if (stopCooldownTimerRef.current) {
        clearTimeout(stopCooldownTimerRef.current)
        stopCooldownTimerRef.current = null
      }
    }
  }, [isActive, stopRequested])

  useEffect(() => {
    if (activeTabId && !isMemberSession) {
      void useSessionContextStore.getState().load(activeTabId)
    }
  }, [activeTabId, isMemberSession])

  useEffect(() => {
    if (embedded || isMemberSession) return
    const apply = (detail: ComposerFillDetail) => {
      const composer = composerRef.current
      const current = composer?.getValue() ?? inputRef.current
      const text = detail.append && current ? `${current}\n${detail.text}` : detail.text
      pendingHiddenPromptRef.current = detail.hiddenPrompt ?? null
      if (composer) composer.setValue(text, text.length)
      else setInput(text)
      requestAnimationFrame(() => composerRef.current?.focus())
    }
    const queued = takePendingFill()
    if (queued !== null) apply(queued)
    const handler = (event: Event) => {
      const detail = (event as CustomEvent<ComposerFillDetail>).detail
      if (!detail || typeof detail.text !== 'string') return
      if (takePendingFill() === null) return
      apply(detail)
    }
    window.addEventListener(COMPOSER_FILL_EVENT, handler)
    return () => window.removeEventListener(COMPOSER_FILL_EVENT, handler)
  }, [embedded, isMemberSession, setInput])

  useEffect(() => {
    if (!isDebugMode) {
      setCredPanelOpen(false)
      setTabBindOpen(false)
      setProtoBindOpen(false)
      return
    }
    if (!credentialsHasFetched && !credentialsIsLoading) {
      void fetchCredentials()
    }
  }, [isDebugMode, credentialsHasFetched, credentialsIsLoading, fetchCredentials])

  useEffect(() => {
    if (!credPanelOpen) return
    const handleMouseDown = (event: MouseEvent) => {
      const target = event.target as Node | null
      const panel = credPanelRef.current
      if (!panel || !target) return
      if (panel.contains(target)) return
      setCredPanelOpen(false)
    }
    const handleKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return
      event.preventDefault()
      setCredPanelOpen(false)
    }
    document.addEventListener('mousedown', handleMouseDown)
    document.addEventListener('keydown', handleKey)
    return () => {
      document.removeEventListener('mousedown', handleMouseDown)
      document.removeEventListener('keydown', handleKey)
    }
  }, [credPanelOpen])

  useEffect(() => {
    if (!tabBindOpen) return
    const handleMouseDown = (event: MouseEvent) => {
      const target = event.target as Node | null
      const panel = tabBindRef.current
      if (!panel || !target) return
      if (panel.contains(target)) return
      setTabBindOpen(false)
    }
    const handleKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return
      event.preventDefault()
      setTabBindOpen(false)
    }
    document.addEventListener('mousedown', handleMouseDown)
    document.addEventListener('keydown', handleKey)
    return () => {
      document.removeEventListener('mousedown', handleMouseDown)
      document.removeEventListener('keydown', handleKey)
    }
  }, [tabBindOpen])

  const refreshDockTabsForBinder = useCallback(async () => {
    if (!activeTabId) return
    try {
      const sessionTabs = await dockListTabs(activeTabId)
      setRefreshedDockTabs(sessionTabs)
      if (boundTabId != null) {
        if (!sessionTabs.some((tab) => tab.id === boundTabId)) {
          unbindDebugTab(activeTabId, boundTabId)
        }
      }
    } catch (err) {
      console.warn('[ChatInput] refresh dock tabs failed', err)
    }
  }, [activeTabId, boundTabId])

  useEffect(() => {
    if (!tabBindOpen) return
    void refreshDockTabsForBinder()
  }, [tabBindOpen, refreshDockTabsForBinder])

  const handleBindTab = useCallback(
    (tabId: number) => {
      if (!activeTabId) return
      if (boundTabId === tabId) {
        setTabBindOpen(false)
        return
      }
      bindDebugTab(activeTabId, tabId)
      setTabBindOpen(false)
    },
    [activeTabId, boundTabId],
  )

  const handleUnbindTab = useCallback(() => {
    if (!activeTabId || boundTabId == null) return
    unbindDebugTab(activeTabId, boundTabId)
    setTabBindOpen(false)
  }, [activeTabId, boundTabId])

  const refreshProtoTabsForBinder = useCallback(async () => {
    if (!activeTabId) return
    try {
      const sessionTabs = await dockListTabs(activeTabId)
      setRefreshedProtoTabs(sessionTabs)
      if (protoTabId != null) {
        if (!sessionTabs.some((tab) => tab.id === protoTabId)) {
          unbindPrototypeRef(activeTabId)
        }
      }
    } catch (err) {
      console.warn('[ChatInput] refresh proto tabs failed', err)
    }
  }, [activeTabId, protoTabId])

  useEffect(() => {
    if (!protoBindOpen) return
    void refreshProtoTabsForBinder()
  }, [protoBindOpen, refreshProtoTabsForBinder])

  useEffect(() => {
    if (!protoBindOpen) return
    const handleMouseDown = (event: MouseEvent) => {
      const target = event.target as Node | null
      const panel = protoBindRef.current
      if (!panel || !target) return
      if (panel.contains(target)) return
      setProtoBindOpen(false)
    }
    const handleKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return
      event.preventDefault()
      setProtoBindOpen(false)
    }
    document.addEventListener('mousedown', handleMouseDown)
    document.addEventListener('keydown', handleKey)
    return () => {
      document.removeEventListener('mousedown', handleMouseDown)
      document.removeEventListener('keydown', handleKey)
    }
  }, [protoBindOpen])

  const handleBindProto = useCallback(
    (tabId: number) => {
      if (!activeTabId) return
      if (protoTabId === tabId) {
        setProtoBindOpen(false)
        return
      }
      bindPrototypeRef(activeTabId, tabId)
      setProtoBindOpen(false)
    },
    [activeTabId, protoTabId],
  )

  const handleUnbindProto = useCallback(() => {
    if (!activeTabId) return
    unbindPrototypeRef(activeTabId)
    setProtoBindOpen(false)
  }, [activeTabId])

  const handleBindProtoFigma = useCallback(() => {
    if (!activeTabId) return
    const url = protoFigmaDraft.trim()
    if (!url) return
    if (!url.includes('figma.com/')) {
      useUIStore.getState().addToast({
        type: 'error',
        message: t('designer.figma.invalidUrl'),
      })
      return
    }
    bindPrototypeFigma(activeTabId, url)
    setProtoFigmaDraft('')
    setProtoBindOpen(false)
  }, [activeTabId, protoFigmaDraft, t])

  const insertCredentialPlaceholder = useCallback((name: string) => {
    composerRef.current?.insertText(`${makeCredToken(name)} `)
    composerRef.current?.focus()
  }, [])
  useEffect(() => {
    return () => {
      if (stopCooldownTimerRef.current) {
        clearTimeout(stopCooldownTimerRef.current)
        stopCooldownTimerRef.current = null
      }
    }
  }, [])
  const handleStopClick = () => {
    if (!activeTabId) return
    if (stopCooldown || stopRequested) return
    setStopCooldown(true)
    if (stopCooldownTimerRef.current) {
      clearTimeout(stopCooldownTimerRef.current)
    }
    stopCooldownTimerRef.current = setTimeout(() => {
      setStopCooldown(false)
      stopCooldownTimerRef.current = null
    }, 800)
    stopGeneration(activeTabId)
  }
  const showStopping = isActive && (stopRequested || stopCooldown)
  const isWorkspaceMissing = activeSession?.workDirExists === false
  const canSubmit =
    !contextBlocked && !isWorkspaceMissing &&
    (isMemberSession || hasModel) &&
    (hasText || (!isMemberSession && attachments.length > 0))
  const runActive = !isMemberSession && isActive
  const showStopButton = runActive
  const showSendButton = !runActive || canSubmit
  const isHeroComposer = variant === 'hero' && !isMemberSession
  const resolvedWorkDir = activeSession?.workDir || gitInfo?.workDir || draftWorkDir || undefined
  const skillWorkDir = activeTabId ? activeSession?.workDir ?? undefined : draftWorkDir || undefined
  useEffect(() => {
    if (isMemberSession) return
    let cancelled = false
    setWorkspaceSkills(EMPTY_SLASH_COMMANDS)
    skillsApi.list(skillWorkDir).then(({ skills, disabled_skills }) => {
      if (cancelled) return
      const disabled = new Set(disabled_skills ?? [])
      setWorkspaceSkills(skills.filter(skill => skill.userInvocable !== false && !disabled.has(skill.name) && (skill as typeof skill & { enabled?: boolean }).enabled !== false)
        .map(skill => ({ name: skill.name, description: skill.description })))
    }).catch(() => {})
    return () => { cancelled = true }
  }, [activeTabId, skillWorkDir, isMemberSession])
  const resolvedWorkDirRef = useRef(resolvedWorkDir)
  useEffect(() => {
    resolvedWorkDirRef.current = resolvedWorkDir
  }, [resolvedWorkDir])
  const showNoModelBanner = !isMemberSession && !hasModel

  useEffect(() => {
    const activeEl = document.activeElement
    const composerHasFocus =
      activeEl instanceof HTMLElement &&
      composerRootRef.current instanceof HTMLElement &&
      composerRootRef.current.contains(activeEl)
    const focusIsFree = !activeEl || activeEl === document.body || composerHasFocus
    if (focusIsFree) {
      composerRef.current?.focus()
    }
  }, [isActive])

  const draftKey = activeTabId ?? NEW_SESSION_DRAFT_KEY
  const selectedSkills = useSessionContextStore((s) => s.selectedSkills[draftKey] ?? EMPTY_SKILLS)
  const toggleSkill = (name: string) => {
    const current = useSessionContextStore.getState().selectedSkills[draftKey] ?? []
    const next = current.includes(name) ? current.filter((item) => item !== name) : [...current, name]
    useSessionContextStore.getState().setSelectedSkills(draftKey, next)
  }
  const removeReferenceToken = (token: string) => {
    composerRef.current?.removeToken(token)
  }
  const draftKeyRef = useRef<string | null>(null)
  const attachmentsRef = useRef<Attachment[]>(attachments)
  attachmentsRef.current = attachments
  const draftTimerRef = useRef<number | null>(null)

  const persistDraftNow = useCallback((key: string) => {
    if (draftTimerRef.current !== null) {
      window.clearTimeout(draftTimerRef.current)
      draftTimerRef.current = null
    }
    useDraftStore
      .getState()
      .setDraft(key, inputRef.current, toDraftAttachments(attachmentsRef.current))
  }, [])

  const scheduleDraftSave = useCallback(() => {
    const key = draftKeyRef.current
    if (!key) return
    if (draftTimerRef.current !== null) window.clearTimeout(draftTimerRef.current)
    draftTimerRef.current = window.setTimeout(() => {
      draftTimerRef.current = null
      if (draftKeyRef.current === key) persistDraftNow(resolveReplacedSessionId(key))
    }, DRAFT_SAVE_DEBOUNCE_MS)
  }, [persistDraftNow])

  const discardDraft = useCallback(() => {
    if (draftTimerRef.current !== null) {
      window.clearTimeout(draftTimerRef.current)
      draftTimerRef.current = null
    }
    const key = draftKeyRef.current
      if (key) useDraftStore.getState().clearDraft(resolveReplacedSessionId(key))
  }, [])

  const mountedRef = useRef(true)
  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
    }
  }, [])

  useEffect(() => registerComposerFocus(() => composerRef.current?.focus()), [])

  const restoreUnsentMessage = useCallback(
    (key: string | null, text: string, unsent: Attachment[]) => {
      if (!mountedRef.current || draftKeyRef.current !== key) {
        if (!key) return
        const drafts = useDraftStore.getState()
        const target = resolveReplacedSessionId(key)
        const parked = drafts.getDraft(target)
        drafts.setDraft(
          target,
          parked && parked.text.trim().length > 0 ? `${text}\n${parked.text}` : text,
          [...toDraftAttachments(unsent), ...(parked?.attachments ?? [])],
        )
        return
      }
      const composer = composerRef.current
      const current = composer ? composer.getValue() : inputRef.current
      const merged = current.trim().length > 0 ? `${text}\n${current}` : text
      if (composer) composer.setValue(merged)
      else setInput(merged)
      if (unsent.length > 0) setAttachments((prev) => [...unsent, ...prev])
    },
    [setInput],
  )

  useEffect(() => {
    const prev = draftKeyRef.current
    const next = draftKey
    if (prev === next) return
    const handoffKey = draftHandoffRef ? draftHandoffRef.current : null
    if (draftHandoffRef && handoffKey !== null) draftHandoffRef.current = null
    if (handoffKey === next && prev === NEW_SESSION_DRAFT_KEY) {
      if (draftTimerRef.current !== null) {
        window.clearTimeout(draftTimerRef.current)
        draftTimerRef.current = null
      }
      useDraftStore.getState().clearDraft(prev)
      draftKeyRef.current = next
      historyCursorRef.current = -1
      historyDraftRef.current = null
      scheduleDraftSave()
      return
    }
    if (prev !== null && resolveReplacedSessionId(prev) === next && prev !== NEW_SESSION_DRAFT_KEY) {
      draftKeyRef.current = next
      persistDraftNow(next)
      return
    }
    if (prev !== null) persistDraftNow(resolveReplacedSessionId(prev))
    draftKeyRef.current = next
    const draft = useDraftStore.getState().getDraft(next)
    const text = draft?.text ?? ''
    setInput(text)
    if (text) composerRef.current?.setValue(text)
    else composerRef.current?.clear()
    setAttachments(draft ? fromDraftAttachments(next, draft.attachments) : [])
    setSlashMenuOpen(false)
    setFileSearchOpen(false)
    setLocalSlashPanel(null)
    setSlashFilter('')
    setAtFilter('')
    setAtCursorPos(-1)
    setAtStartPos(-1)
    setSlashSelectedIndex(0)
    historyCursorRef.current = -1
    historyDraftRef.current = null
  }, [draftKey, draftHandoffRef, persistDraftNow, scheduleDraftSave, setInput])

  useEffect(() => {
    scheduleDraftSave()
  }, [attachments, scheduleDraftSave])

  useEffect(() => {
    return () => {
      const key = draftKeyRef.current
      if (key) persistDraftNow(resolveReplacedSessionId(key))
      useDraftStore.getState().flush()
    }
  }, [persistDraftNow])

  useEffect(() => {
    const el = composerRootRef.current
    if (!el) return
    const root = document.documentElement
    const update = () => {
      const h = Math.round(el.getBoundingClientRect().height)
      root.style.setProperty('--composer-height', `${h}px`)
    }
    update()
    const ro = new ResizeObserver(update)
    ro.observe(el)
    return () => {
      ro.disconnect()
      root.style.setProperty('--composer-height', '0px')
    }
  }, [])

  const addImageAttachmentFromPath = useCallback(
    async (absPath: string, displayName: string) => {
      try {
        const core = (await import(/* @vite-ignore */ '@tauri-apps/api/core')) as {
          invoke: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>
        }
        const result = await core.invoke<{ mime: string; dataUrl: string }>(
          'read_local_image_data_url',
          { path: absPath },
        )
        if (!result?.dataUrl) return
        const id = `att-${Date.now()}-${Math.random().toString(36).slice(2)}`
        setAttachments((prev) => [
          ...prev,
          {
            id,
            name: displayName || 'image',
            type: 'image',
            mimeType: result.mime || undefined,
            previewUrl: result.dataUrl,
            data: result.dataUrl,
          },
        ])
        requestAnimationFrame(() => composerRef.current?.focus())
      } catch (err) {
        console.warn('[chat] failed to load dropped image as attachment', err)
      }
    },
    [],
  )

  useEffect(() => {
    if (isMemberSession || isWorkspaceMissing) return
    const store = useFileDragStore.getState()
    store.registerZone({
      id: 'chat-composer',
      getRect: () => composerCardRef.current?.getBoundingClientRect() ?? null,
      onDrop: (payload) => {
        const relPath = (payload.relPath ?? '').trim()
        if (!relPath) return
        if (isSessionRef(relPath)) {
          const droppedId = sessionIdFromRef(relPath)
          if (droppedId === activeTabId) return
          const current = composerRef.current?.getValue() ?? ''
          const alreadyReferenced = parseRefSegments(current).some(
            (seg) =>
              seg.type === 'ref' &&
              isSessionRef(seg.relPath) &&
              sessionIdFromRef(seg.relPath) === droppedId,
          )
          if (alreadyReferenced) return
        }
        const name = (payload.name ?? '').trim() || relPath.split('/').pop() || relPath
        if (!payload.isDir && !isSessionRef(relPath) && isImageFileName(name)) {
          const cwd = resolvedWorkDirRef.current || ''
          const abs = cwd
            ? `${cwd.replace(/[/\\]+$/, '')}/${relPath.replace(/^[/\\]+/, '')}`
            : relPath
          void addImageAttachmentFromPath(abs, name)
          return
        }
        composerRef.current?.insertRefAtLastCaret(name, relPath)
      },
    })
    return () => store.unregisterZone('chat-composer')
  }, [isMemberSession, isWorkspaceMissing, activeTabId, addImageAttachmentFromPath])

  useEffect(() => {
    if (isMemberSession || isWorkspaceMissing) return
    let unlisten: (() => void) | null = null
    let cancelled = false
    const pointInsideComposer = (physX: number, physY: number): boolean => {
      const card = composerCardRef.current
      if (!card) return false
      const dpr = typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1
      const target = document.elementFromPoint(physX / dpr, physY / dpr)
      return !!target && card.contains(target)
    }
    const baseName = (abs: string): string => {
      const normalized = abs.replace(/\\/g, '/').replace(/\/+$/, '')
      const segments = normalized.split('/')
      return segments[segments.length - 1] || normalized
    }
    void import('@tauri-apps/api/webview').then(async ({ getCurrentWebview }) => {
      try {
        const webview = getCurrentWebview()
        const off = await webview.onDragDropEvent((event) => {
          const payload = event.payload as
            | { type: 'enter'; paths: string[]; position: { x: number; y: number } }
            | { type: 'over'; position: { x: number; y: number } }
            | { type: 'drop'; paths: string[]; position: { x: number; y: number } }
            | { type: 'leave' }
          if (useUIStore.getState().settingsOverlayOpen) {
            if (payload.type !== 'leave') {
              setExternalDragActive(false)
              setExternalDragOver(false)
            }
            return
          }
          if (payload.type === 'leave') {
            setExternalDragActive(false)
            setExternalDragOver(false)
            return
          }
          if (payload.type === 'enter' || payload.type === 'over') {
            setExternalDragActive(true)
            setExternalDragOver(
              pointInsideComposer(payload.position.x, payload.position.y),
            )
            return
          }
          const inside = pointInsideComposer(payload.position.x, payload.position.y)
          setExternalDragActive(false)
          setExternalDragOver(false)
          if (!inside || !payload.paths || payload.paths.length === 0) return
          const cwd = resolvedWorkDirRef.current || ''
          for (const abs of payload.paths) {
            const trimmed = abs.trim()
            if (!trimmed) continue
            const name = baseName(trimmed)
            if (isImageFileName(name)) {
              void addImageAttachmentFromPath(trimmed, name)
              continue
            }
            const relPath = cwd
              ? toRelativeRefPath(trimmed, cwd, name)
              : trimmed.replace(/\\/g, '/')
            if (!relPath) continue
            composerRef.current?.insertRefAtLastCaret(name, relPath)
          }
          requestAnimationFrame(() => composerRef.current?.focus())
        })
        if (cancelled) {
          off()
        } else {
          unlisten = off
        }
      } catch {
      }
    })
    return () => {
      cancelled = true
      if (unlisten) unlisten()
    }
  }, [isMemberSession, isWorkspaceMissing, addImageAttachmentFromPath])

  useEffect(() => {
    if (!composerPrefill) return

    pendingHiddenPromptRef.current = composerPrefill.hiddenPrompt ?? null
    const visiblePrefill = buildSkillPrefill(composerPrefill.skillTag, composerPrefill.text)
    setInput(visiblePrefill)
    setAttachments(
      (composerPrefill.attachments ?? [])
        .filter(
          (attachment) =>
            attachment.type === 'image' || attachment.data || attachment.path,
        )
        .map((attachment, index) => ({
          id: `rewind-prefill-${composerPrefill.nonce}-${index}`,
          name: attachment.name,
          type: attachment.type,
          mimeType: attachment.mimeType,
          previewUrl: attachment.type === 'image' ? attachment.data : undefined,
          data: attachment.data,
          path: attachment.path,
        })),
    )
    setSlashMenuOpen(false)
    setFileSearchOpen(false)
    setSlashFilter('')
    setAtFilter('')
    setAtCursorPos(-1)
    setAtStartPos(-1)
    composerRef.current?.setValue(visiblePrefill)
    const placeholderSelection = composerPrefill.skillTag
      ? skillPlaceholderSelection(visiblePrefill)
      : null

    requestAnimationFrame(() => {
      const composer = composerRef.current
      composer?.focus()
      if (placeholderSelection) composer?.selectRange(placeholderSelection.start, placeholderSelection.end)
    })
  }, [composerPrefill])

  useEffect(() => {
    if (!activeTabId) {
      setGitInfo(null)
      return
    }
    if (isMemberSession) {
      setGitInfo(null)
      return
    }
    let cancelled = false
    const requestedTabId = activeTabId
    sessionsApi
      .getGitInfo(requestedTabId)
      .then((info) => {
        if (cancelled || requestedTabId !== activeTabId) return
        setGitInfo(info)
      })
      .catch(() => {
        if (cancelled || requestedTabId !== activeTabId) return
        setGitInfo(null)
      })
    return () => {
      cancelled = true
    }
  }, [activeTabId, isMemberSession])

  useEffect(() => {
    if (!isMemberSession) return
    setAttachments([])
    setSlashMenuOpen(false)
    setFileSearchOpen(false)
  }, [isMemberSession, activeTabId])


  useEffect(() => {
    if (!slashMenuOpen) return
    const handleClick = (event: MouseEvent) => {
      const target = event.target as Node
      const composerEl = document.querySelector('[data-role="chat-composer"]')
      if (
        slashMenuRef.current &&
        !slashMenuRef.current.contains(target) &&
        !(composerEl && composerEl.contains(target))
      ) {
        setSlashMenuOpen(false)
      }
    }
    document.addEventListener('mousedown', handleClick)
    return () => document.removeEventListener('mousedown', handleClick)
  }, [slashMenuOpen])

  useEffect(() => {
    if (!localSlashPanel) return
    const handleClick = (event: MouseEvent) => {
      const target = event.target as Node
      const composerEl = document.querySelector('[data-role="chat-composer"]')
      if (
        slashMenuRef.current &&
        !slashMenuRef.current.contains(target) &&
        !(composerEl && composerEl.contains(target))
      ) {
        setLocalSlashPanel(null)
      }
    }
    document.addEventListener('mousedown', handleClick)
    return () => document.removeEventListener('mousedown', handleClick)
  }, [localSlashPanel])

  useEffect(() => {
    if (!fileSearchOpen) return
    const handleClick = (event: MouseEvent) => {
      const target = event.target as Node
      const menu = document.getElementById('file-search-menu')
      const composerEl = document.querySelector('[data-role="chat-composer"]')
      if (
        menu &&
        !menu.contains(target) &&
        !(composerEl && composerEl.contains(target))
      ) {
        setFileSearchOpen(false)
      }
    }
    document.addEventListener('mousedown', handleClick)
    return () => document.removeEventListener('mousedown', handleClick)
  }, [fileSearchOpen])

  const slashCommandSource = useMemo(
    () => mergeSlashCommands(slashCommands, localizedFallbackSlashCommands(t)),
    [slashCommands, t],
  )
  const { items: filteredCommands, nameMatchCount: slashNameMatchCount } = useMemo(
    () => filterSlashCommands(slashCommandSource, slashFilter),
    [slashCommandSource, slashFilter],
  )

  const exactSlashCommand = useMemo(() => {
    const normalized = slashFilter.trim().toLowerCase()
    if (!normalized) return null
    return filteredCommands.find((command) => command.name.toLowerCase() === normalized) ?? null
  }, [filteredCommands, slashFilter])

  const slashMenuVisible = !isMemberSession && slashMenuOpen && filteredCommands.length > 0
  const slashMenuSpace = useSpaceAbove(slashMenuAnchorRef, slashMenuVisible)
  const slashListMaxHeight =
    slashMenuSpace === null
      ? SLASH_LIST_MAX_HEIGHT
      : Math.max(
          SLASH_LIST_MIN_HEIGHT,
          Math.min(SLASH_LIST_MAX_HEIGHT, slashMenuSpace - SLASH_MENU_CHROME_HEIGHT),
        )

  useEffect(() => {
    setSlashSelectedIndex(0)
    slashNavigatedRef.current = false
  }, [slashFilter])

  useEffect(() => {
    const activeItem = slashMenuOpen ? slashItemRefs.current[slashSelectedIndex] : null
    if (activeItem && typeof activeItem.scrollIntoView === 'function') {
      activeItem.scrollIntoView({ block: 'nearest' })
    }
  }, [slashMenuOpen, slashSelectedIndex])

  const detectSlashTrigger = useCallback((value: string, cursorPos: number) => {
    const token = findSlashTrigger(value, cursorPos)
    if (!token) {
      setSlashMenuOpen(false)
      return
    }

    setFileSearchOpen(false)
    setSlashFilter(token.filter)
    setSlashMenuOpen(true)
  }, [])

  const detectAtTrigger = useCallback((value: string, cursorPos: number) => {
    const textBeforeCursor = value.slice(0, cursorPos)
    let pos = -1

    for (let i = textBeforeCursor.length - 1; i >= 0; i--) {
      const ch = textBeforeCursor[i]!
      if (ch === '@') {
        if (textBeforeCursor[i + 1] === '[') {
          break
        }
        if (i === 0 || /\s/.test(textBeforeCursor[i - 1]!)) {
          pos = i
          break
        }
        break
      }
      if (/\s/.test(ch)) {
        break
      }
    }

    if (pos < 0) {
      setFileSearchOpen(false)
      setAtFilter('')
      setAtCursorPos(-1)
      setAtStartPos(-1)
      return
    }

    const filter = textBeforeCursor.slice(pos + 1)
    setAtFilter(filter)
    setAtCursorPos(cursorPos)
    setAtStartPos(pos)
    setSlashMenuOpen(false)
    setFileSearchOpen(true)
  }, [])

  const handleComposerChange = useCallback(
    (value: string, caret: number) => {
      caretRef.current = caret
      setInput(value)
      scheduleDraftSave()
      if (isMemberSession) return
      detectSlashTrigger(value, caret)
      detectAtTrigger(value, caret)
    },
    [isMemberSession, detectSlashTrigger, detectAtTrigger, setInput, scheduleDraftSave],
  )

  const selectSlashCommand = useCallback((command: string) => {
    const composer = composerRef.current
    if (!composer) return
    const value = composer.getValue()
    const cursorPos = Math.min(caretRef.current, value.length)
    const trigger = findSlashTrigger(value, cursorPos)
    if (trigger) {
      composer.replaceRange(trigger.slashPos, cursorPos, `/${command} `)
    } else {
      const replacement = replaceSlashToken(value, cursorPos, command)
      composer.setValue(replacement.value, replacement.cursorPos)
      composer.focus()
    }
    setSlashMenuOpen(false)
  }, [])

  const handleSubmit = () => {
    if (activeTabId && !isMemberSession && (!sessionContextReady(activeTabId) || resolveReplacedSessionId(activeTabId) !== activeTabId)) return
    if (isPendingQuestion) {

      window.dispatchEvent(new CustomEvent('plan:question:submit'))
      return
    }
    const visibleText = (composerRef.current?.getValue() ?? inputRef.current).trim()
    const hiddenPrompt = pendingHiddenPromptRef.current
    const hasExplicitDirective = Boolean(hiddenPrompt && /\[(?:Media generation mode|UI\/UX design mode|Direct media request)\]/.test(hiddenPrompt))
    const mediaPrompt = visibleText && !isMemberSession && !hasExplicitDirective ? mediaGenerationPrompt(effectiveScene, visibleText) : null
    const effectiveHiddenPrompt = [mediaPrompt, hiddenPrompt].filter(Boolean).join('\n\n') || null
    const extracted = extractSkillRequests(visibleText)
    const userRequest = extracted.request
    const selectedSkills = useSessionContextStore.getState().selectedSkills[draftKey] ?? []
    const skills = Array.from(new Set([...extracted.skills, ...selectedSkills]))
    const skillTag = skills[0]
    const text = [...skills.map((name) => `/${name}`), userRequest, effectiveHiddenPrompt].filter(Boolean).join('\n\n')
    if ((!text && (!attachments.length || isMemberSession)) || isWorkspaceMissing) return
    const blockedByMissingModel = !onSubmit && !isMemberSession && !hasModel

    const slashUiAction = !isMemberSession && text.startsWith('/') ? resolveSlashUiAction(text.slice(1)) : null
    if (slashUiAction?.type === 'panel') {
      setLocalSlashPanel(slashUiAction.command as LocalSlashCommandName)
      setInput('')
      composerRef.current?.clear()
      setSlashMenuOpen(false)
      setFileSearchOpen(false)
      discardDraft()
      return
    }

    if (slashUiAction?.type === 'page') {
      useUIStore.getState().closeSettingsOverlay()
      openPage(slashUiAction.page)
      setInput('')
      composerRef.current?.clear()
      setSlashMenuOpen(false)
      setFileSearchOpen(false)
      discardDraft()
      return
    }

    if (!activeTabId && !onSubmit) return
    if (blockedByMissingModel) return

    if (isDebugMode && !isMemberSession && activeTabId) {
      const dbg = useDebugStore.getState()
      const sub = dbg.sessions[activeTabId]?.selectedSubmodeId
      if (sub) {
        const submodeParams = dbg.sessions[activeTabId]?.paramsBySubmode[sub] ?? {}
        useChatStore.getState().setSessionDebugSubmode(activeTabId, sub, submodeParams)
      }
    }

    const attachmentPayload: AttachmentRef[] = attachments.map((attachment) => ({
      type: attachment.type,
      name: attachment.name,
      path: attachment.path,
      data: attachment.data,
      mimeType: attachment.mimeType,
    }))

    const sentAttachments = attachments
    const submitKey = draftKeyRef.current
    setInput('')
    composerRef.current?.clear()
    setAttachments([])
    setSlashMenuOpen(false)
    setFileSearchOpen(false)
    setLocalSlashPanel(null)
    discardDraft()
    pendingHiddenPromptRef.current = null
    const outcome = sendMessage(activeTabId ?? '', text, attachmentPayload, effectiveHiddenPrompt || skillTag ? { displayContent: visibleText, hiddenPrompt: effectiveHiddenPrompt ?? undefined, skillTag } : undefined)
    if (typeof outcome === 'object' && outcome !== null) {
      void outcome.then((accepted) => {
        if (!accepted) restoreUnsentMessage(submitKey, text, sentAttachments)
      })
    }
  }

  const getPromptHistory = (): string[] => {
    if (!activeTabId) return []
    const session = useChatStore.getState().sessions[activeTabId]
    if (!session) return []
    const out: string[] = []
    for (const m of session.messages) {
      if (m.type === 'user_text' && typeof m.content === 'string') {
        const trimmed = m.content.trim()
        if (trimmed.length > 0 && out[out.length - 1] !== trimmed) out.push(trimmed)
      }
    }
    return out
  }

  const handleKeyDown = (event: React.KeyboardEvent) => {
    if (event.defaultPrevented) return
    if (event.nativeEvent.isComposing || event.keyCode === 229) return
    if (composingRef.current) {
      composingRef.current = false
    }

    if (localSlashPanel && event.key === 'Escape') {
      event.preventDefault()
      setLocalSlashPanel(null)
      return
    }

    if (fileSearchOpen) {
      const key = event.key
      if (key === 'ArrowDown' || key === 'ArrowUp' || key === 'Enter' || key === 'Tab' || key === 'Escape') {
        event.preventDefault()
        if (key === 'Escape') {
          setFileSearchOpen(false)
          setAtFilter('')
          setAtCursorPos(-1)
          return
        }
        fileSearchRef.current?.handleKeyDown(event.nativeEvent)
        return
      }

      return
    }

    if (slashMenuOpen && filteredCommands.length > 0) {
      if (event.key === 'ArrowDown') {
        event.preventDefault()
        slashNavigatedRef.current = true
        setSlashSelectedIndex((prev) => (prev + 1) % filteredCommands.length)
        return
      }
      if (event.key === 'ArrowUp') {
        event.preventDefault()
        slashNavigatedRef.current = true
        setSlashSelectedIndex((prev) => (prev - 1 + filteredCommands.length) % filteredCommands.length)
        return
      }
      if (event.key === 'Enter' && !event.shiftKey) {
        if (exactSlashCommand && slashFilter.trim().toLowerCase() === exactSlashCommand.name.toLowerCase()) {
          event.preventDefault()
          handleSubmit()
          return
        }
        const selected = filteredCommands[slashSelectedIndex]
        const explicitChoice =
          !!selected && (slashSelectedIndex < slashNameMatchCount || slashNavigatedRef.current)
        if (explicitChoice && selected) {
          event.preventDefault()
          selectSlashCommand(selected.name)
          return
        }
        setSlashMenuOpen(false)
      }
      if (event.key === 'Tab') {
        event.preventDefault()
        const selected = filteredCommands[slashSelectedIndex]
        if (selected) selectSlashCommand(selected.name)
        return
      }
      if (event.key === 'Escape') {
        event.preventDefault()
        setSlashMenuOpen(false)
        return
      }
    }

    if (
      (event.key === 'ArrowUp' || event.key === 'ArrowDown') &&
      !event.shiftKey &&
      !event.metaKey &&
      !event.ctrlKey &&
      !event.altKey &&
      !slashMenuOpen &&
      !fileSearchOpen
    ) {
      const composer = composerRef.current
      if (composer) {
        const value = composer.getValue()
        const caret = composer.getCaret()
        const promptHistory = getPromptHistory()
        if (event.key === 'ArrowUp' && promptHistory.length > 0 && caret === 0) {
          event.preventDefault()
          if (historyCursorRef.current === -1) {
            historyDraftRef.current = value
            historyCursorRef.current = promptHistory.length - 1
          } else if (historyCursorRef.current > 0) {
            historyCursorRef.current -= 1
          }
          const recalled = promptHistory[historyCursorRef.current] ?? ''
          composer.setValue(recalled, 0)
          return
        }
        if (event.key === 'ArrowDown' && historyCursorRef.current !== -1) {
          event.preventDefault()
          if (historyCursorRef.current < promptHistory.length - 1) {
            historyCursorRef.current += 1
            const recalled = promptHistory[historyCursorRef.current] ?? ''
            composer.setValue(recalled, 0)
          } else {
            const draft = historyDraftRef.current ?? ''
            historyCursorRef.current = -1
            historyDraftRef.current = null
            composer.setValue(draft, draft.length)
          }
          return
        }
      }
    }

    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') {
      historyCursorRef.current = -1
      historyDraftRef.current = null
    }

    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault()
      handleSubmit()
      return
    }

    if (event.key === 'Enter' && event.shiftKey) {
      event.preventDefault()
      composerRef.current?.insertLineBreak()
    }
  }

  const handlePaste = (event: React.ClipboardEvent) => {
    const clipboard = event.clipboardData
    event.preventDefault()
    if (!clipboard) return
    const text = clipboard.getData('text/plain') ?? ''
    if (text.trim().length > 0 || isMemberSession) {
      if (text) composerRef.current?.insertText(text)
      return
    }
    const imageFiles: File[] = []
    const items = clipboard.items
    for (let i = 0; i < items.length; i += 1) {
      const item = items[i]
      if (!item || item.kind !== 'file' || !item.type.startsWith('image/')) continue
      const file = item.getAsFile()
      if (file) imageFiles.push(file)
    }
    if (imageFiles.length === 0) {
      if (text) composerRef.current?.insertText(text)
      return
    }
    for (const file of imageFiles) {
      const id = `att-${Date.now()}-${Math.random().toString(36).slice(2)}`
      const reader = new FileReader()
      reader.onload = () => {
        const dataUrl = typeof reader.result === 'string' ? reader.result : ''
        if (!dataUrl) return
        setAttachments((prev) => [
          ...prev,
          {
            id,
            name: file.name && file.name !== 'image.png' ? file.name : `pasted-image-${Date.now()}.png`,
            type: 'image',
            mimeType: file.type || 'image/png',
            previewUrl: dataUrl,
            data: dataUrl,
          },
        ])
      }
      reader.readAsDataURL(file)
    }
  }

  const handleFileSelect = (event: React.ChangeEvent<HTMLInputElement>) => {
    if (isMemberSession) return
    const files = event.target.files
    if (!files) return

    Array.from(files).forEach((file) => {
      const id = `att-${Date.now()}-${Math.random().toString(36).slice(2)}`
      const isImage = file.type.startsWith('image/') || isImageFileName(file.name)
      const reader = new FileReader()
      reader.onerror = () => useUIStore.getState().addToast({ type: 'error', message: `无法读取附件：${file.name}` })
      reader.onload = () => {
        if (!mountedRef.current || draftKeyRef.current !== draftKey) return
        setAttachments((prev) => [
          ...prev,
          {
            id,
            name: file.name,
            type: isImage ? 'image' : 'file',
            mimeType: file.type || undefined,
            previewUrl: isImage ? (reader.result as string) : undefined,
            data: reader.result as string,
          },
        ])
      }
      reader.readAsDataURL(file)
    })

    event.target.value = ''
  }

  const handleDrop = (event: React.DragEvent) => {
    event.preventDefault()
    if (isMemberSession) return
    const files = event.dataTransfer.files
    if (files.length > 0) {
      const fakeEvent = { target: { files } } as React.ChangeEvent<HTMLInputElement>
      handleFileSelect(fakeEvent)
    }
  }

  const removeAttachment = (id: string) => {
    setAttachments((prev) => prev.filter((attachment) => attachment.id !== id))
  }

  const isPendingQuestion =
    !!sessionView.pendingPermission &&
    isAskQuestionToolName(sessionView.pendingPermission.toolName)

  const composerPlaceholder = isPendingQuestion
    ? t('composer.askDetailsPlaceholder')
    : isDebugMode && !isWorkspaceMissing && !isMemberSession
      ? t('debug.qa.inputPlaceholder')
      : effectiveScene === 'work' && !isWorkspaceMissing && !isMemberSession
        ? (zhComposer ? '今天帮你做些什么？ @ 添加上下文，/调用技能与指令' : 'What can I help you with today? @ for context, / for skills and commands.')
        : isHeroComposer && !isWorkspaceMissing
        ? t('empty.placeholder')
        : isWorkspaceMissing
          ? t('chat.placeholderMissing')
          : isMemberSession
            ? t('teams.memberPlaceholder')
            : t('chat.placeholder')

  return (
    <div
      ref={composerRootRef}
      className={
        isHeroComposer
          ? 'bg-[var(--color-surface)] px-8 pb-4'
          : embedded
            ? 'bg-transparent px-3 py-2.5'
            : 'bg-[var(--color-surface)] px-4 py-3'
      }
    >
      <div className={isHeroComposer ? 'mx-auto flex w-full max-w-3xl flex-col gap-1.5' : 'mx-auto max-w-[860px]'}>
        {!isMemberSession && isDebugMode && (
          <PrivacyBanner sessionId={activeTabId ?? null} />
        )}
        {showNoModelBanner && (
          <div
            role="status"
            className="mb-1.5 flex items-center gap-2 rounded-[var(--radius-md)] border border-[var(--color-warning)]/35 bg-[var(--color-warning-container)]/25 px-3 py-2 text-[12px] text-[var(--color-text-primary)]"
          >
            <span className="material-symbols-outlined flex-shrink-0 text-[16px] text-[var(--color-warning)]">
              info
            </span>
            <span className="flex-1 leading-snug">{t('chat.noModel.banner')}</span>
            <button
              type="button"
              onClick={() => openSettingsOverlay('providers')}
              className="flex-shrink-0 rounded-[var(--radius-sm)] border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-0.5 text-[11px] font-medium text-[var(--color-text-primary)] hover:bg-[var(--color-surface-hover)]"
            >
              {t('chat.noModel.openSettings')}
            </button>
          </div>
        )}
        {!isMemberSession && <WorkersStrip sessionId={activeTabId} />}
        {!isMemberSession && <ReviewCard />}
        {!isMemberSession && <WorkspaceQueuePanel sessionId={activeTabId} />}
        <div
          ref={composerCardRef}
          className={effectiveScene === 'work' && !isMemberSession
            ? 'relative flex flex-col gap-1 rounded-[1.5rem] border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-lowest)] p-3.5 shadow-[var(--shadow-composer)] transition-colors focus-within:border-[var(--color-border-focus)]'
            : isHeroComposer
            ? 'glass-panel relative flex min-h-[100px] flex-col gap-1.5 rounded-xl px-3 py-2.5 transition-colors'
            : 'glass-panel relative min-h-[96px] rounded-2xl px-3.5 py-3 transition-colors focus-within:ring-1 focus-within:ring-[var(--color-brand)]/40'}
          onDragOver={(event) => event.preventDefault()}
          onDrop={handleDrop}
        >
          {!isMemberSession && (fileDragActive || externalDragActive) && (
            <div
              className={`pointer-events-none absolute inset-0 z-40 flex items-center justify-center rounded-xl border-2 border-dashed transition-colors ${
                fileDragOverComposer || externalDragOver
                  ? 'border-[var(--color-accent)] bg-[var(--color-accent)]/10'
                  : 'border-[var(--color-accent)]/40 bg-[var(--color-accent)]/[0.04]'
              }`}
            >
              <span className="rounded-md bg-[var(--color-surface-container-high)] px-2.5 py-1 text-[12px] font-medium text-[var(--color-text-primary)] shadow-sm">
                {t('composer.dropToReference')}
              </span>
            </div>
          )}
          {!isMemberSession && fileSearchOpen && (
            <FileSearchMenu
              ref={fileSearchRef}
              cwd={resolvedWorkDir || ''}
              filter={atFilter}
              currentSessionId={activeTabId}
              onSelect={(path, name, _isDir) => {
                const start = atStartPos >= 0 ? atStartPos : atCursorPos
                const end = atCursorPos >= 0 ? atCursorPos : start
                if (start >= 0) {
                  const relPath = toRelativeRefPath(path, resolvedWorkDir || '', name)
                  composerRef.current?.insertRef(start, end, name, relPath)
                  setFileSearchOpen(false)
                  setAtFilter('')
                  setAtCursorPos(-1)
                  setAtStartPos(-1)
                }
              }}
              onSelectSession={(sessionId, title) => {
                const start = atStartPos >= 0 ? atStartPos : atCursorPos
                const end = atCursorPos >= 0 ? atCursorPos : start
                if (start < 0) return
                const current = composerRef.current?.getValue() ?? ''
                const alreadyReferenced = parseRefSegments(current).some(
                  (seg) =>
                    seg.type === 'ref' &&
                    isSessionRef(seg.relPath) &&
                    sessionIdFromRef(seg.relPath) === sessionId,
                )
                if (alreadyReferenced) {
                  composerRef.current?.replaceRange(start, end, '')
                } else {
                  composerRef.current?.insertRef(
                    start,
                    end,
                    title,
                    `${SESSION_REF_PREFIX}${sessionId}`,
                  )
                }
                setFileSearchOpen(false)
                setAtFilter('')
                setAtCursorPos(-1)
                setAtStartPos(-1)
              }}
              onNavigate={(relativeDir) => {
                const start = atStartPos >= 0 ? atStartPos : atCursorPos
                const end = atCursorPos >= 0 ? atCursorPos : start
                if (start < 0) return
                composerRef.current?.replaceRange(start + 1, end, relativeDir)
              }}
            />
          )}

          {!isMemberSession && localSlashPanel && (
            <div
              ref={slashMenuRef}
              onKeyDown={(event) => {
                if (event.key !== 'Escape') return
                if (event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229) return
                event.preventDefault()
                setLocalSlashPanel(null)
                composerRef.current?.focus()
              }}
            >
              <LocalSlashCommandPanel
                command={localSlashPanel}
                cwd={resolvedWorkDir}
                onClose={() => setLocalSlashPanel(null)}
              />
            </div>
          )}

          {slashMenuVisible && (
            <div
              id="slash-command-menu"
              ref={(el) => {
                slashMenuRef.current = el
                slashMenuAnchorRef.current = el
              }}
              onMouseDown={(event) => event.preventDefault()}
              className="absolute bottom-full left-0 right-0 z-50 mb-2 overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface-container-lowest)] shadow-[var(--shadow-dropdown)]"
            >
              <div className="overflow-y-auto py-1" style={{ maxHeight: slashListMaxHeight }}>
                {filteredCommands.map((command, index) => (
                  <button
                    key={command.name}
                    type="button"
                    ref={(el) => { slashItemRefs.current[index] = el }}
                    onClick={() => selectSlashCommand(command.name)}
                    onMouseEnter={() => {
                      slashNavigatedRef.current = true
                      setSlashSelectedIndex(index)
                    }}
                    className={`flex w-full min-w-0 items-center gap-3 px-4 py-2.5 text-left transition-colors ${
                      index === slashSelectedIndex
                        ? 'bg-[var(--color-surface-hover)]'
                        : 'hover:bg-[var(--color-surface-hover)]'
                    }`}
                  >
                    <span className="max-w-[45%] shrink-0 truncate text-sm font-semibold text-[var(--color-text-primary)]">
                      /{command.name}
                    </span>
                    <span className="min-w-0 flex-1 truncate text-xs text-[var(--color-text-tertiary)]">
                      {command.description}
                    </span>
                  </button>
                ))}
              </div>
              <div className="flex items-center gap-1.5 border-t border-[var(--color-border)] px-4 py-2 text-xs text-[var(--color-text-tertiary)]">
                <kbd className="rounded border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-1.5 py-0.5 font-mono text-[10px]">↑↓</kbd>
                <span>{t('chat.navigate')}</span>
                <kbd className="ml-2 rounded border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-1.5 py-0.5 font-mono text-[10px]">Enter</kbd>
                <span>{t('chat.select')}</span>
                <kbd className="ml-2 rounded border border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-1.5 py-0.5 font-mono text-[10px]">Esc</kbd>
                <span>{t('chat.dismiss')}</span>
              </div>
            </div>
          )}

          {!isMemberSession && (
            <ComposerReferences
              draftKey={draftKey}
              scene={effectiveScene}
              disabled={isWorkspaceMissing}
              text={referenceText}
              onRemoveToken={removeReferenceToken}
              onFocusComposer={() => composerRef.current?.focus()}
            />
          )}

          {attachments.length > 0 && (
            isHeroComposer ? (
              <AttachmentGallery attachments={attachments} variant="composer" onRemove={removeAttachment} />
            ) : (
              <div className="px-3 pt-3">
                <AttachmentGallery attachments={attachments} variant="composer" onRemove={removeAttachment} />
              </div>
            )
          )}

          {!isMemberSession && isDebugMode && (
            <div className="mb-1.5 flex flex-wrap items-start gap-2">
              <div className="relative" ref={credPanelRef}>
                <button
                  type="button"
                  onClick={() => {
                    setTabBindOpen(false)
                    setCredPanelOpen((v) => !v)
                  }}
                  className="inline-flex items-center gap-1 px-2 py-1 text-[11px] rounded border border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
                  title={t('debug.qa.insertCred')}
                >
                  <span className="material-symbols-outlined text-[14px]">key</span>
                  {t('debug.qa.panelTitle')}
                  <span className="material-symbols-outlined text-[14px]">
                    {credPanelOpen ? 'expand_less' : 'expand_more'}
                  </span>
                </button>
                {credPanelOpen && (
                  <div className="absolute z-20 mt-1.5 min-w-[280px] max-w-[420px] rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-lowest)] p-2 shadow-md">
                    <div className="text-[11px] text-[var(--color-text-tertiary)] mb-1.5">
                      {t('credentials.placeholder.hint')}
                    </div>
                    {credentialsList.length === 0 ? (
                      <div className="text-[11px] italic text-[var(--color-text-tertiary)] py-1">
                        {t('credentials.empty')}
                      </div>
                    ) : (
                      <div className="flex flex-wrap gap-1.5">
                        {credentialsList.map((cred) => {
                          const group = isCredentialGroup(cred)
                          const fieldCount = cred.fields?.length ?? 0
                          return (
                          <button
                            key={cred.name}
                            type="button"
                            onClick={() => insertCredentialPlaceholder(cred.name)}
                            className="inline-flex items-center gap-1 px-2 py-0.5 text-[11px] font-mono rounded border border-[var(--color-border)] hover:border-[var(--color-border-focus)] hover:bg-[var(--color-surface-hover)] text-[var(--color-text-primary)]"
                            title={
                              group && fieldCount > 0
                                ? `${t('credentials.placeholder.insert').replace('{name}', cred.name)} (${fieldCount})`
                                : t('credentials.placeholder.insert').replace('{name}', cred.name)
                            }
                          >
                            <span className="material-symbols-outlined text-[12px] text-[var(--color-text-secondary)]">
                              {group ? 'vpn_key' : 'key'}
                            </span>
                            {cred.name}
                          </button>
                          )
                        })}
                      </div>
                    )}
                  </div>
                )}
              </div>

              <div className="relative" ref={tabBindRef}>
                <button
                  type="button"
                  onClick={() => {
                    setCredPanelOpen(false)
                    setProtoBindOpen(false)
                    setTabBindOpen((v) => !v)
                  }}
                  className={
                    'inline-flex items-center gap-1 px-2 py-1 text-[11px] rounded border ' +
                    (boundTabId != null
                      ? 'border-[var(--color-brand)]/50 bg-[var(--color-brand)]/10 text-[var(--color-brand)]'
                      : 'border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]')
                  }
                  title={t('debug.qa.bindTab.button')}
                >
                  <span className="material-symbols-outlined text-[14px]">tab</span>
                  {t('debug.qa.bindTab.button')}
                  {boundTabId != null && (
                    <span className="ml-0.5 inline-flex items-center gap-0.5 rounded-full bg-[var(--color-brand)]/15 px-1.5 py-px text-[10px] font-mono">
                      #{boundTabId}
                    </span>
                  )}
                  <span className="material-symbols-outlined text-[14px]">
                    {tabBindOpen ? 'expand_less' : 'expand_more'}
                  </span>
                </button>
                {tabBindOpen && (
                  <div className="absolute z-20 mt-1.5 min-w-[300px] max-w-[460px] rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-lowest)] p-2 shadow-md">
                    <div className="mb-1.5 flex items-center justify-between gap-2">
                      <div className="text-[11px] text-[var(--color-text-tertiary)]">
                        {t('debug.qa.bindTab.hint')}
                      </div>
                      <button
                        type="button"
                        onClick={() => void refreshDockTabsForBinder()}
                        className="inline-flex items-center justify-center rounded border border-[var(--color-border)] p-0.5 text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
                        title={t('debug.qa.bindTab.refresh')}
                      >
                        <span className="material-symbols-outlined text-[12px]">refresh</span>
                      </button>
                    </div>
                    {(() => {
                      const tabs = refreshedDockTabs ?? dockTabsFromPanel
                      if (tabs.length === 0) {
                        return (
                          <div className="text-[11px] italic text-[var(--color-text-tertiary)] py-1">
                            {t('debug.qa.bindTab.empty')}
                          </div>
                        )
                      }
                      return (
                        <div className="flex flex-col gap-1 max-h-[220px] overflow-auto">
                          {tabs.map((tab) => {
                            const isBound = tab.id === boundTabId
                            const ownerLabel = tab.owner === 'agent' ? t('debug.qa.bindTab.ownerAgent') : t('debug.qa.bindTab.ownerUser')
                            const label = tab.title?.trim() || tab.url?.trim() || t('composer.browserTabFallback', { id: tab.id })
                            return (
                              <button
                                key={tab.id}
                                type="button"
                                onClick={() => handleBindTab(tab.id)}
                                className={
                                  'flex w-full items-center gap-2 rounded px-2 py-1 text-left text-[11px] transition-colors ' +
                                  (isBound
                                    ? 'border border-[var(--color-brand)]/40 bg-[var(--color-brand)]/10 text-[var(--color-brand)]'
                                    : 'border border-transparent hover:border-[var(--color-border)] hover:bg-[var(--color-surface-hover)] text-[var(--color-text-primary)]')
                                }
                              >
                                <span className="font-mono text-[10px] text-[var(--color-text-tertiary)]">
                                  #{tab.id}
                                </span>
                                <span className="rounded-full border border-[var(--color-border)] px-1.5 py-px text-[9px] uppercase tracking-wide text-[var(--color-text-tertiary)]">
                                  {ownerLabel}
                                </span>
                                <span className="flex-1 truncate" title={tab.url ?? ''}>
                                  {label}
                                </span>
                                {isBound && (
                                  <span className="material-symbols-outlined text-[14px] text-[var(--color-brand)]">
                                    check
                                  </span>
                                )}
                              </button>
                            )
                          })}
                        </div>
                      )
                    })()}
                    {boundTabId != null && (
                      <div className="mt-1.5 flex items-center justify-end">
                        <button
                          type="button"
                          onClick={handleUnbindTab}
                          className="inline-flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
                        >
                          <span className="material-symbols-outlined text-[12px]">link_off</span>
                          {t('debug.qa.bindTab.unbind')}
                        </button>
                      </div>
                    )}
                  </div>
                )}
              </div>

              <div className="relative" ref={protoBindRef}>
                <button
                  type="button"
                  onClick={() => {
                    setCredPanelOpen(false)
                    setTabBindOpen(false)
                    setProtoBindOpen((v) => !v)
                  }}
                  className={
                    'inline-flex items-center gap-1 px-2 py-1 text-[11px] rounded border ' +
                    (protoTabId != null || protoFigmaUrl
                      ? 'border-[var(--color-success)]/50 bg-[var(--color-success)]/10 text-[var(--color-success)]'
                      : 'border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]')
                  }
                  title={t('debug.qa.prototypeRef.button')}
                >
                  <span className="material-symbols-outlined text-[14px]">design_services</span>
                  {t('debug.qa.prototypeRef.button')}
                  {protoTabId != null && (
                    <span className="ml-0.5 inline-flex items-center gap-0.5 rounded-full bg-[var(--color-success)]/15 px-1.5 py-px text-[10px] font-mono">
                      #{protoTabId}
                    </span>
                  )}
                  {protoFigmaUrl && (
                    <span className="ml-0.5 inline-flex items-center gap-0.5 rounded-full bg-[var(--color-success)]/15 px-1.5 py-px text-[10px]">
                      Figma
                    </span>
                  )}
                  <span className="material-symbols-outlined text-[14px]">
                    {protoBindOpen ? 'expand_less' : 'expand_more'}
                  </span>
                </button>
                {protoBindOpen && (
                  <div className="absolute z-20 mt-1.5 min-w-[300px] max-w-[460px] rounded-lg border border-[var(--color-border)] bg-[var(--color-surface-container-lowest)] p-2 shadow-md">
                    <div className="mb-1.5 flex items-center justify-between gap-2">
                      <div className="text-[11px] text-[var(--color-text-tertiary)]">
                        {t('debug.qa.prototypeRef.hint')}
                      </div>
                      <button
                        type="button"
                        onClick={() => void refreshProtoTabsForBinder()}
                        className="inline-flex items-center justify-center rounded border border-[var(--color-border)] p-0.5 text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
                        title={t('debug.qa.bindTab.refresh')}
                      >
                        <span className="material-symbols-outlined text-[12px]">refresh</span>
                      </button>
                    </div>
                    <div className="mb-2 border-b border-[var(--color-border)] pb-2">
                      <div className="mb-1 text-[11px] text-[var(--color-text-tertiary)]">
                        {t('debug.qa.prototypeRef.figmaHint')}
                      </div>
                      {protoFigmaUrl ? (
                        <div className="flex items-center gap-1.5 rounded border border-[var(--color-success)]/40 bg-[var(--color-success)]/10 px-2 py-1 text-[11px] text-[var(--color-success)]">
                          <span className="material-symbols-outlined text-[13px]">check_circle</span>
                          <span className="flex-1 truncate" title={protoFigmaUrl}>
                            {protoFigmaUrl}
                          </span>
                        </div>
                      ) : (
                        <div className="flex items-center gap-1.5">
                          <input
                            value={protoFigmaDraft}
                            onChange={(e) => setProtoFigmaDraft(e.target.value)}
                            onKeyDown={(e) => {
                              if (e.nativeEvent.isComposing || e.keyCode === 229) return
                              if (e.key === 'Enter') {
                                e.preventDefault()
                                handleBindProtoFigma()
                              }
                            }}
                            placeholder={t('debug.qa.prototypeRef.figmaPlaceholder')}
                            className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-surface)] px-2 py-1 text-[11px] text-[var(--color-text-primary)] outline-none placeholder:text-[var(--color-text-tertiary)] focus:border-[var(--color-accent)]"
                          />
                          <button
                            type="button"
                            onClick={handleBindProtoFigma}
                            disabled={!protoFigmaDraft.trim()}
                            className="inline-flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 text-[11px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] disabled:opacity-40"
                          >
                            <span className="material-symbols-outlined text-[12px]">link</span>
                            {t('debug.qa.prototypeRef.figmaBind')}
                          </button>
                        </div>
                      )}
                    </div>
                    {(() => {
                      const tabs = refreshedProtoTabs ?? dockTabsFromPanel
                      if (tabs.length === 0) {
                        return (
                          <div className="text-[11px] italic text-[var(--color-text-tertiary)] py-1">
                            {t('debug.qa.prototypeRef.empty')}
                          </div>
                        )
                      }
                      return (
                        <div className="flex flex-col gap-1 max-h-[220px] overflow-auto">
                          {tabs.map((tab) => {
                            const isBound = tab.id === protoTabId
                            const label = tab.title?.trim() || tab.url?.trim() || t('composer.browserTabFallback', { id: tab.id })
                            return (
                              <button
                                key={tab.id}
                                type="button"
                                onClick={() => handleBindProto(tab.id)}
                                className={
                                  'flex w-full items-center gap-2 rounded px-2 py-1 text-left text-[11px] transition-colors ' +
                                  (isBound
                                    ? 'border border-[var(--color-success)]/40 bg-[var(--color-success)]/10 text-[var(--color-success)]'
                                    : 'border border-transparent hover:border-[var(--color-border)] hover:bg-[var(--color-surface-hover)] text-[var(--color-text-primary)]')
                                }
                              >
                                <span className="font-mono text-[10px] text-[var(--color-text-tertiary)]">
                                  #{tab.id}
                                </span>
                                <span className="flex-1 truncate" title={tab.url ?? ''}>
                                  {label}
                                </span>
                                {isBound && (
                                  <span className="material-symbols-outlined text-[14px] text-[var(--color-success)]">
                                    check
                                  </span>
                                )}
                              </button>
                            )
                          })}
                        </div>
                      )
                    })()}
                    {(protoTabId != null || protoFigmaUrl) && (
                      <div className="mt-1.5 flex items-center justify-end">
                        <button
                          type="button"
                          onClick={handleUnbindProto}
                          className="inline-flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]"
                        >
                          <span className="material-symbols-outlined text-[12px]">link_off</span>
                          {t('debug.qa.prototypeRef.unbind')}
                        </button>
                      </div>
                    )}
                  </div>
                )}
              </div>
            </div>
          )}

          <div className={isHeroComposer ? 'flex min-w-0 flex-1 items-start gap-3' : 'min-w-0'}>
            <RichComposer
              ref={composerRef}
              dataRole="chat-composer"
              ariaLabel={composerPlaceholder}
              placeholder={composerPlaceholder}
              placeholderClassName={effectiveScene === 'work' && !isMemberSession ? 'px-1 py-1 text-sm leading-relaxed text-[var(--color-text-secondary)]' : undefined}
              initialValue={inputRef.current}
              disabled={isWorkspaceMissing}
              onChange={handleComposerChange}
              onKeyDown={handleKeyDown}
              onCompositionStart={() => { composingRef.current = true }}
              onCompositionEnd={() => { composingRef.current = false }}
              onBlur={() => { composingRef.current = false }}
              onPaste={handlePaste}
              className={
                effectiveScene === 'work' && !isMemberSession
                  ? `w-full max-h-[220px] overflow-y-auto px-1 py-1 text-sm leading-relaxed text-[var(--color-text-primary)] ${isHeroComposer ? 'min-h-[5.25rem]' : 'min-h-[3rem]'}`
                  : isHeroComposer
                  ? 'min-h-[84px] max-h-[220px] w-full flex-1 overflow-y-auto py-1 text-[12px] leading-relaxed text-[var(--color-text-primary)]'
                  : 'w-full max-h-[220px] min-h-[60px] overflow-y-auto py-1 text-sm leading-relaxed text-[var(--color-text-primary)]'
              }
            />
          </div>

          <div className={effectiveScene === 'work'
            ? 'flex items-center justify-between gap-2'
            : isHeroComposer
            ? 'flex items-start justify-between gap-2'
            : 'flex items-center justify-between gap-2 pt-1.5'}>
            <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1.5">
              {!isMemberSession && (
                <>
                  <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                    <input ref={attachmentPicker} type="file" multiple hidden onChange={handleFileSelect} />
                    {(effectiveScene === 'work' || effectiveScene === 'code') ? <><ComposerActions key={draftKey} sessionId={activeTabId} scene={effectiveScene} skills={workspaceSkills} selectedSkills={selectedSkills} onToggleSkill={toggleSkill} disabled={isWorkspaceMissing}
                      files={<>
                        <button type="button" className="sw-menu-item w-full" disabled={isWorkspaceMissing} onClick={() => attachmentPicker.current?.click()}>{zhComposer ? '上传附件' : 'Upload attachment'}</button>
                        <button type="button" className="sw-menu-item w-full" disabled={isWorkspaceMissing} onClick={() => composerRef.current?.insertReferenceTrigger()}>{zhComposer ? '@ 引用文件或会话' : '@ Reference file or session'}</button>
                      </>} knowledge={<SessionContextBar sessionId={activeTabId} scene={effectiveScene} section="knowledge" disabled={isActive} onMentionExpert={() => {}} />}>
                      {effectiveScene === 'work' && <SessionContextBar sessionId={activeTabId} scene={effectiveScene} section="binding" disabled={isActive} onMentionExpert={(name, id) => {
                        composerRef.current?.insertRefAtLastCaret(name, `expert:${id}`)
                        composerRef.current?.focus()
                      }} />}
                    </ComposerActions>
                    {effectiveScene === 'code' && usesCodingModes && <CodingModeSelector />}
                    {effectiveScene === 'code' && <ModelSelector runtimeKey={activeTabId ?? DRAFT_RUNTIME_SELECTION_KEY} disabled={isActive} />}
                    </> : <>
                    <button type="button" aria-label="添加附件" title="添加附件" disabled={isWorkspaceMissing}
                      className="material-symbols-outlined h-7 w-7 rounded-full text-[18px] hover:bg-[var(--color-surface-hover)] disabled:opacity-40"
                      onClick={() => attachmentPicker.current?.click()}>add</button>
                    <button type="button" aria-label="引用文件或会话" title="引用文件或会话" disabled={isWorkspaceMissing}
                      className="material-symbols-outlined h-7 w-7 rounded-full text-[17px] hover:bg-[var(--color-surface-hover)] disabled:opacity-40"
                      onClick={() => {
                        const prefix = inputRef.current.slice(0, Math.max(0, caretRef.current))
                        composerRef.current?.insertText(prefix && !/\s$/.test(prefix) ? ' @' : '@')
                        composerRef.current?.focus()
                      }}>alternate_email</button>
                    {usesCodingModes && <CodingModeSelector />}
                    <ModelSelector
                      runtimeKey={activeTabId ?? DRAFT_RUNTIME_SELECTION_KEY}
                      disabled={isActive}
                    />
                    {effectiveScene === 'create' && (
                      <SessionContextBar
                        sessionId={activeTabId}
                        scene={effectiveScene}
                        disabled={isActive}
                        onMentionExpert={(name, expertId) => {
                          composerRef.current?.insertRefAtLastCaret(name, `expert:${expertId}`)
                          composerRef.current?.focus()
                        }}
                      />
                    )}
                    </>}
                  </div>
                  {usesCodingModes && isDebugMode && !isMemberSession && activeTabId && (
                    <DebugInlineControls sessionId={activeTabId} />
                  )}
                </>
              )}
            </div>

            <div className="flex shrink-0 items-center gap-1">
              {!isMemberSession && effectiveScene === 'work' && <div className="max-w-[32vw] [&_button:first-child]:max-w-full [&_button:first-child]:truncate"><ModelSelector runtimeKey={activeTabId ?? DRAFT_RUNTIME_SELECTION_KEY} disabled={isActive} /></div>}
              {!isMemberSession && effectiveScene !== 'work' && (
                <TokenUsageRing sessionId={activeTabId ?? null} size={16} />
              )}
              {!isWorkspaceMissing && !isMemberSession && (
                <ComposerDictation key={draftKey} insert={text => {
                  if (draftKeyRef.current === draftKey) composerRef.current?.insertText(text)
                }} />
              )}
              {(() => {
                const useAccent = usesCodingModes && !isMemberSession && !!modeAccent
                let accentIdle: string
                let accentHover: string
                let accentFg: string
                if (useAccent && modeAccent) {
                  accentIdle = modeAccent.accent
                  accentHover = modeAccent.accentHover
                  accentFg = modeAccent.onAccent
                } else if (usesCodingModes && isPlanMode && !isMemberSession) {
                  accentIdle = 'var(--color-plan-accent)'
                  accentHover = 'var(--color-plan-accent-hover)'
                  accentFg = 'var(--color-on-plan-accent)'
                } else {
                  accentIdle = 'var(--color-text-primary)'
                  accentHover = 'var(--color-text-primary)'
                  accentFg = 'var(--color-surface)'
                }
                const stopLabel = showStopping ? t('chat.stopping') : t('chat.stopTitle')
                const sendLabel = showNoModelBanner
                  ? t('chat.noModel.sendTooltip')
                  : runActive || isMemberSession
                    ? t('common.send')
                    : t('common.run')
                const stopPaired = showSendButton
                const sendDisabled = !canSubmit
                const sendBg = sendButtonHover && !sendDisabled ? accentHover : accentIdle
                return (
                  <>
                    {showStopButton && (
                      <button
                        type="button"
                        onClick={handleStopClick}
                        disabled={showStopping}
                        aria-label={stopLabel}
                        title={stopLabel}
                        className={
                          stopPaired
                            ? 'flex h-8 w-8 flex-shrink-0 items-center justify-center rounded-full border border-[var(--color-border)] bg-[var(--color-surface-container-high)] text-[var(--color-text-primary)] transition-colors hover:bg-[var(--color-surface-container-highest)] disabled:cursor-not-allowed disabled:opacity-50'
                            : 'flex h-8 w-8 flex-shrink-0 items-center justify-center rounded-full shadow-[var(--shadow-button-primary)] transition-[filter,opacity] hover:brightness-95 disabled:cursor-not-allowed disabled:opacity-50'
                        }
                        style={stopPaired ? undefined : { backgroundColor: accentIdle, color: accentFg }}
                      >
                        {showStopping ? (
                          <svg
                            width="13"
                            height="13"
                            viewBox="0 0 24 24"
                            fill="none"
                            stroke="currentColor"
                            strokeWidth="3"
                            strokeLinecap="round"
                            className="animate-spin"
                            aria-hidden
                          >
                            <path d="M12 3a9 9 0 1 0 9 9" />
                          </svg>
                        ) : (
                          <svg
                            width={stopPaired ? 10 : 12}
                            height={stopPaired ? 10 : 12}
                            viewBox="0 0 24 24"
                            fill="currentColor"
                            aria-hidden
                          >
                            <rect x="5" y="5" width="14" height="14" rx="2" />
                          </svg>
                        )}
                      </button>
                    )}
                    {showSendButton && (
                      <button
                        type="button"
                        onClick={handleSubmit}
                        onMouseEnter={() => setSendButtonHover(true)}
                        onMouseLeave={() => setSendButtonHover(false)}
                        disabled={sendDisabled}
                        aria-label={sendLabel}
                        title={sendLabel}
                        className="flex h-8 w-8 flex-shrink-0 items-center justify-center rounded-full shadow-[var(--shadow-button-primary)] transition-all disabled:cursor-not-allowed disabled:opacity-50"
                        style={{ backgroundColor: sendBg, color: accentFg }}
                      >
                        <svg
                          width="14"
                          height="14"
                          viewBox="0 0 24 24"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="2.6"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                          aria-hidden
                        >
                          <line x1="12" y1="20" x2="12" y2="5" />
                          <polyline points="5,12 12,5 19,12" />
                        </svg>
                      </button>
                    )}
                  </>
                )
              })()}
            </div>
          </div>
        </div>

        {activeTabId && contextBlocked && (
          <div className="mt-2 flex flex-wrap items-center gap-2 px-1 text-xs text-[var(--color-text-secondary)]" role={contextError || connectorError ? 'alert' : 'status'}>
            {contextSaving ? (zhComposer ? '正在保存会话设置…' : 'Saving session settings…')
              : connectorError ? t('settings.mcp.sessionAccessUnconfirmed')
              : contextError ? (zhComposer ? '无法确认会话场景，暂不能发送。' : 'The session scene could not be confirmed. Sending is paused.')
              : (zhComposer ? '正在加载会话场景…' : 'Loading session scene…')}
            {!embedded && !contextSaving && connectorError && (
              <button type="button" className="shrink-0 underline" onClick={() => openWorkCenter('resources', { connectorsFor: activeTabId })}>
                {t('settings.mcp.openSessionAccess')}
              </button>
            )}
            {!contextSaving && !contextLoading && contextError && (
              <button type="button" className="underline" onClick={() => void useSessionContextStore.getState().load(activeTabId)}>{zhComposer ? '重试' : 'Retry'}</button>
            )}
          </div>
        )}
        {!isMemberSession && (
          <div className="mt-2 flex min-w-0 flex-wrap items-center justify-between gap-2 px-1">
            <div className="min-w-0 flex-1">
            {hasMessages ? (
              <ProjectContextChip
                workDir={resolvedWorkDir}
                repoName={gitInfo?.repoName || null}
                branch={gitInfo?.branch || null}
              />
            ) : (
              <DirectoryPicker
                value={resolvedWorkDir || ''}
                onChange={async (newWorkDir) => {
                  if (!activeTabId) {
                    onDraftWorkDirChange?.(newWorkDir)
                    return
                  }
                  if (embedded) {
                    const payload: MinimalWorkDirChangePayload = {
                      sessionId: activeTabId,
                      workDir: newWorkDir,
                    }
                    void emitMinimalEvent(MINIMAL_EVENT_WORKDIR_CHANGE, payload)
                    return
                  }
                  try {
                    await switchEmptySessionWorkDir(activeTabId, newWorkDir)
                  } catch (error) {
                    useUIStore.getState().addToast({
                      type: 'error',
                      message: t('minimal.error.workDirSwitchFailed', { error: error instanceof Error ? error.message : String(error) }),
                    })
                  }
                }}
              />
            )}
            </div>
            {activeTabId && <PermissionModeSelector key={activeTabId} value={permissionMode} workDir={resolvedWorkDir || undefined}
              onChange={mode => useChatStore.getState().setSessionPermissionMode(activeTabId, mode)} />}

          </div>
        )}
      </div>
    </div>
  )
}
