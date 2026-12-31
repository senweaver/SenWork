// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { isTauriRuntime } from './desktopRuntime'

export type FileFilter = { name: string; extensions: string[] }

export function canUseNativeDialogs(): boolean {
  return isTauriRuntime()
}

export async function pickFolder(title: string): Promise<string | null> {
  if (!isTauriRuntime()) return null
  const { open } = await import('@tauri-apps/plugin-dialog')
  const selected = await open({ directory: true, multiple: false, title })
  const path = Array.isArray(selected) ? selected[0] : selected
  return typeof path === 'string' && path ? path : null
}

export async function pickFiles(title: string, filters?: FileFilter[]): Promise<string[]> {
  if (!isTauriRuntime()) return []
  const { open } = await import('@tauri-apps/plugin-dialog')
  const selected = await open({ directory: false, multiple: true, title, filters })
  if (!selected) return []
  return (Array.isArray(selected) ? selected : [selected]).filter(
    (path): path is string => typeof path === 'string' && path.length > 0,
  )
}

export async function pickSavePath(
  title: string,
  defaultPath: string,
  filters?: FileFilter[],
): Promise<string | null> {
  if (!isTauriRuntime()) return null
  const { save } = await import('@tauri-apps/plugin-dialog')
  const path = await save({ title, defaultPath, filters })
  return typeof path === 'string' && path ? path : null
}

export function downloadBlob(blob: Blob, fileName: string): void {
  const url = URL.createObjectURL(blob)
  const anchor = document.createElement('a')
  anchor.href = url
  anchor.download = fileName
  document.body.appendChild(anchor)
  anchor.click()
  anchor.remove()
  window.setTimeout(() => URL.revokeObjectURL(url), 60_000)
}

export function chooseBrowserFiles(accept: string, multiple: boolean): Promise<File[]> {
  return new Promise((resolve) => {
    const input = document.createElement('input')
    input.type = 'file'
    input.accept = accept
    input.multiple = multiple
    input.style.display = 'none'
    input.addEventListener('change', () => {
      resolve(Array.from(input.files ?? []))
      input.remove()
    })
    input.addEventListener('cancel', () => {
      resolve([])
      input.remove()
    })
    document.body.appendChild(input)
    input.click()
  })
}
