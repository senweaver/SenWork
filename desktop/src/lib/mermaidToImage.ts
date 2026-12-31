// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { create } from 'zustand'
import { workspaceFilesApi } from '../api/workspaceFiles'
import { curatorPathKey } from '../utils/parseCuratorMd'
import { isTauriRuntime } from './desktopRuntime'
import { extractMermaidBlocks } from './mermaidDetect'
import { renderMermaidSvg } from './mermaidRuntime'
import { resolveWorkspaceFile, stripWinLongPathPrefix } from './workspacePath'

export type CuratorDiagram = {
  code: string
  png_base64: string
}

export type CuratorDocxStatus = 'missing' | 'current' | 'stale' | 'edited' | 'unknown'

export type CuratorDocxTask =
  | { phase: 'rendering' }
  | { phase: 'done'; docxPath: string }
  | { phase: 'failed'; message: string }

export type CuratorDocxOutcome =
  | { ok: true; docxPath: string }
  | { ok: false; message: string }

type CuratorDocxTaskState = {
  tasks: Record<string, CuratorDocxTask>
}

type SvgSize = { width: number; height: number }

type InvokeFn = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>

const DIAGRAM_FONT_FAMILY = '"Segoe UI", "Microsoft YaHei", Arial, sans-serif'
const DIAGRAM_PIXEL_RATIO = 2
const DIAGRAM_MAX_EDGE = 8192
const DOCX_STATUSES: ReadonlySet<string> = new Set([
  'missing',
  'current',
  'stale',
  'edited',
  'unknown',
])

export const useCuratorDocxTasks = create<CuratorDocxTaskState>(() => ({ tasks: {} }))

function setDocxTask(key: string, task: CuratorDocxTask): void {
  useCuratorDocxTasks.setState((state) => ({ tasks: { ...state.tasks, [key]: task } }))
}

function parseSvgSize(svg: string): SvgSize {
  const viewBox = svg.match(/viewBox="([^"]+)"/i)
  if (viewBox?.[1]) {
    const parts = viewBox[1].split(/[\s,]+/).map((v) => Number.parseFloat(v))
    if (parts.length === 4 && parts.every((v) => Number.isFinite(v))) {
      const w = parts[2] ?? 0
      const h = parts[3] ?? 0
      if (w > 0 && h > 0) return { width: w, height: h }
    }
  }
  const w = svg.match(/\bwidth="([0-9.]+)(?:px)?"/i)
  const h = svg.match(/\bheight="([0-9.]+)(?:px)?"/i)
  const width = w?.[1] ? Number.parseFloat(w[1]) : NaN
  const height = h?.[1] ? Number.parseFloat(h[1]) : NaN
  if (Number.isFinite(width) && Number.isFinite(height) && width > 0 && height > 0) {
    return { width, height }
  }
  return { width: 800, height: 600 }
}

async function svgToPngBase64(svg: string): Promise<string | null> {
  if (typeof document === 'undefined') return null
  const { width, height } = parseSvgSize(svg)
  const scale = Math.min(DIAGRAM_PIXEL_RATIO, DIAGRAM_MAX_EDGE / Math.max(width, height))
  const withNs = svg.includes('xmlns=')
    ? svg
    : svg.replace('<svg', '<svg xmlns="http://www.w3.org/2000/svg"')
  const blob = new Blob([withNs], { type: 'image/svg+xml;charset=utf-8' })
  const url = URL.createObjectURL(blob)
  try {
    const img = new Image()
    img.width = width
    img.height = height
    await new Promise<void>((resolve, reject) => {
      img.onload = () => resolve()
      img.onerror = () => reject(new Error('svg image load failed'))
      img.src = url
    })
    const canvas = document.createElement('canvas')
    canvas.width = Math.max(1, Math.round(width * scale))
    canvas.height = Math.max(1, Math.round(height * scale))
    const ctx = canvas.getContext('2d')
    if (!ctx) return null
    ctx.fillStyle = '#ffffff'
    ctx.fillRect(0, 0, canvas.width, canvas.height)
    ctx.drawImage(img, 0, 0, canvas.width, canvas.height)
    const dataUrl = canvas.toDataURL('image/png')
    return dataUrl.split(',')[1] ?? null
  } catch (err) {
    console.warn('[mermaidToImage] svg->png failed', err)
    return null
  } finally {
    URL.revokeObjectURL(url)
  }
}

async function renderDiagramPng(code: string): Promise<string | null> {
  try {
    const svg = await renderMermaidSvg(code, {
      theme: 'default',
      fitWidth: false,
      fontFamily: DIAGRAM_FONT_FAMILY,
      idPrefix: 'curator-docx',
    })
    return await svgToPngBase64(svg)
  } catch (err) {
    console.warn('[mermaidToImage] mermaid render failed', err)
    return null
  }
}

export async function renderCuratorDiagrams(markdown: string): Promise<CuratorDiagram[]> {
  const blocks = extractMermaidBlocks(markdown)
  const out: CuratorDiagram[] = []
  for (const code of blocks) {
    const png = await renderDiagramPng(code)
    if (png) {
      out.push({ code, png_base64: png })
    }
  }
  return out
}

let invokeRef: InvokeFn | null = null

async function ensureInvoke(): Promise<InvokeFn | null> {
  if (!isTauriRuntime()) return null
  if (invokeRef) return invokeRef
  const core = (await import(/* @vite-ignore */ '@tauri-apps/api/core')) as {
    invoke: InvokeFn
  }
  invokeRef = core.invoke
  return invokeRef
}

export async function readCuratorDocument(
  roots: Array<string | null | undefined>,
  finalMdPath: string,
): Promise<string | null> {
  const target = resolveWorkspaceFile(roots, finalMdPath)
  if (!target) return null
  try {
    const file = await workspaceFilesApi.readFile({ root: target.root, path: target.relPath })
    return file.isBinary || file.encoding !== 'utf8' ? null : file.content
  } catch {
    return null
  }
}

export async function curatorDocxStatus(finalMdPath: string): Promise<CuratorDocxStatus | null> {
  try {
    const invoke = await ensureInvoke()
    if (!invoke) return null
    const label = await invoke<string>('curator_docx_status', {
      finalMdPath: stripWinLongPathPrefix(finalMdPath),
    })
    return DOCX_STATUSES.has(label) ? (label as CuratorDocxStatus) : 'unknown'
  } catch (err) {
    console.warn('[mermaidToImage] docx status failed', err)
    return null
  }
}

async function renderCuratorDocx(args: {
  finalMdPath: string
  template: string
  markdown: string
}): Promise<CuratorDocxOutcome> {
  try {
    const invoke = await ensureInvoke()
    if (!invoke) return { ok: false, message: 'tauri ipc not available' }
    const diagrams = await renderCuratorDiagrams(args.markdown)
    const docxPath = await invoke<string>('curator_render_docx_with_diagrams', {
      finalMdPath: stripWinLongPathPrefix(args.finalMdPath),
      template: args.template,
      diagrams,
    })
    return { ok: true, docxPath }
  } catch (err) {
    return { ok: false, message: err instanceof Error ? err.message : String(err) }
  }
}

const docxRunsInFlight = new Map<string, Promise<CuratorDocxOutcome>>()

export function regenerateCuratorDocx(args: {
  finalMdPath: string
  template: string
  markdown: string
}): Promise<CuratorDocxOutcome> {
  const key = curatorPathKey(args.finalMdPath)
  const running = docxRunsInFlight.get(key)
  if (running) return running
  setDocxTask(key, { phase: 'rendering' })
  const run = renderCuratorDocx(args)
    .then((outcome) => {
      setDocxTask(
        key,
        outcome.ok
          ? { phase: 'done', docxPath: outcome.docxPath }
          : { phase: 'failed', message: outcome.message },
      )
      return outcome
    })
    .finally(() => {
      docxRunsInFlight.delete(key)
    })
  docxRunsInFlight.set(key, run)
  return run
}

export async function refreshCuratorDocxOnDelivery(args: {
  finalMdPath: string
  template: string
  roots: Array<string | null | undefined>
}): Promise<void> {
  if (!isTauriRuntime()) return
  const status = await curatorDocxStatus(args.finalMdPath)
  if (status !== 'stale' && status !== 'missing') return
  const markdown = await readCuratorDocument(args.roots, args.finalMdPath)
  if (markdown === null || extractMermaidBlocks(markdown).length === 0) return
  await regenerateCuratorDocx({
    finalMdPath: args.finalMdPath,
    template: args.template,
    markdown,
  })
}
