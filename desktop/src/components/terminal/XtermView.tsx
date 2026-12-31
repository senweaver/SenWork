// SPDX-License-Identifier: MIT

import { useCallback, useEffect, useImperativeHandle, useRef, type Ref } from 'react'
import type {
  ILink,
  ILinkProvider,
  ITheme,
  Terminal as XTermTerminal,
} from '@xterm/xterm'
import type { FitAddon as XTermFitAddon } from '@xterm/addon-fit'

import { terminalApi } from '../../api/terminal'
import { t } from '../../i18n'
import { getActiveTabWorkDir } from '../../lib/activeWorkDir'
import { findFileReferences, openExternalUrl, openFileReference } from '../../lib/fileLinks'
import {
  readMirrorBuffer,
  registerMirrorWriter,
  sessionIdFromMirrorTabId,
  useTerminalPanelStore,
} from '../../stores/terminalPanelStore'

export type XtermViewHandle = {
  focus: () => void
  fit: () => void
  clear: () => void
  appendChunk: (text: string) => void
}

export type XtermViewProps = {
  tabId: string
  mode: 'pty' | 'agent-mirror'
  active: boolean
  initialCwd?: string
  onSpawned?: (info: { sessionId: number; shell: string; cwd: string }) => void
  onExited?: (info: { code: number }) => void
  onError?: (message: string) => void
  forwardRef?: Ref<XtermViewHandle>
}

const FONT_WAIT_TIMEOUT_MS = 1500
const LINK_SCAN_MAX_LINES = 24
const TERMINAL_URL_RE = /https?:\/\/[^\s<>"'`\u3000-\u303F\uFF00-\uFFEF]+/g
const URL_TRAILING_PUNCTUATION = '.,;:!?*_~'
const URL_CLOSERS: Record<string, string> = { ')': '(', ']': '[', '}': '{' }
const DEFAULT_MONO_STACK = "'JetBrains Mono', 'SFMono-Regular', Consolas, 'Liberation Mono', monospace"

function cssValue(styles: CSSStyleDeclaration, name: string, fallback: string): string {
  const value = styles.getPropertyValue(name).trim()
  return value || fallback
}

function readTerminalTheme(): ITheme {
  if (typeof document === 'undefined') return {}
  const s = getComputedStyle(document.documentElement)
  const background = cssValue(s, '--color-terminal-bg', '#121212')
  const foreground = cssValue(s, '--color-terminal-fg', '#d7d2d0')
  return {
    background,
    foreground,
    cursor: cssValue(s, '--color-terminal-cursor', '#ffb59f'),
    cursorAccent: background,
    selectionBackground: cssValue(s, '--color-terminal-selection', 'rgba(255, 181, 159, 0.3)'),
    black: cssValue(s, '--color-terminal-ansi-black', '#1f1f1f'),
    red: cssValue(s, '--color-terminal-danger', '#ff6d67'),
    green: cssValue(s, '--color-terminal-accent', '#7ef18a'),
    yellow: cssValue(s, '--color-terminal-warning', '#f8c55f'),
    blue: cssValue(s, '--color-terminal-ansi-blue', '#77a8ff'),
    magenta: cssValue(s, '--color-terminal-ansi-magenta', '#d699ff'),
    cyan: cssValue(s, '--color-terminal-ansi-cyan', '#61d6d6'),
    white: foreground,
    brightBlack: cssValue(s, '--color-terminal-muted', '#8f8683'),
    brightRed: cssValue(s, '--color-terminal-ansi-bright-red', '#ff8a85'),
    brightGreen: cssValue(s, '--color-terminal-ansi-bright-green', '#9ff7a7'),
    brightYellow: cssValue(s, '--color-terminal-ansi-bright-yellow', '#ffdd7a'),
    brightBlue: cssValue(s, '--color-terminal-ansi-bright-blue', '#a6c5ff'),
    brightMagenta: cssValue(s, '--color-terminal-ansi-bright-magenta', '#e3b8ff'),
    brightCyan: cssValue(s, '--color-terminal-ansi-bright-cyan', '#8ceeee'),
    brightWhite: cssValue(s, '--color-terminal-ansi-bright-white', '#ffffff'),
  }
}

function resolveFontFamily(): string {
  if (typeof document === 'undefined') return DEFAULT_MONO_STACK
  const mono = getComputedStyle(document.documentElement).getPropertyValue('--font-mono').trim()
  if (!mono) return DEFAULT_MONO_STACK
  const head = mono.replace(/,?\s*monospace\s*$/i, '').trim()
  return head ? `${head}, 'SFMono-Regular', Consolas, 'Liberation Mono', monospace` : DEFAULT_MONO_STACK
}

function primaryFontFace(family: string): string {
  return family.split(',')[0]?.trim() || 'monospace'
}

async function waitForTerminalFont(family: string): Promise<void> {
  if (typeof document === 'undefined' || !document.fonts) return
  const timeout = new Promise<void>((resolve) => window.setTimeout(resolve, FONT_WAIT_TIMEOUT_MS))
  const loading = Promise.all([
    document.fonts.load(`12px ${primaryFontFace(family)}`).catch(() => []),
    document.fonts.ready.catch(() => undefined),
  ]).then(() => undefined)
  await Promise.race([loading, timeout])
}

function trimUrl(url: string): string {
  let end = url.length
  while (end > 0) {
    const ch = url[end - 1]!
    if (URL_TRAILING_PUNCTUATION.includes(ch)) {
      end--
      continue
    }
    const opener = URL_CLOSERS[ch]
    if (opener) {
      const slice = url.slice(0, end)
      let opens = 0
      let closes = 0
      for (const c of slice) {
        if (c === opener) opens++
        else if (c === ch) closes++
      }
      if (opens < closes) {
        end--
        continue
      }
    }
    break
  }
  return url.slice(0, end)
}

function isAbsolutePath(path: string): boolean {
  return /^[A-Za-z]:[\\/]/.test(path) || path.startsWith('/') || path.startsWith('\\\\')
}

function resolveAgainst(base: string, relative: string): string {
  const useBackslash = base.includes('\\') && !base.includes('/')
  const baseParts = base.replace(/\\/g, '/').replace(/\/+$/, '').split('/')
  const prefix = baseParts.length > 0 && baseParts[0] === '' ? '/' : ''
  const stack = baseParts.filter(Boolean)
  for (const part of relative.replace(/\\/g, '/').split('/')) {
    if (!part || part === '.') continue
    if (part === '..') {
      if (stack.length > 1) stack.pop()
      continue
    }
    stack.push(part)
  }
  const joined = `${prefix}${stack.join('/')}`
  return useBackslash ? joined.replace(/\//g, '\\') : joined
}

type CellPosition = { x: number; y: number; width: number }

function createLinkProvider(
  terminal: XTermTerminal,
  getCwd: () => string | undefined,
): ILinkProvider {
  return {
    provideLinks(bufferLineNumber, callback) {
      const buffer = terminal.buffer.active
      let startY = bufferLineNumber - 1
      while (startY > 0 && buffer.getLine(startY)?.isWrapped) startY--
      const positions: CellPosition[] = []
      let text = ''
      const cols = terminal.cols
      for (let y = startY, count = 0; count < LINK_SCAN_MAX_LINES; y++, count++) {
        const line = buffer.getLine(y)
        if (!line) break
        if (count > 0 && !line.isWrapped) break
        for (let x = 0; x < cols; x++) {
          const cell = line.getCell(x)
          if (!cell) break
          const width = cell.getWidth()
          if (width === 0) continue
          const chars = cell.getChars() || ' '
          for (let k = 0; k < chars.length; k++) positions.push({ x: x + 1, y: y + 1, width })
          text += chars
        }
      }
      if (!text.trim()) {
        callback(undefined)
        return
      }

      const links: ILink[] = []
      const taken: Array<[number, number]> = []
      const pushLink = (start: number, end: number, label: string, open: () => void) => {
        const first = positions[start]
        const last = positions[end - 1]
        if (!first || !last) return
        if (bufferLineNumber < first.y || bufferLineNumber > last.y) return
        links.push({
          range: {
            start: { x: first.x, y: first.y },
            end: { x: last.x + last.width - 1, y: last.y },
          },
          text: label,
          decorations: { pointerCursor: true, underline: true },
          activate: (event) => {
            event.preventDefault()
            open()
          },
        })
      }

      const urlRe = new RegExp(TERMINAL_URL_RE.source, 'g')
      let match: RegExpExecArray | null
      while ((match = urlRe.exec(text)) !== null) {
        const url = trimUrl(match[0])
        if (url.length <= 'https://'.length) continue
        const start = match.index
        const end = start + url.length
        taken.push([start, end])
        pushLink(start, end, url, () => {
          void openExternalUrl(url)
        })
      }

      for (const found of findFileReferences(text)) {
        if (taken.some(([s, e]) => found.start < e && found.end > s)) continue
        pushLink(found.start, found.end, found.text, () => {
          const cwd = getCwd()
          const ref = found.ref
          const path =
            cwd && !isAbsolutePath(ref.path) ? resolveAgainst(cwd, ref.path) : ref.path
          void openFileReference({ ...ref, path }, getActiveTabWorkDir())
        })
      }

      callback(links.length > 0 ? links : undefined)
    },
  }
}

export function XtermView(props: XtermViewProps) {
  const {
    tabId,
    mode,
    active,
    initialCwd,
    onSpawned,
    onExited,
    onError,
    forwardRef,
  } = props

  const hostRef = useRef<HTMLDivElement | null>(null)
  const terminalRef = useRef<XTermTerminal | null>(null)
  const fitRef = useRef<XTermFitAddon | null>(null)
  const sessionIdRef = useRef<number | null>(null)
  const unlistenRef = useRef<Array<() => void>>([])
  const disposedRef = useRef(false)
  const spawnedCwdRef = useRef<string | undefined>(undefined)
  
  const onSpawnedRef = useRef(onSpawned)
  const onExitedRef = useRef(onExited)
  const onErrorRef = useRef(onError)
  useEffect(() => {
    onSpawnedRef.current = onSpawned
    onExitedRef.current = onExited
    onErrorRef.current = onError
  })

  const initialCwdRef = useRef(initialCwd)

  const fitRafRef = useRef<number | null>(null)
  const fit = useCallback(() => {
    if (fitRafRef.current !== null) return
    const schedule = (cb: () => void): number => {
      if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
        return window.requestAnimationFrame(cb)
      }
      return setTimeout(cb, 16) as unknown as number
    }
    fitRafRef.current = schedule(() => {
      fitRafRef.current = null
      if (typeof document !== 'undefined' && document.hidden) return
      const host = hostRef.current
      if (host) {
        const rect = host.getBoundingClientRect()
        if (rect.width <= 0 || rect.height <= 0) return
      }
      const terminal = terminalRef.current
      const fitAddon = fitRef.current
      if (!terminal || !fitAddon) return
      try {
        fitAddon.fit()
      } catch {
        return
      }
      if (mode === 'pty') {
        const sid = sessionIdRef.current
        if (sid != null) {
          void terminalApi.resize(sid, terminal.cols, terminal.rows).catch(() => {})
        }
      }
    })
  }, [mode])

  useEffect(() => {
    return () => {
      if (fitRafRef.current !== null) {
        if (typeof window !== 'undefined' && typeof window.cancelAnimationFrame === 'function') {
          window.cancelAnimationFrame(fitRafRef.current)
        }
        clearTimeout(fitRafRef.current as unknown as ReturnType<typeof setTimeout>)
        fitRafRef.current = null
      }
    }
  }, [])

  useImperativeHandle(
    forwardRef,
    () =>
      ({
        focus: () => terminalRef.current?.focus(),
        fit,
        clear: () => terminalRef.current?.clear(),
        appendChunk: (text: string) => terminalRef.current?.write(text),
      }) satisfies XtermViewHandle,
    [fit],
  )

  useEffect(() => {
    if (!active) return
    fit()
    if (mode === 'pty') {
      terminalRef.current?.focus()
    }
  }, [active, fit, mode])

  useEffect(() => {
    let observer: ResizeObserver | null = null
    let themeObserver: MutationObserver | null = null
    let fontToggle = false
    let cancelled = false
    disposedRef.current = false

    const refreshFont = () => {
      const terminal = terminalRef.current
      if (!terminal) return
      const family = resolveFontFamily()
      fontToggle = !fontToggle
      terminal.options.fontFamily = fontToggle ? `${family} ` : family
      fit()
    }

    let appliedThemeName: string | null = null

    const applyTheme = () => {
      const terminal = terminalRef.current
      if (!terminal) return
      const themeName = document.documentElement.getAttribute('data-theme')
      if (themeName === appliedThemeName) return
      appliedThemeName = themeName
      terminal.options.theme = readTerminalTheme()
    }

    const boot = async () => {
      const host = hostRef.current
      if (!host) return

      const fontFamily = resolveFontFamily()
      const [{ Terminal }, { FitAddon }] = await Promise.all([
        import('@xterm/xterm'),
        import('@xterm/addon-fit'),
        waitForTerminalFont(fontFamily),
      ])

      if (cancelled) return

      appliedThemeName = document.documentElement.getAttribute('data-theme')
      const terminal = new Terminal({
        cursorBlink: mode === 'pty',
        disableStdin: mode === 'agent-mirror',
        convertEol: false,
        fontFamily,
        fontSize: 12,
        lineHeight: 1.25,
        scrollback: 4000,
        theme: readTerminalTheme(),
      })
      const fitAddon = new FitAddon()
      terminal.loadAddon(fitAddon)
      terminal.open(host)
      terminalRef.current = terminal
      fitRef.current = fitAddon
      try {
        fitAddon.fit()
      } catch {
      }

      const linkDisposable = terminal.registerLinkProvider(
        createLinkProvider(terminal, () => {
          const tab = useTerminalPanelStore.getState().tabs.find((entry) => entry.id === tabId)
          return tab?.cwd || spawnedCwdRef.current || initialCwdRef.current
        }),
      )
      unlistenRef.current.push(() => linkDisposable.dispose())

      observer = new ResizeObserver(() => fit())
      observer.observe(host)

      if (typeof MutationObserver !== 'undefined') {
        themeObserver = new MutationObserver(applyTheme)
        themeObserver.observe(document.documentElement, {
          attributes: true,
          attributeFilter: ['data-theme'],
        })
      }

      if (typeof document !== 'undefined' && document.fonts) {
        document.fonts.addEventListener('loadingdone', refreshFont)
        unlistenRef.current.push(() => document.fonts.removeEventListener('loadingdone', refreshFont))
      }

      if (mode === 'pty') {
        if (!terminalApi.isAvailable()) {
          terminal.writeln(`\x1b[31m${t('terminal.runtimeUnavailable')}\x1b[0m`)
          onErrorRef.current?.('terminal runtime unavailable')
          return
        }

        const PENDING_RING_MAX = 512
        const pendingPayloads: Array<{ session_id: number; data: string }> = []

        const outputUnlisten = await terminalApi.onOutput((payload) => {
          const sid = sessionIdRef.current
          if (sid != null) {
            if (payload.session_id === sid) terminal.write(payload.data)
            return
          }
          pendingPayloads.push(payload)
          if (pendingPayloads.length > PENDING_RING_MAX) pendingPayloads.shift()
        })
        if (cancelled) {
          try {
            outputUnlisten()
          } catch {
            return
          }
          return
        }
        const exitUnlisten = await terminalApi.onExit((payload) => {
          if (payload.session_id !== sessionIdRef.current) return
          terminal.writeln(`\r\n${t('terminal.processExited', { code: payload.code })}`)
          sessionIdRef.current = null
          onExitedRef.current?.({ code: payload.code })
        })
        if (cancelled) {
          try {
            outputUnlisten()
            exitUnlisten()
          } catch {
            return
          }
          return
        }
        unlistenRef.current.push(outputUnlisten, exitUnlisten)

        terminal.onData((data) => {
          const sid = sessionIdRef.current
          if (sid != null) {
            useTerminalPanelStore.getState().markTabInteracted(tabId)
            void terminalApi.write(sid, data).catch((err) => {
              const msg = err instanceof Error ? err.message : String(err)
              onErrorRef.current?.(msg)
            })
          }
        })

        try {
          const result = await terminalApi.spawn({
            cols: terminal.cols,
            rows: terminal.rows,
            cwd: initialCwdRef.current,
          })
          if (cancelled) {
            await terminalApi.kill(result.session_id).catch(() => {})
            return
          }
          sessionIdRef.current = result.session_id
          spawnedCwdRef.current = result.cwd

          while (pendingPayloads.length > 0) {
            const next = pendingPayloads.shift()
            if (next && next.session_id === result.session_id) {
              terminal.write(next.data)
            }
          }

          onSpawnedRef.current?.({
            sessionId: result.session_id,
            shell: result.shell,
            cwd: result.cwd,
          })
          fit()
        } catch (err) {
          const msg = err instanceof Error ? err.message : String(err)
          terminal.writeln(`\x1b[31m${t('terminal.spawnFailed', { message: msg })}\x1b[0m`)
          onErrorRef.current?.(msg)
          outputUnlisten()
          exitUnlisten()
          unlistenRef.current = unlistenRef.current.filter(
            (fn) => fn !== outputUnlisten && fn !== exitUnlisten,
          )
        }
      } else {
        const mirrorSessionId = sessionIdFromMirrorTabId(tabId)
        for (const chunk of readMirrorBuffer(mirrorSessionId)) terminal.write(chunk)
        const unsubscribe = registerMirrorWriter((chunk) => {
          terminal.write(chunk)
        }, mirrorSessionId)
        unlistenRef.current.push(unsubscribe)
        fit()
      }
    }

    void boot()

    return () => {
      cancelled = true
      disposedRef.current = true
      observer?.disconnect()
      observer = null
      themeObserver?.disconnect()
      themeObserver = null
      const sid = sessionIdRef.current
      if (mode === 'pty' && sid != null) {
        void terminalApi.kill(sid).catch(() => {})
      }
      sessionIdRef.current = null
      unlistenRef.current.forEach((u) => {
        try {
          u()
        } catch {
          return
        }
      })
      unlistenRef.current = []
      terminalRef.current?.dispose()
      terminalRef.current = null
      fitRef.current = null
    }  
  }, [tabId, mode, fit])

  return (
    <div
      ref={hostRef}
      data-testid={`xterm-host-${tabId}`}
      className="h-full w-full overflow-hidden bg-[var(--color-terminal-bg)] p-2"
    />
  )
}
