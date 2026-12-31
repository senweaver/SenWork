// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

export type VoiceIntent = 'stop' | 'cancel' | 'confirm' | 'command'

const STOP_PHRASES = [
  '停止',
  '停下',
  '停下来',
  '停一下',
  '停',
  '暂停',
  '别动',
  '不要动',
  '住手',
  '停止任务',
  '结束任务',
  '终止',
  'stop',
  'stop it',
  'stop now',
  'halt',
  'abort',
  'pause',
  'freeze',
]

const CANCEL_PHRASES = [
  '取消',
  '算了',
  '不用了',
  '撤销',
  '当我没说',
  '别发',
  '不要发',
  '作废',
  'cancel',
  'never mind',
  'nevermind',
  'scratch that',
  'forget it',
  'undo',
  'discard',
]

const CONFIRM_PHRASES = [
  '确认',
  '发送',
  '发出去',
  '就这样',
  '执行',
  '去吧',
  '好的发送',
  'confirm',
  'send',
  'send it',
  'go',
  'go ahead',
  'do it',
  'execute',
]

const TRAILING_PUNCTUATION = /[\s。．.,，!！?？;；:：~～、…'"“”‘’]+$/g
const LEADING_PUNCTUATION = /^[\s。．.,，!！?？;；:：~～、…'"“”‘’]+/g
const FILLER_PREFIXES = ['请', '请你', '麻烦', '帮我', 'please', 'hey', 'ok', 'okay', '嗯', '呃', '那']

export function normalizeSpokenText(text: string): string {
  return text
    .replace(LEADING_PUNCTUATION, '')
    .replace(TRAILING_PUNCTUATION, '')
    .replace(/\s+/g, ' ')
    .trim()
}

function stripFillers(text: string): string {
  let current = text.toLowerCase()
  let changed = true
  while (changed) {
    changed = false
    for (const prefix of FILLER_PREFIXES) {
      if (current.startsWith(prefix) && current.length > prefix.length) {
        const rest = current.slice(prefix.length).trimStart()
        if (rest.length > 0) {
          current = rest
          changed = true
        }
      }
    }
  }
  return current.trim()
}

function matches(text: string, phrases: string[]): boolean {
  if (!text) return false
  const compact = text.replace(/\s+/g, '')
  return phrases.some((phrase) => {
    const target = phrase.toLowerCase()
    return text === target || compact === target.replace(/\s+/g, '')
  })
}

export function classifyVoiceIntent(rawText: string): VoiceIntent {
  const normalized = normalizeSpokenText(rawText)
  if (!normalized) return 'command'
  const lowered = stripFillers(normalized)
  if (matches(lowered, STOP_PHRASES)) return 'stop'
  if (matches(lowered, CANCEL_PHRASES)) return 'cancel'
  if (matches(lowered, CONFIRM_PHRASES)) return 'confirm'
  return 'command'
}

export function mergeSpokenSentences(previous: string, next: string): string {
  const head = previous.trim()
  const tail = next.trim()
  if (!head) return tail
  if (!tail) return head
  const joiner = /[\u3400-\u9fff]$/.test(head) || /^[\u3400-\u9fff]/.test(tail) ? '' : ' '
  return `${head}${joiner}${tail}`
}
