// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from 'react'
import { isCredentialGroup } from '../../api/credentials'
import { useCredentialsStore } from '../../stores/credentialsStore'
import {
  credChipLabel,
  hasRefTokens,
  makeCredToken,
  makeRefToken,
  makeSkillToken,
  parseRefSegments,
  refIconName,
  refKind,
} from './composerRefs'

export type RichComposerHandle = {
  focus: () => void
  getValue: () => string
  getCaret: () => number
  setValue: (value: string, caret?: number) => void
  clear: () => void
  insertRef: (rangeStart: number, rangeEnd: number, name: string, relPath: string) => void
  insertRefAtLastCaret: (name: string, relPath: string) => void
  replaceRange: (rangeStart: number, rangeEnd: number, text: string) => void
  insertReferenceTrigger: () => void
  removeToken: (token: string) => void
  insertText: (text: string) => void
  insertLineBreak: () => void
  setSkillTag: (name: string, goal?: string) => void
  selectRange: (start: number, end: number) => void
}

type Props = {
  className?: string
  placeholder?: string
placeholderClassName?: string
  disabled?: boolean
  ariaLabel?: string
  dataRole?: string
  initialValue?: string
  onChange: (value: string, caret: number) => void
  onKeyDown?: (event: React.KeyboardEvent) => void
  onPaste?: (event: React.ClipboardEvent) => void
  onCompositionStart?: () => void
  onCompositionEnd?: () => void
  onBlur?: () => void
}

const CHIP_CLASS_BASE =
  'sen-ref-chip group/chip mx-0.5 inline-flex select-none items-center gap-1 rounded-md pl-1.5 pr-1 align-middle text-[var(--color-text-secondary)]'

const SENTINEL_ATTR = 'data-composer-sentinel'

function chipBgClass(relPath: string): string {
  const kind = refKind(relPath)
  return kind === 'session' || kind === 'expert'
    ? 'bg-[var(--color-ref-chip-session-bg)]'
    : 'bg-[var(--color-surface-container-high)]'
}

function isChip(node: Node): node is HTMLElement {
  if (node.nodeType !== Node.ELEMENT_NODE) return false
  const el = node as HTMLElement
  return el.dataset.refToken != null || el.dataset.credToken != null || el.dataset.skillToken != null
}

function chipToken(el: HTMLElement): string {
  return el.dataset.refToken ?? el.dataset.credToken ?? el.dataset.skillToken ?? ''
}

function isBr(node: Node | null): node is HTMLBRElement {
  return !!node && node.nodeName === 'BR'
}

function isBlockElement(node: Node): boolean {
  if (node.nodeType !== Node.ELEMENT_NODE) return false
  const tag = node.nodeName
  return tag === 'DIV' || tag === 'P' || tag === 'LI' || tag === 'PRE' || tag === 'BLOCKQUOTE'
}

function trailingIndex(root: HTMLElement): number {
  const count = root.childNodes.length
  return isBr(root.lastChild) ? count - 1 : count
}

function serializeLoose(node: Node, state: { out: string; pendingBreak: boolean }): void {
  const ensureBreak = () => {
    if (state.pendingBreak) {
      state.out += '\n'
      state.pendingBreak = false
    }
  }
  if (node.nodeType === Node.TEXT_NODE) {
    const text = node.textContent ?? ''
    if (!text) return
    ensureBreak()
    state.out += text
    return
  }
  if (node.nodeType !== Node.ELEMENT_NODE) return
  if ((node as HTMLElement).hasAttribute(SENTINEL_ATTR)) return
  if (isChip(node)) {
    ensureBreak()
    state.out += chipToken(node)
    return
  }
  const el = node as HTMLElement
  if (isBr(el)) {
    const parent = el.parentNode
    if (parent && isBlockElement(parent) && el === parent.lastChild) return
    ensureBreak()
    state.out += '\n'
    return
  }
  if (isBlockElement(el)) {
    if (state.out.length > 0 && !state.out.endsWith('\n')) state.out += '\n'
    state.pendingBreak = false
    el.childNodes.forEach((child) => serializeLoose(child, state))
    state.pendingBreak = true
    return
  }
  el.childNodes.forEach((child) => serializeLoose(child, state))
}

function nodeLength(node: Node): number {
  if (node.nodeType === Node.TEXT_NODE) return (node.textContent ?? '').length
  if (isChip(node)) return chipToken(node).length
  if (node.nodeType === Node.ELEMENT_NODE && (node as HTMLElement).dataset.skillToken) return (node as HTMLElement).dataset.skillToken!.length
  if (isBr(node)) return (node as HTMLElement).hasAttribute(SENTINEL_ATTR) ? 0 : 1
  const state = { out: '', pendingBreak: false }
  serializeLoose(node, state)
  return state.out.length
}

function serializeRoot(root: HTMLElement): string {
  const end = trailingIndex(root)
  const state = { out: '', pendingBreak: false }
  for (let i = 0; i < end; i++) {
    const child = root.childNodes[i]
    if (child) serializeLoose(child, state)
  }
  return state.out
}

function hasForeignNodes(root: HTMLElement): boolean {
  for (const child of Array.from(root.childNodes)) {
    if (child.nodeType === Node.TEXT_NODE) continue
    if (isChip(child)) continue
    if (isBr(child) && !child.hasChildNodes()) continue
    return true
  }
  return false
}

function offsetOf(root: HTMLElement, container: Node, offset: number): number {
  if (container === root) {
    const end = Math.min(offset, trailingIndex(root))
    let total = 0
    for (let i = 0; i < end; i++) {
      const child = root.childNodes[i]
      if (child) total += nodeLength(child)
    }
    return total
  }
  if (!root.contains(container)) return serializeRoot(root).length
  let top: Node = container
  while (top.parentNode && top.parentNode !== root) top = top.parentNode
  let total = 0
  const end = trailingIndex(root)
  for (let i = 0; i < end; i++) {
    const child = root.childNodes[i]
    if (!child || child === top) break
    total += nodeLength(child)
  }
  if (top.nodeType === Node.TEXT_NODE) {
    return total + (container === top ? Math.min(offset, (top.textContent ?? '').length) : 0)
  }
  if (isChip(top)) return total + (offset > 0 ? nodeLength(top) : 0)
  return total
}

function readCaret(root: HTMLElement): number {
  const selection = window.getSelection()
  if (!selection || selection.rangeCount === 0) return serializeRoot(root).length
  const range = selection.getRangeAt(0)
  return offsetOf(root, range.startContainer, range.startOffset)
}

function readSelection(root: HTMLElement): { start: number; end: number } | null {
  const selection = window.getSelection()
  if (!selection || selection.rangeCount === 0) return null
  const range = selection.getRangeAt(0)
  if (!root.contains(range.startContainer) && range.startContainer !== root) return null
  const start = offsetOf(root, range.startContainer, range.startOffset)
  const end = offsetOf(root, range.endContainer, range.endOffset)
  return start <= end ? { start, end } : { start: end, end: start }
}

function locate(root: HTMLElement, target: number): { node: Node; offset: number } {
  let remaining = Math.max(0, target)
  const end = trailingIndex(root)
  for (let i = 0; i < end; i++) {
    const node = root.childNodes[i]
    if (!node) break
    const len = nodeLength(node)
    if (node.nodeType === Node.TEXT_NODE) {
      if (remaining <= len) return { node, offset: remaining }
    } else {
      if (remaining === 0) return { node: root, offset: i }
      if (remaining <= len) return { node: root, offset: i + 1 }
    }
    remaining -= len
  }
  return { node: root, offset: end }
}

function selectRange(root: HTMLElement, start: number, end: number): void {
  const selection = window.getSelection()
  if (!selection) return
  const range = document.createRange()
  const from = locate(root, start)
  range.setStart(from.node, from.offset)
  if (end > start) {
    const to = locate(root, end)
    range.setEnd(to.node, to.offset)
  } else {
    range.collapse(true)
  }
  selection.removeAllRanges()
  selection.addRange(range)
}

function placeCaret(root: HTMLElement, target: number): void {
  selectRange(root, target, target)
}

function createSentinel(): HTMLBRElement {
  const br = document.createElement('br')
  br.setAttribute(SENTINEL_ATTR, '')
  return br
}

function ensureSentinel(root: HTMLElement): void {
  for (const stray of Array.from(root.querySelectorAll(`:scope > br[${SENTINEL_ATTR}]`))) {
    if (stray !== root.lastChild) stray.remove()
  }
  const last = root.lastChild
  if (isBr(last)) {
    if (last.hasAttribute(SENTINEL_ATTR)) return
    if (root.childNodes.length === 1) {
      last.setAttribute(SENTINEL_ATTR, '')
      return
    }
  }
  root.appendChild(createSentinel())
}

function makeChipElement(name: string, relPath: string): HTMLElement {
  const span = document.createElement('span')
  span.contentEditable = 'false'
  span.dataset.refToken = makeRefToken(name, relPath)
  span.dataset.relpath = relPath
  span.dataset.refKind = refKind(relPath)
  span.className = `${CHIP_CLASS_BASE} ${chipBgClass(relPath)}`
  span.title = relPath

  const icon = document.createElement('span')
  icon.className = 'material-symbols-outlined text-[13px] leading-none'
  icon.textContent = refIconName(relPath)
  span.appendChild(icon)

  const label = document.createElement('span')
  label.className = 'text-[11px] font-medium text-[var(--color-text-primary)]'
  label.textContent = name || relPath
  span.appendChild(label)

  const remove = document.createElement('span')
  remove.dataset.refRemove = 'true'
  remove.className =
    'material-symbols-outlined ml-0.5 cursor-pointer rounded text-[13px] leading-none text-[var(--color-text-tertiary)] opacity-0 transition-opacity pointer-events-none hover:text-[var(--color-text-primary)] group-hover/chip:opacity-100 group-hover/chip:pointer-events-auto'
  remove.textContent = 'close'
  span.appendChild(remove)

  return span
}

function makeSkillChipElement(name: string): HTMLElement {
  const token = makeSkillToken(name)
  const span = document.createElement('span')
  span.contentEditable = 'false'
  span.dataset.skillToken = token
  span.className = `${CHIP_CLASS_BASE} bg-[var(--color-primary-fixed)]`
  span.title = `/${name}`
  const icon = document.createElement('span')
  icon.className = 'material-symbols-outlined text-[13px] leading-none'
  icon.textContent = 'auto_awesome'
  span.appendChild(icon)
  const label = document.createElement('span')
  label.className = 'text-[11px] font-semibold text-[var(--color-brand)]'
  label.textContent = name
  span.appendChild(label)
  return span
}

function makeCredChipElement(name: string, field?: string): HTMLElement {
  const span = document.createElement('span')
  span.contentEditable = 'false'
  span.dataset.credToken = makeCredToken(name, field)
  span.className = `${CHIP_CLASS_BASE} bg-[var(--color-ref-chip-cred-bg)]`

  const meta = useCredentialsStore.getState().credentials.find((c) => c.name === name)
  const group = !field && meta != null && isCredentialGroup(meta)
  const fieldCount = meta?.fields?.length ?? 0
  span.title = group
    ? fieldCount > 0
      ? `${name} (${fieldCount})`
      : name
    : credChipLabel(name, field)

  const icon = document.createElement('span')
  icon.className = 'material-symbols-outlined text-[13px] leading-none'
  icon.textContent = group ? 'vpn_key' : 'key'
  span.appendChild(icon)

  const label = document.createElement('span')
  label.className = 'text-[11px] font-medium text-[var(--color-text-primary)]'
  label.textContent = credChipLabel(name, field)
  span.appendChild(label)

  const remove = document.createElement('span')
  remove.dataset.refRemove = 'true'
  remove.className =
    'material-symbols-outlined ml-0.5 cursor-pointer rounded text-[13px] leading-none text-[var(--color-text-tertiary)] opacity-0 transition-opacity pointer-events-none hover:text-[var(--color-text-primary)] group-hover/chip:opacity-100 group-hover/chip:pointer-events-auto'
  remove.textContent = 'close'
  span.appendChild(remove)

  return span
}

function buildNodes(value: string): Node[] {
  const nodes: Node[] = []
  for (const segment of parseRefSegments(value)) {
    if (segment.type === 'text') {
      if (segment.text) nodes.push(document.createTextNode(segment.text))
    } else if (segment.type === 'cred') {
      nodes.push(makeCredChipElement(segment.name, segment.field))
    } else if (segment.type === 'skill') {
      nodes.push(makeSkillChipElement(segment.name))
      if (segment.goal) nodes.push(document.createTextNode(` ${segment.goal}`))
    } else {
      nodes.push(makeChipElement(segment.name, segment.relPath))
    }
  }
  return nodes
}

function renderInto(root: HTMLElement, value: string): void {
  root.textContent = ''
  for (const node of buildNodes(value)) root.appendChild(node)
  root.appendChild(createSentinel())
}

function escapeHtml(text: string): string {
  return text.replace(/[&<>"]/g, (ch) =>
    ch === '&' ? '&amp;' : ch === '<' ? '&lt;' : ch === '>' ? '&gt;' : '&quot;',
  )
}

function toInsertableHtml(value: string): string {
  let html = ''
  for (const node of buildNodes(value)) {
    if (node.nodeType === Node.TEXT_NODE) {
      html += escapeHtml(node.textContent ?? '')
    } else {
      html += (node as HTMLElement).outerHTML
    }
  }
  return html
}

function exec(command: 'insertText' | 'insertHTML' | 'insertLineBreak' | 'delete', value?: string): boolean {
  try {
    return document.execCommand(command, false, value)
  } catch {
    return false
  }
}

function isBlankValue(value: string): boolean {
  if (hasRefTokens(value)) return false
  return value.replace(/[\s\u00A0]+/g, '').length === 0
}

export const RichComposer = forwardRef<RichComposerHandle, Props>(function RichComposer(
  {
    className,
    placeholder,
    placeholderClassName,
    disabled,
    ariaLabel,
    dataRole,
    initialValue,
    onChange,
    onKeyDown,
    onPaste,
    onCompositionStart,
    onCompositionEnd,
    onBlur,
  },
  ref,
) {
  const editorRef = useRef<HTMLDivElement>(null)
  const onChangeRef = useRef(onChange)
  onChangeRef.current = onChange
  const initialValueRef = useRef(initialValue ?? '')
  const lastCaretRef = useRef(-1)
  const pendingCaretRef = useRef<number | null>(null)
  const composingRef = useRef(false)
  const [isEmpty, setIsEmpty] = useState(!initialValue)

  const notify = useCallback((root: HTMLElement, caretOverride?: number) => {
    const value = serializeRoot(root)
    const caret = caretOverride ?? readCaret(root)
    lastCaretRef.current = caret
    setIsEmpty(isBlankValue(value))
    onChangeRef.current(value, caret)
  }, [])

  const normalize = useCallback((root: HTMLElement) => {
    if (composingRef.current) return
    if (hasForeignNodes(root)) {
      const caret = readCaret(root)
      const value = serializeRoot(root)
      renderInto(root, value)
      if (document.activeElement === root) placeCaret(root, caret)
      return
    }
    ensureSentinel(root)
  }, [])

  const emit = useCallback(() => {
    const root = editorRef.current
    if (!root) return
    normalize(root)
    notify(root)
  }, [normalize, notify])

  const syncCaret = useCallback(() => {
    const root = editorRef.current
    if (!root) return
    lastCaretRef.current = readCaret(root)
  }, [])

  const insertContent = useCallback(
    (root: HTMLElement, raw: string) => {
      const text = raw.replace(/\r\n?/g, '\n')
      if (!text) return
      const needsHtml = text.includes('\n') || hasRefTokens(text)
      const ok = needsHtml ? exec('insertHTML', toInsertableHtml(text)) : exec('insertText', text)
      if (ok) return
      const selection = window.getSelection()
      const range =
        selection && selection.rangeCount > 0 && root.contains(selection.getRangeAt(0).startContainer)
          ? selection.getRangeAt(0)
          : null
      const startOffset = range ? offsetOf(root, range.startContainer, range.startOffset) : serializeRoot(root).length
      const endOffset = range ? offsetOf(root, range.endContainer, range.endOffset) : startOffset
      const current = serializeRoot(root)
      const nextValue = current.slice(0, startOffset) + text + current.slice(endOffset)
      renderInto(root, nextValue)
      placeCaret(root, startOffset + text.length)
      notify(root, startOffset + text.length)
    },
    [notify],
  )

  const focusAndSelect = useCallback((root: HTMLElement, start: number, end: number) => {
    pendingCaretRef.current = null
    if (document.activeElement !== root) root.focus({ preventScroll: true })
    selectRange(root, start, end)
  }, [])

  const replaceRangeWith = useCallback(
    (rangeStart: number, rangeEnd: number, text: string) => {
      const root = editorRef.current
      if (!root) return
      const length = serializeRoot(root).length
      const start = Math.max(0, Math.min(rangeStart, length))
      const end = Math.max(start, Math.min(rangeEnd, length))
      focusAndSelect(root, start, end)
      if (text) {
        insertContent(root, text)
        return
      }
      if (end > start && !exec('delete')) {
        const current = serializeRoot(root)
        renderInto(root, current.slice(0, start) + current.slice(end))
        placeCaret(root, start)
        notify(root, start)
      }
    },
    [focusAndSelect, insertContent, notify],
  )

  const handleMouseDown = useCallback((event: React.MouseEvent) => {
    const target = event.target as HTMLElement
    const removeBtn = target.closest('[data-ref-remove]')
    if (!removeBtn) return
    const chip = removeBtn.closest('[data-ref-token],[data-cred-token]') as HTMLElement | null
    const root = editorRef.current
    if (!chip || !root || chip.parentNode !== root) return
    event.preventDefault()
    const index = Array.from(root.childNodes).indexOf(chip)
    const start = offsetOf(root, root, index)
    let end = start + nodeLength(chip)
    const next = chip.nextSibling
    if (next && next.nodeType === Node.TEXT_NODE && /^[ \u00A0]/.test(next.textContent ?? '')) {
      end += 1
    }
    replaceRangeWith(start, end, '')
  }, [replaceRangeWith])

  const applyValue = useCallback(
    (value: string, caret?: number) => {
      const root = editorRef.current
      if (!root) return
      renderInto(root, value)
      const target = caret == null ? value.length : caret
      if (document.activeElement === root) {
        pendingCaretRef.current = null
        placeCaret(root, target)
      } else {
        pendingCaretRef.current = target
      }
      lastCaretRef.current = target
      setIsEmpty(isBlankValue(value))
      onChangeRef.current(value, target)
    },
    [],
  )

  const writeClipboard = useCallback((event: React.ClipboardEvent, cut: boolean) => {
    const root = editorRef.current
    if (!root) return
    const range = readSelection(root)
    if (!range || range.end <= range.start) return
    const text = serializeRoot(root).slice(range.start, range.end)
    event.preventDefault()
    event.clipboardData.setData('text/plain', text)
    if (cut) replaceRangeWith(range.start, range.end, '')
  }, [replaceRangeWith])

  useImperativeHandle(
    ref,
    () => ({
      focus: () => {
        const root = editorRef.current
        if (!root) return
        const pending = pendingCaretRef.current
        pendingCaretRef.current = null
        root.focus({ preventScroll: true })
        if (pending !== null) placeCaret(root, Math.min(pending, serializeRoot(root).length))
      },
      getValue: () => (editorRef.current ? serializeRoot(editorRef.current) : ''),
      getCaret: () => (editorRef.current ? readCaret(editorRef.current) : 0),
      setValue: (value, caret) => applyValue(value, caret),
      clear: () => applyValue('', 0),
      insertRef: (rangeStart, rangeEnd, name, relPath) => {
        replaceRangeWith(rangeStart, rangeEnd, `${makeRefToken(name, relPath)} `)
      },
      insertRefAtLastCaret: (name, relPath) => {
        const root = editorRef.current
        if (!root) return
        const current = serializeRoot(root)
        const at =
          lastCaretRef.current < 0
            ? current.length
            : Math.min(Math.max(lastCaretRef.current, 0), current.length)
        const leading = at > 0 && !/\s/.test(current[at - 1] ?? '') ? ' ' : ''
        replaceRangeWith(at, at, `${leading}${makeRefToken(name, relPath)} `)
      },
      replaceRange: (rangeStart, rangeEnd, text) => {
        replaceRangeWith(rangeStart, rangeEnd, text)
      },
      insertReferenceTrigger: () => {
        const root = editorRef.current
        if (!root || !root.isContentEditable) return
        const text = serializeRoot(root)
        const at = lastCaretRef.current < 0 ? text.length : Math.min(lastCaretRef.current, text.length)
        replaceRangeWith(at, at, /\S$/.test(text.slice(0, at)) ? ' @' : '@')
      },
      removeToken: (token) => {
        const root = editorRef.current
        if (!root) return
        const current = serializeRoot(root)
        const next = current.replace(token, '').replace(/[ \t]{2,}/g, ' ').trim()
        applyValue(next, next.length)
      },
      insertText: (text) => {
        const root = editorRef.current
        if (!root) return
        const range = readSelection(root)
        if (range && document.activeElement === root) {
          insertContent(root, text)
          return
        }
        const length = serializeRoot(root).length
        const at = lastCaretRef.current < 0 ? length : Math.min(lastCaretRef.current, length)
        replaceRangeWith(at, at, text)
      },
      setSkillTag: (name, goal = '') => {
        const root = editorRef.current
        if (!root) return
        const tag = makeSkillToken(name)
        const visibleGoal = goal.trim()
        const value = visibleGoal ? `${tag} ${visibleGoal}` : `${tag} `
        applyValue(value, value.length)
      },
      selectRange: (start, end) => {
        const root = editorRef.current
        if (!root) return
        const length = serializeRoot(root).length
        const from = Math.max(0, Math.min(start, length))
        const to = Math.max(from, Math.min(end, length))
        focusAndSelect(root, from, to)
        lastCaretRef.current = from
      },
      insertLineBreak: () => {
        const root = editorRef.current
        if (!root) return
        if (document.activeElement !== root) {
          const length = serializeRoot(root).length
          const at = lastCaretRef.current < 0 ? length : Math.min(lastCaretRef.current, length)
          focusAndSelect(root, at, at)
        }
        if (!exec('insertLineBreak')) insertContent(root, '\n')
      },
    }),
    [applyValue, replaceRangeWith, insertContent, focusAndSelect],
  )

  useEffect(() => {
    const root = editorRef.current
    if (!root) return
    renderInto(root, initialValueRef.current)
    setIsEmpty(isBlankValue(initialValueRef.current))
  }, [])

  return (
    <div className="relative w-full min-w-0">
      <div
        ref={editorRef}
        role="textbox"
        aria-multiline="true"
        aria-label={ariaLabel}
        data-role={dataRole}
        contentEditable={!disabled}
        suppressContentEditableWarning
        spellCheck={false}
        dangerouslySetInnerHTML={{ __html: '' }}
        onInput={emit}
        onMouseDown={handleMouseDown}
        onKeyDown={onKeyDown}
        onKeyUp={syncCaret}
        onMouseUp={syncCaret}
        onCopy={(event) => writeClipboard(event, false)}
        onCut={(event) => writeClipboard(event, true)}
        onBlur={() => {
          syncCaret()
          onBlur?.()
        }}
        onPaste={onPaste}
        onCompositionStart={() => {
          composingRef.current = true
          onCompositionStart?.()
        }}
        onCompositionEnd={() => {
          composingRef.current = false
          onCompositionEnd?.()
          emit()
        }}
        className={`whitespace-pre-wrap [overflow-wrap:anywhere] outline-none ${className ?? ''} ${
          disabled ? 'opacity-50' : ''
        }`}
      />
      {isEmpty && placeholder && (
        <div className={`pointer-events-none absolute inset-0 select-none truncate leading-relaxed text-[var(--color-text-tertiary)] ${placeholderClassName ?? 'py-1 text-[12px]'}`}>
          {placeholder}
        </div>
      )}
    </div>
  )
})
