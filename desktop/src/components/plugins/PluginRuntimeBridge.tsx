import { useEffect } from 'react'
import { useNativePluginStore } from '../../stores/nativePluginStore'
import { usePluginClientStore } from '../../stores/pluginClientStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useChatStore } from '../../stores/chatStore'
import { useProviderStore } from '../../stores/providerStore'
import { useSessionRuntimeStore } from '../../stores/sessionRuntimeStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useUIStore } from '../../stores/uiStore'
import { useTabStore, isSessionTabId } from '../../stores/tabStore'
import { fillComposer } from '../../lib/composerBus'
import { hasAnyAvailableModel } from '../../utils/modelAvailability'
import { resolveDraftRuntimeSelection } from '../controls/draftRuntimeSelection'
import type { RuntimeSelection } from '../../types/runtime'

async function applyRuntimeSelection(sessionId: string): Promise<boolean> {
  const settings = useSettingsStore.getState()
  let providerState = useProviderStore.getState()
  if (settings.activeProviderName && providerState.providers.length === 0 && !providerState.isLoading) {
    await providerState.fetchProviders()
    providerState = useProviderStore.getState()
  }
  if (!hasAnyAvailableModel()) {
    useUIStore.getState().addToast({
      type: 'warning',
      message: '请先配置可用的模型与供应商，插件助手才能发送消息。',
      duration: 8000,
      action: {
        label: '打开模型设置',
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
  const selection: RuntimeSelection =
    resolveDraftRuntimeSelection(providerState.providers, inferredProviderId, settings.currentModel?.id) ?? {
      providerId: inferredProviderId,
      modelId: '',
    }
  useSessionRuntimeStore.getState().setSelection(sessionId, selection)
  useChatStore.getState().setSessionRuntime(sessionId, selection, { persist: false })
  return true
}

async function createPluginSession(prompt?: string): Promise<string | null> {
  const sessionStore = useSessionStore.getState()
  const workDir = sessionStore.resolveWorkDirForNewSessionTab(useTabStore.getState().activeTabId)
  const sessionId = await sessionStore.createSession(workDir)
  if (!(await applyRuntimeSelection(sessionId))) {
    await useSessionStore.getState().deleteSession(sessionId)
    return null
  }
  useTabStore.getState().openTab(sessionId, '', 'session')
  useChatStore.getState().connectToSession(sessionId)
  if (prompt) fillComposer(prompt)
  return sessionId
}

async function sendToPluginSession(prompt: string, sessionId?: string) {
  const existing = sessionId && isSessionTabId(sessionId) && useSessionStore.getState().sessions.some((session) => session.id === sessionId)
    ? sessionId
    : null
  if (!existing) {
    const created = await createPluginSession()
    if (!created) return
    useChatStore.getState().sendMessage(created, prompt)
    return
  }
  if (!useSessionRuntimeStore.getState().selections[existing]) {
    if (!(await applyRuntimeSelection(existing))) return
  }
  useTabStore.getState().openTab(existing, '', 'session')
  useChatStore.getState().connectToSession(existing)
  useChatStore.getState().sendMessage(existing, prompt)
}

export function PluginRuntimeBridge() {
  const catalog = useNativePluginStore((state) => state.catalog)
  const loadEnabled = usePluginClientStore((state) => state.loadEnabled)
  useEffect(() => {
    if (catalog?.installed) void loadEnabled(catalog.installed)
  }, [catalog?.installed, loadEnabled])
  useEffect(() => {
    const start = (event: Event) => {
      const detail = (event as CustomEvent<{ prompt?: string; send?: boolean; sessionId?: string }>).detail ?? {}
      const prompt = detail.prompt?.trim()
      if (!prompt) return
      if (detail.send) {
        void sendToPluginSession(prompt, detail.sessionId)
        return
      }
      void createPluginSession(prompt)
    }
    window.addEventListener('sen-plugin-start-session', start)
    return () => window.removeEventListener('sen-plugin-start-session', start)
  }, [])
  return null
}
