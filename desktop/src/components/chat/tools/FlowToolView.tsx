// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useMemo } from 'react'
import type { ToolViewProps } from './ToolViewProps'
import { useTranslation } from '../../../i18n'
import { CodeViewer } from '../CodeViewer'
import { ToolResultBlock } from '../ToolResultBlock'
import { inputNumber, inputString, stringifyInput, truncate } from '../../../utils/toolFormatters'
import { MetaRows, type MetaRow } from './ToolPrimitives'
import { withToolLinkScope } from './ToolLinkScope'

const FLOW_KEYS = ['flow', 'pipeline', 'name', 'id', 'job_id', 'sop'] as const
const STEP_KEYS = ['step', 'stage', 'action', 'schedule', 'cron', 'expression'] as const

export function FlowHeader({ toolName, input }: ToolViewProps) {
  const flow = inputString(input, FLOW_KEYS)
  const step = inputString(input, STEP_KEYS)
  const seconds = inputNumber(input, ['seconds', 'duration'])
  const parts: string[] = []
  if (flow) parts.push(flow)
  if (step && step !== flow) parts.push(step)
  if (toolName === 'sleep' && seconds !== undefined) parts.push(`${seconds}s`)
  const label = parts.length > 0 ? parts.join(' · ') : toolName
  return (
    <span className="min-w-0 flex-1 truncate font-[var(--font-mono)] text-[12px] text-[var(--color-text-primary)]" title={label}>
      {truncate(label, 200)}
    </span>
  )
}

function FlowDetailView({ input, result }: ToolViewProps) {
  const t = useTranslation()
  const flow = inputString(input, FLOW_KEYS)
  const step = inputString(input, STEP_KEYS)
  const description = inputString(input, ['description', 'summary', 'prompt'])
  const inputJson = useMemo(() => stringifyInput(input), [input])
  const rows: MetaRow[] = []
  if (flow) rows.push({ label: t('tool.meta.flow'), value: flow })
  if (step && step !== flow) rows.push({ label: t('tool.meta.step'), value: step })
  if (description) rows.push({ label: t('tool.meta.description'), value: description, multiline: true, mono: false })

  return (
    <div className="min-w-0 space-y-2">
      {rows.length > 0 ? <MetaRows rows={rows} /> : <CodeViewer code={inputJson} language="json" maxLines={10} />}
      {result && <ToolResultBlock content={result.content} isError={result.isError} standalone={false} />}
    </div>
  )
}

export const FlowDetail = withToolLinkScope(FlowDetailView)
