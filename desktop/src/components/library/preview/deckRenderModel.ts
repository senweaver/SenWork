// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

export type DeckRenderRun = {
  text: string
  bold: boolean
  italic: boolean
  color: string
  size: number
  font: 'heading' | 'body' | string
}

export type DeckRenderParagraph = {
  bullet: boolean
  level: number
  bulletChar?: string
  spaceBefore: number
  runs: DeckRenderRun[]
}

export type DeckRenderTextBlock = {
  kind: 'text'
  id: string
  x: number
  y: number
  w: number
  h: number
  align: string
  valign: string
  lineSpacing: number
  paragraphs: DeckRenderParagraph[]
}

export type DeckRenderImageBlock = {
  kind: 'image'
  id: string
  x: number
  y: number
  w: number
  h: number
  src: string
  fit: 'cover' | 'contain' | string
  radius: number
}

export type DeckRenderPaint = { color: string; alpha: number }
export type DeckRenderStroke = { color: string; width: number; alpha: number }

export type DeckArrowHead = 'none' | 'triangle' | 'stealth' | 'diamond' | 'oval' | string

export type DeckRenderLine = {
  x1: number
  y1: number
  x2: number
  y2: number
  dash: string
  dashArray?: number[]
  startArrow: DeckArrowHead
  endArrow: DeckArrowHead
  arrowSize: number
}

export type DeckRenderShapeBlock = {
  kind: 'shape'
  id: string
  x: number
  y: number
  w: number
  h: number
  shape: 'rect' | 'roundRect' | 'ellipse' | 'line' | string
  radius: number
  fill?: DeckRenderPaint
  stroke?: DeckRenderStroke
  line?: DeckRenderLine
}

export type DeckRenderTableBlock = {
  kind: 'table'
  id: string
  x: number
  y: number
  w: number
  h: number
  colFracs: number[]
  headerRow: boolean
  rows: string[][]
  size: number
  textColor: string
  headerFill: string
  headerText: string
  rowFill: string
  hairline: string
  fontCss: string
}

export type DeckRenderBlock =
  | DeckRenderTextBlock
  | DeckRenderImageBlock
  | DeckRenderShapeBlock
  | DeckRenderTableBlock

export type DeckRenderBackground =
  | { kind: 'color'; color: string }
  | { kind: 'gradient'; from: string; to: string; angle: number }
  | { kind: 'image'; src: string }

export type DeckRenderSlide = {
  id: string
  layout: string
  background: DeckRenderBackground
  notes?: string
  blocks: DeckRenderBlock[]
}

export type DeckRenderModel = {
  version: number
  title: string
  theme: string
  stageW: number
  stageH: number
  transition: string
  accent: string
  fonts: {
    headingLatin: string
    headingEa: string
    bodyLatin: string
    bodyEa: string
    headingCss: string
    bodyCss: string
  }
  slides: DeckRenderSlide[]
}

export function hexWithAlpha(hex: string, alpha: number): string {
  const clean = hex.trim().replace('#', '')
  if (clean.length !== 6 || alpha >= 0.995) return `#${clean}`
  const r = parseInt(clean.slice(0, 2), 16)
  const g = parseInt(clean.slice(2, 4), 16)
  const b = parseInt(clean.slice(4, 6), 16)
  if ([r, g, b].some((v) => Number.isNaN(v))) return `#${clean}`
  return `rgba(${r}, ${g}, ${b}, ${Math.max(0, Math.min(1, alpha)).toFixed(3)})`
}

export function asDeckRenderModel(value: unknown): DeckRenderModel | null {
  if (!value || typeof value !== 'object') return null
  const candidate = value as Partial<DeckRenderModel>
  if (!Array.isArray(candidate.slides) || !candidate.stageW || !candidate.stageH) return null
  return candidate as DeckRenderModel
}
