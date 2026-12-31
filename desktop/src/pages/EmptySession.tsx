// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useCallback, useEffect, useRef, useState } from 'react'
import { useTranslation } from '../i18n'
import { useSessionStore } from '../stores/sessionStore'
import { useChatStore } from '../stores/chatStore'
import { useProviderStore } from '../stores/providerStore'
import { useSessionRuntimeStore } from '../stores/sessionRuntimeStore'
import { useSettingsStore } from '../stores/settingsStore'
import { useUIStore } from '../stores/uiStore'
import { useTabStore } from '../stores/tabStore'
import type { RuntimeSelection } from '../types/runtime'
import { hasAnyAvailableModel } from '../utils/modelAvailability'
import { resolveDraftRuntimeSelection } from '../components/controls/draftRuntimeSelection'

type SendMessage = ReturnType<typeof useChatStore.getState>['sendMessage']

export type DraftSessionSubmit = (...args: Parameters<SendMessage>) => Promise<boolean>

export type DraftSessionHandoff = { current: string | null }

export type DraftSessionLauncher = {
  workDir: string
  selectWorkDir: (path: string) => void
  submit: DraftSessionSubmit
  handoffRef: DraftSessionHandoff
}

export function useDraftSessionLauncher(active: boolean): DraftSessionLauncher {
  const t = useTranslation()
  const [workDir, setWorkDir] = useState('')
  const submittingRef = useRef(false)
  const handoffRef = useRef<string | null>(null)
  const createSession = useSessionStore((state) => state.createSession)
  const sendMessage = useChatStore((state) => state.sendMessage)
  const setSessionRuntime = useChatStore((state) => state.setSessionRuntime)
  const connectToSession = useChatStore((state) => state.connectToSession)
  const setActiveView = useUIStore((state) => state.setActiveView)
  const addToast = useUIStore((state) => state.addToast)

  useEffect(() => {
    if (!active) setWorkDir('')
  }, [active])

  const selectWorkDir = useCallback((path: string) => {
    setWorkDir(path)
    useSessionStore.getState().setUserPinnedSessionWorkDir(path)
  }, [])

  const submit = useCallback<DraftSessionSubmit>(
    async (_sessionId, text, attachments, opts) => {
      if (submittingRef.current) return false
      submittingRef.current = true
      try {
        const settings = useSettingsStore.getState()
        let providerState = useProviderStore.getState()
        if (
          settings.activeProviderName &&
          providerState.providers.length === 0 &&
          !providerState.isLoading
        ) {
          await providerState.fetchProviders()
          providerState = useProviderStore.getState()
        }
        if (!hasAnyAvailableModel()) {
          addToast({
            type: 'warning',
            message: t('chat.noModel.warning'),
            duration: 8000,
            action: {
              label: t('chat.noModel.openSettings'),
              onClick: () => useUIStore.getState().openSettingsOverlay('providers'),
            },
          })
          return false
        }
        const inferredProviderId = providerState.activeId ?? (
          settings.activeProviderName
            ? providerState.providers.find((provider) => provider.name === settings.activeProviderName)?.id ?? null
            : null
        )
        const draftSelection: RuntimeSelection =
          resolveDraftRuntimeSelection(
            providerState.providers,
            inferredProviderId,
            settings.currentModel?.id,
          ) ?? { providerId: inferredProviderId, modelId: '' }
        const sessionId = await createSession(workDir || undefined)
        setActiveView('code')
        handoffRef.current = sessionId
        useTabStore.getState().openTab(sessionId, t('sidebar.untitled'))
        connectToSession(sessionId)
        useSessionRuntimeStore.getState().setSelection(sessionId, draftSelection)
        setSessionRuntime(sessionId, draftSelection, { persist: false })
        sendMessage(sessionId, text, attachments, opts)
        return true
      } catch (error) {
        addToast({
          type: 'error',
          message: error instanceof Error ? error.message : t('empty.failedToCreate'),
        })
        return false
      } finally {
        submittingRef.current = false
      }
    },
    [workDir, createSession, sendMessage, setSessionRuntime, connectToSession, setActiveView, addToast, t],
  )

  return { workDir, selectWorkDir, submit, handoffRef }
}

export function EmptySession() {
  const t = useTranslation()
  return (
    <div className="flex min-h-0 flex-1 flex-col items-center justify-center overflow-hidden px-8 py-6">
      <div className="flex max-w-md flex-col items-center text-center">
        <img
          src="/app-icon.png"
          alt="SenWork"
          className="mb-6 h-24 w-24 [@media(max-height:640px)]:mb-3 [@media(max-height:640px)]:h-14 [@media(max-height:640px)]:w-14 [@media(max-height:500px)]:hidden"
        />
        <h1 className="mb-2 text-3xl font-extrabold tracking-tight text-[var(--color-text-primary)] [@media(max-height:640px)]:text-2xl" style={{ fontFamily: 'var(--font-headline)' }}>
          {t('empty.title')}
        </h1>
        <p className="mx-auto max-w-xs text-[var(--color-text-secondary)] [@media(max-height:500px)]:hidden" style={{ fontFamily: 'var(--font-body)' }}>
          {t('empty.subtitle')}
        </p>
      </div>
    </div>
  )
}
