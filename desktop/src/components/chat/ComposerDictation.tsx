import { useLayoutEffect, useRef, useState } from 'react'
import { VoiceCapture } from '../../lib/voiceCapture'
import { VoiceSession } from '../../lib/voiceSession'
import { useUIStore } from '../../stores/uiStore'

export function ComposerDictation({ insert }: { insert: (text: string) => void }) {
  const active = useRef<{ cancel: () => void; finish: () => void } | null>(null)
  const [state, setState] = useState<'idle' | 'starting' | 'recording' | 'finishing'>('idle')
  const [partial, setPartial] = useState('')
  useLayoutEffect(() => () => active.current?.cancel(), [])
  function toggle() {
    if (active.current) {
      if (state === 'recording') active.current.finish()
      else active.current.cancel()
      return
    }
    let done = false
    let received = false
    let timer: number | undefined
    const cancel = (message?: string) => {
      if (done) return
      done = true
      window.clearTimeout(timer)
      active.current = null
      mic.stop()
      session.cancel()
      setPartial('')
      setState('idle')
      if (message) useUIStore.getState().addToast({ type: 'error', message })
    }
    const session = new VoiceSession({ continuous: false, onEvent: event => {
      if (done) return
      if (event.type === 'error') cancel(event.message)
      if (event.type === 'closed') cancel(received ? undefined : '未收到转写，请检查语音服务配置和麦克风')
      if (event.type === 'partial') setPartial(event.text)
      if (event.type === 'final' && event.text.trim()) {
        received = true
        setPartial('')
        insert(event.text)
      }
    } })
    const mic = new VoiceCapture({ onFrame: frame => session.sendAudio(frame), onEnded: () => cancel('麦克风已断开') })
    const finish = () => {
      if (done) return
      window.clearTimeout(timer)
      setState('finishing')
      mic.stop()
      timer = window.setTimeout(() => cancel('语音转写超时'), 30000)
      session.finish()
    }
    active.current = { cancel, finish }
    setState('starting')
    void mic.start().then(() => {
      if (done) return
      setState('recording')
      timer = window.setTimeout(finish, 120000)
      session.open()
    }).catch(() => cancel('无法使用麦克风，请检查设备和录音权限'))
  }
  const label = state === 'idle' ? '语音输入（音频将发往已配置的语音服务）' : state === 'recording' ? '结束录音并转写' : '取消语音输入'
  return <>
    {state !== 'idle' && <span className="absolute bottom-full left-2 right-2 mb-1 truncate rounded-lg bg-[var(--color-surface-container-high)] p-2 text-xs" role="status">{partial || (state === 'starting' ? '正在打开麦克风…' : state === 'finishing' ? '正在转写…' : '正在录音，点击麦克风结束')}</span>}
    <button type="button" aria-label={label} title={label} aria-pressed={state !== 'idle'} onClick={toggle}
      className="material-symbols-outlined h-8 w-8 rounded-full text-[18px] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)] aria-pressed:text-[var(--color-error)]">
      {state === 'idle' ? 'mic' : state === 'recording' ? 'stop_circle' : 'close'}
    </button>
  </>
}
