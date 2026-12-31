// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { KeyboardEvent, MouseEvent, ReactNode } from 'react'
import {
  formatFileReference,
  openFileReference,
  type FileReference,
} from '../../lib/fileLinks'

type Props = {
  fileRef: FileReference
  workDir?: string | null
  children?: ReactNode
  className?: string
  title?: string
}

export function FileRefLink({ fileRef, workDir, children, className, title }: Props) {
  const label = formatFileReference(fileRef)
  const open = () => {
    void openFileReference(fileRef, workDir)
  }
  const onClick = (event: MouseEvent<HTMLSpanElement>) => {
    event.preventDefault()
    event.stopPropagation()
    open()
  }
  const onKeyDown = (event: KeyboardEvent<HTMLSpanElement>) => {
    if (event.key !== 'Enter' && event.key !== ' ') return
    event.preventDefault()
    event.stopPropagation()
    open()
  }
  return (
    <span
      role="link"
      tabIndex={0}
      onClick={onClick}
      onKeyDown={onKeyDown}
      title={title ?? label}
      className={`cursor-pointer underline-offset-2 hover:text-[var(--color-text-accent)] hover:underline focus-visible:outline focus-visible:outline-1 focus-visible:outline-[var(--color-primary)] ${className ?? ''}`}
    >
      {children ?? label}
    </span>
  )
}
