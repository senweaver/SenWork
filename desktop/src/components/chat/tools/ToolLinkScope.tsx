// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import {
  createContext,
  useContext,
  useMemo,
  type ComponentType,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from 'react'
import { useSessionStore } from '../../../stores/sessionStore'
import {
  formatFileReference,
  openFileReference,
  type FileReference,
} from '../../../lib/fileLinks'
import { extractImageSources } from '../../../utils/toolFormatters'
import { ToolMetaImages, readMetaImages } from './ImageThumbs'
import type { ToolViewProps } from './ToolViewProps'

export type ToolLinkScopeValue = {
  workDir: string | null
  cwd: string | null
}

const EMPTY_SCOPE: ToolLinkScopeValue = { workDir: null, cwd: null }

const ToolLinkContext = createContext<ToolLinkScopeValue>(EMPTY_SCOPE)

export function useToolLinkScope(): ToolLinkScopeValue {
  return useContext(ToolLinkContext)
}

export function ToolLinkScope({
  sessionId,
  cwd,
  children,
}: {
  sessionId?: string | null
  cwd?: string | null
  children: ReactNode
}) {
  const parent = useContext(ToolLinkContext)
  const sessionWorkDir = useSessionStore((s) => {
    if (!sessionId) return null
    const entry = s.sessions.find((item) => item.id === sessionId)
    return entry?.workDir?.trim() || null
  })
  const workDir = sessionWorkDir ?? parent.workDir
  const scopedCwd = cwd === undefined ? parent.cwd : cwd?.trim() || null
  const value = useMemo<ToolLinkScopeValue>(() => ({ workDir, cwd: scopedCwd }), [workDir, scopedCwd])
  return <ToolLinkContext.Provider value={value}>{children}</ToolLinkContext.Provider>
}

function ScopedMetaImages({ meta, content }: { meta: unknown; content: unknown }) {
  const scope = useToolLinkScope()
  const images = useMemo(() => readMetaImages(meta), [meta])
  const fallbacks = useMemo(() => extractImageSources(content).map((image) => image.src), [content])
  if (images.length === 0) return null
  return (
    <div className="mt-2 min-w-0">
      <ToolMetaImages images={images} workDir={scope.workDir} fallbacks={fallbacks} />
    </div>
  )
}

export function withToolLinkScope(
  View: ComponentType<ToolViewProps>,
  options: { metaImages?: boolean } = {},
): ComponentType<ToolViewProps> {
  const showMetaImages = options.metaImages !== false
  function ScopedToolView(props: ToolViewProps) {
    const result = props.result
    return (
      <ToolLinkScope sessionId={props.parentSessionId} cwd={result?.meta?.cwd ?? null}>
        <View {...props} />
        {showMetaImages && result && !result.isError && (
          <ScopedMetaImages meta={result.meta} content={result.content} />
        )}
      </ToolLinkScope>
    )
  }
  ScopedToolView.displayName = `ToolLinkScope(${View.displayName || View.name || 'ToolView'})`
  return ScopedToolView
}

export function ScopedFileLink({
  fileRef,
  children,
  className,
  title,
  verify,
  baseDir,
}: {
  fileRef: FileReference
  children?: ReactNode
  className?: string
  title?: string
  verify?: boolean
  baseDir?: string | null
}) {
  const scope = useToolLinkScope()
  const label = formatFileReference(fileRef)
  const open = () => {
    void openFileReference(fileRef, scope.workDir, {
      baseDir: baseDir === undefined ? scope.cwd : baseDir,
      verify,
    })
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
