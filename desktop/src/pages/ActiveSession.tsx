// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo } from 'react'
import { useShallow } from 'zustand/react/shallow'
import { useTabStore } from '../stores/tabStore'
import { useSessionStore } from '../stores/sessionStore'
import { useChatStore } from '../stores/chatStore'
import { useCLITaskStore } from '../stores/cliTaskStore'
import { useTeamStore } from '../stores/teamStore'
import { useTranslation } from '../i18n'
import { resolveSessionTitle } from '../utils/sessionTitle'
import { MessageList } from '../components/chat/MessageList'
import { SectionErrorBoundary } from '../components/layout/SectionErrorBoundary'
import { ChatInput } from '../components/chat/ChatInput'
import { TurnCheckpointTimeline } from '../components/chat/TurnCheckpointTimeline'
import { DebugResultCard } from '../components/debug/DebugResultCard'
import { TeamStatusBar } from '../components/teams/TeamStatusBar'
import { SessionTaskBar } from '../components/chat/SessionTaskBar'
import { ActivePlanStickyBar } from '../components/chat/ActivePlanStickyBar'
import { ResourceWaitBanner } from '../components/chat/ResourceWaitBanner'
import { EmptySession, useDraftSessionLauncher } from './EmptySession'
import { HomeView } from '../components/home/HomeView'
const TASK_POLL_INTERVAL_MS = 10_000
const EMPTY_TOKEN_USAGE = { input_tokens: 0, output_tokens: 0 }

export function ActiveSession({ welcome = false }: { welcome?: boolean }) {
  const openTabId = useTabStore((s) => s.activeTabId)
  const activeTabId = welcome ? null : openTabId
  const launcher = useDraftSessionLauncher(welcome)
  const sessions = useSessionStore((s) => s.sessions)
  const connectToSession = useChatStore((s) => s.connectToSession)
  const { chatState, totalTokens, cumulativeCostUsd, hasMessages, hasStreamingText, historyLoaded } =
    useChatStore(
      useShallow((s) => {
        const st = activeTabId ? s.sessions[activeTabId] : undefined
        const usage = st?.tokenUsage ?? EMPTY_TOKEN_USAGE
        return {
          chatState: st?.chatState ?? 'idle',
          totalTokens: usage.input_tokens + usage.output_tokens,
          cumulativeCostUsd: st?.cumulativeCostUsd ?? 0,
          hasMessages: (st?.messages?.length ?? 0) > 0,
          hasStreamingText: !!st?.streamingText,
          historyLoaded: st?.historyLoaded === true,
        }
      }),
    )
  const fetchSessionTasks = useCLITaskStore((s) => s.fetchSessionTasks)
  const hasIncompleteTasks = useCLITaskStore((s) => {
    if (!activeTabId) return false
    const tasks = s.tasksBySessionId[activeTabId]
    if (!tasks || tasks.length === 0) return false
    return tasks.some((task) => task.status !== 'completed')
  })

  const session = sessions.find((s) => s.id === activeTabId)
  const memberInfo = useTeamStore((s) => activeTabId ? s.getMemberBySessionId(activeTabId) : null)
  const activeTeam = useTeamStore((s) => s.activeTeam)
  const isMemberSession = !!memberInfo

  useEffect(() => {
    if (activeTabId && !isMemberSession) {
      connectToSession(activeTabId)
    }
  }, [activeTabId, isMemberSession, connectToSession])

  useEffect(() => {
    if (!activeTabId || isMemberSession) return

    const shouldPollTasks = chatState !== 'idle' || hasIncompleteTasks

    if (!shouldPollTasks) {
      void fetchSessionTasks(activeTabId)
      return
    }

    void fetchSessionTasks(activeTabId)

    const timer = setInterval(() => {
      if (typeof document !== 'undefined' && document.visibilityState !== 'visible') return
      void fetchSessionTasks(activeTabId)
    }, TASK_POLL_INTERVAL_MS)

    return () => clearInterval(timer)
  }, [
    activeTabId,
    isMemberSession,
    chatState,
    hasIncompleteTasks,
    fetchSessionTasks,
  ])

  const t = useTranslation()
  const knownEmptySession = session ? (session.messageCount ?? 0) === 0 : false
  const isEmpty =
    !hasMessages &&
    !hasStreamingText &&
    chatState === 'idle' &&
    (historyLoaded || isMemberSession || knownEmptySession)

  const isActive = chatState !== 'idle'
  const showHero = welcome || (isEmpty && !isMemberSession)

  const lastUpdated = useMemo(() => {
    if (!session?.modifiedAt) return ''
    const diff = Date.now() - new Date(session.modifiedAt).getTime()
    if (diff < 60000) return t('session.timeJustNow')
    if (diff < 3600000) return t('session.timeMinutes', { n: Math.floor(diff / 60000) })
    if (diff < 86400000) return t('session.timeHours', { n: Math.floor(diff / 3600000) })
    return t('session.timeDays', { n: Math.floor(diff / 86400000) })
  }, [session?.modifiedAt, t])

  if (welcome) {
    return (
      <div className="relative flex min-h-0 flex-1 flex-col overflow-hidden bg-[var(--color-surface)] text-on-surface">
        <HomeView
          composer={
            <SectionErrorBoundary label="ChatInput" resetKeys={[activeTabId]}>
              <ChatInput
                variant="hero"
                draftWorkDir={launcher.workDir || undefined}
                onSubmit={launcher.submit}
                onDraftWorkDirChange={launcher.selectWorkDir}
                draftHandoffRef={launcher.handoffRef}
              />
            </SectionErrorBoundary>
          }
        />
      </div>
    )
  }

  return (
    <div
      className={`relative flex min-h-0 flex-1 flex-col overflow-hidden text-on-surface ${
        showHero ? 'bg-[var(--color-surface)]' : 'bg-background'
      }`}
    >
      {isMemberSession && (
        <div className="shrink-0 border-b border-[var(--color-border)] bg-[var(--color-surface-container)]">
          <div className="mx-auto max-w-[860px] flex items-center justify-between gap-4 px-8 py-2">
            <div className="min-w-0">
              <div className="flex items-center gap-3">
                {memberInfo?.status === 'running' && (
                  <span className="flex h-2 w-2 rounded-full bg-[var(--color-warning)] animate-pulse-dot" />
                )}
                {memberInfo?.status === 'completed' && (
                  <span className="material-symbols-outlined text-[16px] text-[var(--color-success)]" style={{ fontVariationSettings: "'FILL' 1" }}>check_circle</span>
                )}
                <span className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)]">smart_toy</span>
                <span className="text-sm font-semibold text-[var(--color-text-primary)]">
                  {memberInfo?.role}
                </span>
                {activeTeam && (
                  <span className="text-xs text-[var(--color-text-tertiary)]">
                    @ {activeTeam.name}
                  </span>
                )}
              </div>
              <p className="mt-1 text-[13px] text-[var(--color-text-tertiary)]">
                {t('teams.memberSessionHint')}
              </p>
            </div>
            <button
              onClick={() => {
                if (activeTeam?.leadSessionId) {
                  useTabStore.getState().openTab(
                    activeTeam.leadSessionId,
                    t('teams.leader'),
                    'session',
                  )
                }
              }}
              disabled={!activeTeam?.leadSessionId}
              className="flex h-8 shrink-0 items-center gap-1 text-sm font-medium text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)] transition-colors disabled:opacity-50 disabled:hover:text-[var(--color-text-secondary)]"
            >
              <span className="material-symbols-outlined text-[16px]">arrow_back</span>
              {t('teams.backToLeader')}
            </button>
          </div>
        </div>
      )}

      {showHero ? (
        <EmptySession />
      ) : isEmpty ? (
        <div className="flex min-h-0 flex-1 flex-col items-center justify-center overflow-hidden px-8 py-6">
          <div className="flex max-w-md flex-col items-center text-center">
            <span className="material-symbols-outlined text-[48px] mb-4 text-[var(--color-text-tertiary)]">smart_toy</span>
            <p className="text-[var(--color-text-secondary)]">
              {memberInfo?.status === 'running'
                ? `${memberInfo.role} ${t('teams.working')}`
                : t('teams.noMessages')}
            </p>
          </div>
        </div>
      ) : (
        <>
          {!isMemberSession && (
            <div className="mx-auto flex w-full min-w-0 max-w-[860px] items-center border-b border-outline-variant/10 px-8 py-3">
              <div className="min-w-0 flex-1">
                <h1
                  className="truncate text-lg font-bold font-headline text-on-surface leading-tight"
                  title={resolveSessionTitle(session?.title, t('session.untitled'))}
                >
                  {resolveSessionTitle(session?.title, t('session.untitled'))}
                </h1>
                <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5 text-[13px] text-[var(--color-text-secondary)] font-medium mt-1">
                  {isActive && (
                    <span className="flex items-center gap-1">
                      <span className="w-1.5 h-1.5 rounded-full bg-[var(--color-success)] animate-pulse-dot" />
                      {t('session.active')}
                    </span>
                  )}
                  {totalTokens > 0 && (
                    <>
                      <span className="text-[var(--color-outline)]">·</span>
                      <span title={t('session.lastTurnTokens')}>
                        {totalTokens.toLocaleString()} t
                      </span>
                    </>
                  )}
                  {cumulativeCostUsd > 0 && (
                    <>
                      <span className="text-[var(--color-outline)]">·</span>
                      <span title={t('session.sessionCost')}>
                        ${cumulativeCostUsd < 0.01
                          ? cumulativeCostUsd.toFixed(4)
                          : cumulativeCostUsd.toFixed(2)}
                      </span>
                    </>
                  )}
                  {lastUpdated && (
                    <>
                      <span className="text-[var(--color-outline)]">·</span>
                      <span>{t('session.lastUpdated', { time: lastUpdated })}</span>
                    </>
                  )}
                  {session?.messageCount !== undefined && session.messageCount > 0 && (
                    <>
                      <span className="text-[var(--color-outline)]">·</span>
                      <span>{t('session.messages', { count: session.messageCount })}</span>
                    </>
                  )}
                </div>
                {session?.workDirExists === false && (
                  <div className="mt-2 inline-flex max-w-full items-center gap-2 rounded-lg border border-[var(--color-error)]/20 bg-[var(--color-error)]/8 px-3 py-1.5 text-[13px] text-[var(--color-error)]">
                    <span className="material-symbols-outlined shrink-0 text-[16px]">warning</span>
                    <span className="min-w-0 truncate" title={session.workDir || undefined}>
                      {t('session.workspaceUnavailable', { dir: session.workDir || t('session.workspaceMissingFallback') })}
                    </span>
                  </div>
                )}
              </div>
            </div>
          )}

          {isMemberSession ? (
            <div className="relative flex flex-1 min-h-0 flex-col">
              <SectionErrorBoundary label="MessageList" resetKeys={[activeTabId]}>
                <MessageList />
              </SectionErrorBoundary>
            </div>
          ) : (
            <div className="relative flex flex-1 min-h-0 flex-col">
              <SectionErrorBoundary label="MessageList" resetKeys={[activeTabId]}>
                <MessageList sessionId={activeTabId} />
              </SectionErrorBoundary>
            </div>
          )}
        </>
      )}

      {!isMemberSession && activeTabId && <SessionTaskBar />}

      {!isMemberSession && activeTabId && (
        <SectionErrorBoundary label="ActivePlanStickyBar" resetKeys={[activeTabId]}>
          <ActivePlanStickyBar sessionId={activeTabId} />
        </SectionErrorBoundary>
      )}

      {activeTabId && <TeamStatusBar />}

      {!isMemberSession && activeTabId && (
        <SectionErrorBoundary label="ResourceWaitBanner" resetKeys={[activeTabId]}>
          <ResourceWaitBanner sessionId={activeTabId} />
        </SectionErrorBoundary>
      )}

      {!isMemberSession && activeTabId && (
        <SectionErrorBoundary label="DebugResultCard" resetKeys={[activeTabId]}>
          <DebugResultCard sessionId={activeTabId} />
        </SectionErrorBoundary>
      )}

      {activeTabId && !isMemberSession && (
        <SectionErrorBoundary label="TurnCheckpointTimeline" resetKeys={[activeTabId]}>
          <TurnCheckpointTimeline sessionId={activeTabId} />
        </SectionErrorBoundary>
      )}
      <SectionErrorBoundary label="ChatInput" resetKeys={[activeTabId]}>
        <ChatInput
          variant={showHero ? 'hero' : 'default'}
          draftWorkDir={welcome ? launcher.workDir || undefined : undefined}
          onSubmit={welcome ? launcher.submit : undefined}
          onDraftWorkDirChange={launcher.selectWorkDir}
          draftHandoffRef={launcher.handoffRef}
        />
      </SectionErrorBoundary>
    </div>
  )
}
