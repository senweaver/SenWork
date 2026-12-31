// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useRef, useState } from 'react'
import { useTranslation, type TranslationKey } from '../../../i18n'
import { useMinimalRecorderStore } from '../../../stores/minimalRecorderStore'
import { isComputerBusy, useMinimalComputerStore } from '../../../stores/minimalComputerStore'
import { emitMinimalEvent, MINIMAL_EVENT_COMPUTER_STOP, MINIMAL_EVENT_RECORDER_CONTROL } from '../../../lib/minimalMode'
import { ComputerComposer } from './ComputerComposer'
import { RecorderPane } from './RecorderPane'
import { SkillsPane } from './SkillsPane'

type PanelTab = 'task' | 'record' | 'skills'

type ComputerPanelProps = {
  onHeightChange: (height: number) => void
  onSubmitted: () => void
}

const TAB_KEYS: Record<PanelTab, TranslationKey> = {
  task: 'minimal.computer.tab.task',
  record: 'minimal.computer.tab.record',
  skills: 'minimal.computer.tab.skills',
}

const TAB_ICONS: Record<PanelTab, string> = {
  task: 'play_circle',
  record: 'fiber_manual_record',
  skills: 'auto_awesome_motion',
}

const noopHeight = () => {}

export function ComputerPanel({ onHeightChange, onSubmitted }: ComputerPanelProps) {
  const t = useTranslation()
  const wrapRef = useRef<HTMLDivElement>(null)

  const recStatus = useMinimalRecorderStore((s) => s.status)
  const recActive = recStatus !== 'idle'
  const computerActive = useMinimalComputerStore((s) => isComputerBusy(s.status) || s.status === 'call_user')
  const recording = recStatus === 'recording'

  const [tab, setTab] = useState<PanelTab>(() =>
    useMinimalRecorderStore.getState().status !== 'idle' ? 'record' : 'task',
  )

  useEffect(() => {
    if (recStatus === 'recording') setTab('record')
  }, [recStatus])

  useEffect(() => {
    const el = wrapRef.current
    if (!el) return
    const report = () => {
      const h = Math.round(el.getBoundingClientRect().height)
      if (h > 0) onHeightChange(h)
    }
    report()
    const ro = new ResizeObserver(report)
    ro.observe(el)
    return () => ro.disconnect()
  }, [onHeightChange])

  return (
    <div ref={wrapRef} className="flex flex-col gap-1.5">
      <div className="sticky top-0 z-10 flex max-w-full flex-wrap items-center gap-1 self-start rounded-2xl border border-white/50 bg-[var(--color-surface)]/95 p-0.5 shadow-[0_6px_24px_rgba(30,58,95,0.22)] backdrop-blur-md">
        {(Object.keys(TAB_KEYS) as PanelTab[]).map((key) => {
          const active = tab === key
          const highlight = key === 'record' && recActive
          return (
            <button
              key={key}
              type="button"
              aria-pressed={active}
              disabled={recStatus === 'recording' && key !== 'record'}
              onClick={() => setTab(key)}
              className={`inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[10.5px] font-medium transition-colors disabled:opacity-50 ${
                active
                  ? 'bg-[var(--color-brand)] text-[var(--color-on-primary)]'
                  : 'text-[var(--color-text-secondary)] hover:bg-black/[0.05] dark:hover:bg-white/[0.08]'
              }`}
            >
              <span
                className={`material-symbols-outlined text-[13px] ${
                  highlight && !active ? 'animate-pulse text-red-500' : ''
                }`}
              >
                {TAB_ICONS[key]}
              </span>
              {t(TAB_KEYS[key])}
            </button>
          )
        })}
        {(recording || computerActive) && (
          <button
            type="button"
            data-minimal-safety
            onClick={() => void (recording
              ? emitMinimalEvent(MINIMAL_EVENT_RECORDER_CONTROL, { action: 'stop' })
              : emitMinimalEvent(MINIMAL_EVENT_COMPUTER_STOP))}
            className="inline-flex min-h-8 items-center gap-1 rounded-full bg-red-600 px-2.5 text-[12px] font-semibold text-white hover:bg-red-700"
          >
            <span aria-hidden="true" className="material-symbols-outlined text-[15px]">stop</span>
            {t(recording ? 'computerUse.record.stop' : 'minimal.computer.stop')}
          </button>
        )}
      </div>

      {tab === 'task' && (
        <ComputerComposer onHeightChange={noopHeight} onSubmitted={onSubmitted} />
      )}
      {tab === 'record' && <RecorderPane />}
      {tab === 'skills' && <SkillsPane onReplayStarted={onSubmitted} />}
    </div>
  )
}
