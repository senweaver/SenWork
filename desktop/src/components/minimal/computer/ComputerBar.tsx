// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { activateMinimalButton, handleMinimalMenuTrigger } from '../menuInteraction'
import { useCallback, useEffect, useRef, useState } from 'react'
import { useTranslation, type TranslationKey } from '../../../i18n'
import { useSettingsStore } from '../../../stores/settingsStore'
import { useMinimalStore } from '../../../stores/minimalStore'
import { useMinimalComputerStore, isComputerBusy } from '../../../stores/minimalComputerStore'
import { useMinimalRecorderStore } from '../../../stores/minimalRecorderStore'
import { useVoiceControlStore } from '../../../stores/voiceControlStore'
import { useComputerUseStore, type ComputerStatus } from '../../../stores/computerUseStore'
import { actionTypeKey, percentText } from '../../../lib/computerTask'
import {
  MINIMAL_COLLAPSED_HEIGHT,
  MINIMAL_COLLAPSED_WIDTH,
  MINIMAL_EVENT_COMPUTER_STOP,
  MINIMAL_EVENT_INPUT_HIDDEN,
  MINIMAL_EVENT_RECORDER_CONTROL,
  exitMinimalMode,
  hideMinimalInput,
  positionMinimalInitial,
  requestMainSettings,
  resizeMinimalWindow,
  showMinimalInput,
} from '../../../lib/minimalMode'
import { ComputerMenu } from './ComputerMenu'

const MENU_WIDTH = 236
const MENU_MIN_HEIGHT = 210
const STACK_GAP = 10
const DRAG_THRESHOLD = 4
const DOUBLE_CLICK_MS = 240
const INPUT_TOGGLE_WINDOW_MS = 400
const MIC_TAP_MS = 320

function statusKey(status: ComputerStatus): TranslationKey {
  switch (status) {
    case 'connecting':
      return 'computerUse.connecting'
    case 'running':
      return 'computerUse.status.running'
    case 'thinking':
      return 'computerUse.status.thinking'
    case 'finished':
      return 'computerUse.status.finished'
    case 'call_user':
      return 'computerUse.status.callUser'
    case 'error':
      return 'computerUse.status.error'
    case 'stopped':
      return 'computerUse.status.stopped'
    default:
      return 'computerUse.status.idle'
  }
}

export function ComputerBar() {
  const t = useTranslation()
  const scene = useSettingsStore((s) => s.locale === 'zh') ? '操控' : t('minimal.computer.subtitle')
  const opacityPct = useMinimalStore((s) => s.opacityPct)

  const status = useMinimalComputerStore((s) => s.status)
  const statusMessage = useMinimalComputerStore((s) => s.statusMessage)
  const error = useMinimalComputerStore((s) => s.error)
  const lastThought = useMinimalComputerStore((s) => s.lastThought)
  const lastAction = useMinimalComputerStore((s) => s.lastAction)
  const lastActionType = useMinimalComputerStore((s) => s.lastActionType)
  const lastDecision = useMinimalComputerStore((s) => s.lastDecision)
  const stepCount = useMinimalComputerStore((s) => s.stepCount)
  const pendingSteer = useMinimalComputerStore((s) => s.pendingSteer)
  const lastUserUpdate = useMinimalComputerStore((s) => s.lastUserUpdate)
  const decision = useComputerUseStore((s) => s.decision)
  const decisionOffline = decision !== null && !decision.available

  const recStatus = useMinimalRecorderStore((s) => s.status)
  const recStepCount = useMinimalRecorderStore((s) => s.stepCount)
  const recStatusMessage = useMinimalRecorderStore((s) => s.statusMessage)
  const recording = recStatus === 'recording'
  const generating = recStatus === 'generating'

  const voiceEnabled = useVoiceControlStore((s) => s.enabled)
  const voiceAvailable = useVoiceControlStore((s) => s.available)
  const voicePhase = useVoiceControlStore((s) => s.phase)
  const voicePartial = useVoiceControlStore((s) => s.partialText)
  const voicePending = useVoiceControlStore((s) => s.pendingText)
  const voiceRecognizing = useVoiceControlStore((s) => s.recognizing)
  const voiceCountdownMs = useVoiceControlStore((s) => s.countdownMs)
  const voiceLevel = useVoiceControlStore((s) => s.level)
  const voiceError = useVoiceControlStore((s) => s.error)
  const voiceSpeaking = useVoiceControlStore((s) => s.speaking)
  const voiceListening = voicePhase === 'listening' || voicePhase === 'connecting'
  const voiceFinalizing = voicePhase === 'finalizing'
  const voicePendingActive = voicePhase === 'pending' || (voicePending.length > 0 && voiceListening)

  const busy = isComputerBusy(status)
  const attention = status === 'call_user'

  const [menuOpen, setMenuOpen] = useState(false)
  const [menuHeight, setMenuHeight] = useState(0)

  const clickTimerRef = useRef<number | null>(null)
  const dragStateRef = useRef<{ x: number; y: number; dragging: boolean } | null>(null)
  const [geometryReady, setGeometryReady] = useState(false)
  const inputHiddenAtRef = useRef(0)
  const micPressRef = useRef<{ startedAt: number; wasListening: boolean } | null>(null)

  useEffect(() => {
    void (async () => {
      await positionMinimalInitial()
      setGeometryReady(true)
    })()
    return () => {
      if (clickTimerRef.current !== null) window.clearTimeout(clickTimerRef.current)
    }
  }, [])

  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | null = null
    void (async () => {
      try {
        const { listen } = await import('@tauri-apps/api/event')
        const off = await listen(MINIMAL_EVENT_INPUT_HIDDEN, () => {
          inputHiddenAtRef.current = Date.now()
        })
        if (disposed) off()
        else unlisten = off
      } catch {

      }
    })()
    return () => {
      disposed = true
      if (unlisten) unlisten()
    }
  }, [])

  useEffect(() => {
    if (!geometryReady) return
    if (!menuOpen) {
      void resizeMinimalWindow(MINIMAL_COLLAPSED_WIDTH, MINIMAL_COLLAPSED_HEIGHT)
      return
    }
    const extra = Math.max(menuHeight, MENU_MIN_HEIGHT) + STACK_GAP
    void resizeMinimalWindow(MENU_WIDTH, MINIMAL_COLLAPSED_HEIGHT + extra)
  }, [geometryReady, menuOpen, menuHeight])

  const closeMenu = useCallback(() => setMenuOpen(false), [])

  const stoppable = busy || attention || recording
  const handleOrbClick = (event: React.MouseEvent) => {
    if (!stoppable) return
    event.stopPropagation()
    dragStateRef.current = null
    if (clickTimerRef.current !== null) {
      window.clearTimeout(clickTimerRef.current)
      clickTimerRef.current = null
    }
    void (async () => {
      try {
        const { emit } = await import('@tauri-apps/api/event')
        if (recording) {
          await emit(MINIMAL_EVENT_RECORDER_CONTROL, { action: 'stop' })
        } else {
          await emit(MINIMAL_EVENT_COMPUTER_STOP)
        }
      } catch (err) {
        console.warn('[minimal] emit stop failed', err)
      }
    })()
  }

  useEffect(() => {
    if (!menuOpen) return
    let unlisten: (() => void) | null = null
    let cancelled = false
    void (async () => {
      try {
        const { getCurrentWindow } = await import('@tauri-apps/api/window')
        const un = await getCurrentWindow().onFocusChanged(({ payload: focused }) => {
          if (!focused) closeMenu()
        })
        if (cancelled) un()
        else unlisten = un
      } catch {

      }
    })()
    return () => {
      cancelled = true
      if (unlisten) unlisten()
    }
  }, [menuOpen, closeMenu])

  const handlePointerDown = (event: React.PointerEvent) => {
    if (event.button !== 0) return
    dragStateRef.current = { x: event.clientX, y: event.clientY, dragging: false }
  }

  const handlePointerMove = (event: React.PointerEvent) => {
    const state = dragStateRef.current
    if (!state || state.dragging || (event.buttons & 1) === 0) return
    if (
      Math.abs(event.clientX - state.x) > DRAG_THRESHOLD ||
      Math.abs(event.clientY - state.y) > DRAG_THRESHOLD
    ) {
      state.dragging = true
      void hideMinimalInput()
      void (async () => {
        try {
          const { getCurrentWindow } = await import('@tauri-apps/api/window')
          await getCurrentWindow().startDragging()
        } catch {

        }
      })()
    }
  }

  const handleCardClick = () => {
    if (dragStateRef.current?.dragging) {
      dragStateRef.current = null
      return
    }
    dragStateRef.current = null
    if (clickTimerRef.current !== null) {
      window.clearTimeout(clickTimerRef.current)
      clickTimerRef.current = null
      void exitMinimalMode()
      return
    }
    clickTimerRef.current = window.setTimeout(() => {
      clickTimerRef.current = null
      if (menuOpen) {
        setMenuOpen(false)
        return
      }
      if (Date.now() - inputHiddenAtRef.current < INPUT_TOGGLE_WINDOW_MS) return
      void showMinimalInput('computer')
    }, DOUBLE_CLICK_MS)
  }

  const handleContextMenu = (event: React.MouseEvent) => {
    event.preventDefault()
    setMenuOpen(true)
  }

  const handleMicPointerDown = (event: React.PointerEvent) => {
    event.stopPropagation()
    if (event.button !== 0) return
    const voice = useVoiceControlStore.getState()
    if (!voice.available) {
      micPressRef.current = null
      return
    }
    const listening = voice.phase === 'listening' || voice.phase === 'connecting'
    micPressRef.current = { startedAt: Date.now(), wasListening: listening }
    if (!listening) {
      try {
        event.currentTarget.setPointerCapture(event.pointerId)
      } catch {

      }
      voice.pressStart()
    }
  }

  const handleMicPointerUp = (event: React.PointerEvent) => {
    event.stopPropagation()
    const press = micPressRef.current
    micPressRef.current = null
    try {
      event.currentTarget.releasePointerCapture(event.pointerId)
    } catch {

    }
    const voice = useVoiceControlStore.getState()
    if (!press) {
      if (!voice.available) void requestMainSettings('voice')
      return
    }
    if (press.wasListening) {
      voice.stopListening()
      return
    }
    if (Date.now() - press.startedAt < MIC_TAP_MS) {
      voice.holdAsToggle()
    } else {
      voice.pressEnd()
    }
  }

  const handleMicPointerCancel = (event: React.PointerEvent) => {
    event.stopPropagation()
    const press = micPressRef.current
    micPressRef.current = null
    if (press && !press.wasListening) useVoiceControlStore.getState().pressEnd()
  }

  const handleMicClick = (event: React.MouseEvent) => {
    event.stopPropagation()
    if (event.detail !== 0) return
    const voice = useVoiceControlStore.getState()
    if (!voice.available) void requestMainSettings('voice')
    else voice.toggleListening()
  }

  const voiceStatusText = (() => {
    if (!voiceEnabled) return null
    if (voicePhase === 'connecting') return t('minimal.computer.voice.connecting')
    if (voicePhase === 'listening') {
      if (voicePartial) return voicePartial
      if (voiceRecognizing) return t('minimal.computer.voice.recognizing')
      if (voicePending && voiceCountdownMs > 0) {
        return `${t('minimal.computer.voice.sendingIn', {
          seconds: (voiceCountdownMs / 1000).toFixed(1),
        })} · ${voicePending}`
      }
      if (voicePending) return `${t('minimal.computer.voice.pendingConfirm')} · ${voicePending}`
      return t('minimal.computer.voice.listening')
    }
    if (voicePhase === 'finalizing') {
      if (voicePartial) return voicePartial
      if (voiceRecognizing) return t('minimal.computer.voice.recognizing')
      return t('minimal.computer.voice.finalizing')
    }
    if (voicePhase === 'pending') {
      if (voiceCountdownMs > 0) {
        return `${t('minimal.computer.voice.sendingIn', {
          seconds: (voiceCountdownMs / 1000).toFixed(1),
        })} · ${voicePending}`
      }
      return `${t('minimal.computer.voice.pendingConfirm')} · ${voicePending}`
    }
    if (voicePhase === 'unavailable') return t('minimal.computer.voice.unavailable')
    if (voiceError) return voiceError
    if (voiceSpeaking) return t('minimal.computer.voice.speaking')
    return null
  })()

  const recorderText = recording
    ? `${t('computerUse.record.recording')} · ${t('computerUse.record.stepsRecorded', {
        count: recStepCount,
      })}${recStatusMessage ? ` · ${recStatusMessage}` : ''}`
    : generating
      ? t('computerUse.record.generating')
      : null
  const steerText =
    busy && pendingSteer
      ? `${t('minimal.computer.steerPending')} · ${pendingSteer}`
      : busy && lastUserUpdate
        ? `${t('minimal.computer.steerApplied')} · ${lastUserUpdate}`
        : null
  const actionKey = lastActionType ? actionTypeKey(lastActionType) : null
  const decisionText = lastDecision
    ? [
        percentText(lastDecision.confidence),
        t('computerUse.decision.latencyValue', { count: lastDecision.latencyMs }),
      ]
        .filter(Boolean)
        .join(' · ')
    : null
  const actionText = [actionKey ? t(actionKey) : null, lastAction].filter(Boolean).join(' ')
  const stepText =
    [
      lastThought,
      lastAction && lastThought?.includes(lastAction) ? null : actionText,
      decisionText,
    ]
      .filter(Boolean)
      .join(' · ') || null
  const marqueeText =
    voiceStatusText ||
    recorderText ||
    error ||
    (attention ? statusMessage : null) ||
    steerText ||
    (busy ? stepText || statusMessage : statusMessage || stepText) ||
    t(statusKey(status))
  const idleText = decisionOffline
    ? t('computerUse.decision.disconnected')
    : t('minimal.computer.idle')
  const scrolling =
    !voiceListening && !voiceFinalizing && (busy || attention || recording || generating)
  const voiceActive = voiceListening || voiceFinalizing
  const micTitle = !voiceAvailable
    ? t('minimal.computer.voice.setup')
    : voiceListening
      ? t('minimal.computer.voice.stopListening')
      : t('minimal.computer.voice.micHint')

  return (
    <div
      className="sw-minimal-stack flex h-screen w-screen flex-col items-end justify-end overflow-hidden"
      style={{ opacity: opacityPct / 100 }}
    >
      {menuOpen && <ComputerMenu onClose={closeMenu} onHeightChange={setMenuHeight} />}

      <div
        role="button"
        tabIndex={0}
        aria-label={`SenWork · ${scene}`}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        data-minimal-trigger
        aria-controls={menuOpen ? 'minimal-actions' : undefined}
        aria-expanded={menuOpen}
        onKeyDown={(event) => handleMinimalMenuTrigger(event, () => setMenuOpen(true))}
        onClick={handleCardClick}
        onContextMenu={handleContextMenu}
        className="flex h-[64px] w-[168px] shrink-0 cursor-pointer select-none items-center gap-2.5 rounded-[20px] border border-white/60 px-2.5 shadow-[0_8px_28px_rgba(30,58,95,0.28)]"
        style={{
          background: recording
            ? 'linear-gradient(135deg, #ffd6d6 0%, #ffecec 45%, #cfe4ff 100%)'
            : voiceActive
              ? 'linear-gradient(135deg, #d6f0ff 0%, #e9f7ff 45%, #dcd6ff 100%)'
              : attention
                ? 'linear-gradient(135deg, #ffe9c2 0%, #fff4e0 45%, #cfe4ff 100%)'
                : 'linear-gradient(135deg, #cfe4ff 0%, #e8f1ff 45%, #fdefc4 100%)',
        }}
      >
        <div
          role={stoppable ? 'button' : undefined}
          aria-label={
            stoppable
              ? recording
                ? t('computerUse.record.stop')
                : t('minimal.computer.stop')
              : undefined
          }
          title={
            stoppable
              ? recording
                ? t('computerUse.record.stop')
                : t('minimal.computer.stop')
              : undefined
          }
          tabIndex={stoppable ? 0 : undefined}
          onKeyDown={stoppable ? activateMinimalButton : undefined}
          onClick={handleOrbClick}
          onPointerDown={stoppable ? (event) => event.stopPropagation() : undefined}
          className={`group/orb relative flex h-11 w-11 shrink-0 items-center justify-center ${
            stoppable ? 'cursor-pointer' : ''
          }`}
        >
          {voiceActive && (
            <span
              className="absolute rounded-full bg-[#38bdf8]/25 transition-transform duration-75"
              style={{
                inset: -6,
                transform: `scale(${1 + Math.min(1, voiceLevel) * 0.35})`,
              }}
              aria-hidden
            />
          )}
          <span
            className={`absolute inset-0 rounded-full ${busy || recording ? 'animate-spin' : ''}`}
            style={{
              background: recording
                ? 'conic-gradient(from 180deg, #ef4444, #f87171, #fcd34d, #ef4444)'
                : voiceActive
                  ? 'conic-gradient(from 180deg, #0ea5e9, #38bdf8, #a78bfa, #0ea5e9)'
                  : 'conic-gradient(from 180deg, #60a5fa, #93c5fd, #fcd34d, #60a5fa)',
              opacity: busy || recording || voiceActive ? 1 : 0.55,
              animationDuration: '2.4s',
            }}
            aria-hidden
          />
          <span className="absolute inset-[3px] rounded-full bg-white/92" aria-hidden />
          <span className="relative flex flex-col items-center leading-none">
            {recording ? (
              <>
                <span className="text-[15px] font-bold text-[#b91c1c]">{recStepCount}</span>
                <span className="mt-[1px] text-[7px] font-medium uppercase tracking-wide text-[#b91c1c]">
                  {t('minimal.computer.rec')}
                </span>
              </>
            ) : busy ? (
              <>
                <span className="text-[15px] font-bold text-[#1e3a5f]">{stepCount}</span>
                <span className="mt-[1px] text-[7px] font-medium uppercase tracking-wide text-[#4a6b8a]">
                  {t('minimal.computer.steps')}
                </span>
              </>
            ) : (
              <span className="material-symbols-outlined text-[22px] text-[#1e3a5f]">
                desktop_windows
              </span>
            )}
          </span>
          {stoppable && (
            <span
              className="absolute bottom-0 right-0 flex h-5 w-5 items-center justify-center rounded-full border border-white bg-red-500 shadow-sm"
              aria-hidden
            >
              <span className="h-2 w-2 rounded-[2px] bg-white" />
            </span>
          )}
        </div>

        <div className="flex min-w-0 flex-1 flex-col justify-center">
          <div className="flex items-center gap-1">
            <img src="/app-icon.svg" alt="" className="h-3.5 w-3.5 shrink-0" draggable={false} />
            <span className="truncate text-[12px] font-semibold text-[#1e3a5f]">
              SenWork
            </span>
            <span className="truncate text-[11px] font-medium text-[#4a6b8a]" title={scene}>
              {scene}
            </span>
            {voiceEnabled && (
              <button
                type="button"
                aria-label={micTitle}
                title={micTitle}
                aria-pressed={voiceListening}
                onPointerDown={handleMicPointerDown}
                onPointerUp={handleMicPointerUp}
                onPointerCancel={handleMicPointerCancel}
                onLostPointerCapture={handleMicPointerCancel}
                onClick={handleMicClick}
                onDoubleClick={(event) => event.stopPropagation()}
                className={`ml-auto flex h-5 w-5 shrink-0 items-center justify-center rounded-full border transition-colors ${
                  voiceListening
                    ? 'border-[#0284c7] bg-[#0ea5e9] text-white shadow-[0_0_0_3px_rgba(14,165,233,0.25)]'
                    : voiceFinalizing
                      ? 'border-[#7c3aed]/40 bg-[#ede9fe] text-[#6d28d9]'
                      : voiceAvailable
                        ? 'border-white/70 bg-white/80 text-[#1e3a5f] hover:bg-white'
                        : 'border-dashed border-[#94a3b8] bg-white/50 text-[#94a3b8]'
                }`}
              >
                <span className="material-symbols-outlined text-[13px] leading-none">
                  {voiceAvailable ? (voiceListening ? 'graphic_eq' : 'mic') : 'mic_off'}
                </span>
              </button>
            )}
          </div>
          <div className="mt-0.5 flex items-center gap-1">
            <span
              className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                voiceActive
                  ? 'bg-[#0ea5e9] animate-pulse-dot'
                  : recording || generating
                    ? 'bg-[#e5484d] animate-pulse-dot'
                    : attention
                      ? 'bg-[#e8850c] animate-pulse-dot'
                      : busy
                        ? 'bg-[#22a06b] animate-pulse-dot'
                        : decisionOffline && status === 'idle'
                          ? 'bg-[#e8850c]'
                          : 'bg-[#93a4b8]'
              }`}
              aria-hidden
            />
            <div className="relative min-w-0 flex-1 overflow-hidden">
              {scrolling ? (
                <div className="flex w-max animate-minimal-marquee">
                  <span className="whitespace-nowrap pr-8 text-[11px] text-[#4a5a72]">
                    {marqueeText}
                  </span>
                  <span
                    className="whitespace-nowrap pr-8 text-[11px] text-[#4a5a72]"
                    aria-hidden
                  >
                    {marqueeText}
                  </span>
                </div>
              ) : (
                <span
                  className={`block truncate text-[11px] ${
                    voiceStatusText ? 'text-[#0c4a6e]' : 'text-[#4a5a72]'
                  }`}
                >
                  {status === 'idle' && !voiceStatusText ? idleText : marqueeText}
                </span>
              )}
            </div>
            {voicePendingActive && (
              <span className="flex shrink-0 items-center gap-0.5">
                <button
                  type="button"
                  aria-label={t('minimal.computer.voice.sendNow')}
                  title={t('minimal.computer.voice.sendNow')}
                  onPointerDown={(event) => event.stopPropagation()}
                  onClick={(event) => {
                    event.stopPropagation()
                    useVoiceControlStore.getState().sendPendingNow()
                  }}
                  className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-[#22a06b] text-white"
                >
                  <span className="material-symbols-outlined text-[11px] leading-none">check</span>
                </button>
                <button
                  type="button"
                  aria-label={t('minimal.computer.voice.cancel')}
                  title={t('minimal.computer.voice.cancel')}
                  onPointerDown={(event) => event.stopPropagation()}
                  onClick={(event) => {
                    event.stopPropagation()
                    useVoiceControlStore.getState().cancelPending()
                  }}
                  className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-[#e5484d] text-white"
                >
                  <span className="material-symbols-outlined text-[11px] leading-none">close</span>
                </button>
              </span>
            )}
          </div>
        </div>
      </div>
    </div>
  )
}
