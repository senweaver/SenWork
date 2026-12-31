// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useState, type CSSProperties, type ReactNode } from 'react'
import {
  Activity,
  BookOpen,
  Bot,
  Brain,
  Calendar,
  Cloud,
  Code2,
  Compass,
  Cpu,
  Database,
  FileText,
  Files,
  Folder,
  GitBranch,
  Globe,
  Heart,
  Home,
  Image,
  Key,
  Layers,
  Lightbulb,
  ListChecks,
  Lock,
  Mail,
  Map,
  Megaphone,
  MessageSquare,
  Mic,
  Monitor,
  Music,
  Package,
  Palette,
  PenTool,
  Puzzle,
  Rocket,
  Search,
  Send,
  Server,
  Settings,
  Shield,
  Sparkles,
  Star,
  Target,
  Terminal,
  Timer,
  TrendingUp,
  Upload,
  Users,
  Video,
  Workflow,
  Wrench,
  Zap,
  type LucideIcon,
} from 'lucide-react'
import {
  skillMarketIconSrc,
  skillMarketOwnerImageSrc,
  type SkillMarketItem,
} from '../../api/skills'

const LUCIDE_ICONS: Record<string, LucideIcon> = {
  activity: Activity,
  bookopen: BookOpen,
  bot: Bot,
  brain: Brain,
  calendar: Calendar,
  cloud: Cloud,
  code2: Code2,
  compass: Compass,
  cpu: Cpu,
  database: Database,
  filetext: FileText,
  files: Files,
  folder: Folder,
  gitbranch: GitBranch,
  globe: Globe,
  heart: Heart,
  home: Home,
  image: Image,
  key: Key,
  layers: Layers,
  lightbulb: Lightbulb,
  listchecks: ListChecks,
  lock: Lock,
  mail: Mail,
  map: Map,
  megaphone: Megaphone,
  messagesquare: MessageSquare,
  mic: Mic,
  monitor: Monitor,
  music: Music,
  package: Package,
  palette: Palette,
  pentool: PenTool,
  puzzle: Puzzle,
  rocket: Rocket,
  search: Search,
  send: Send,
  server: Server,
  settings: Settings,
  shield: Shield,
  sparkles: Sparkles,
  star: Star,
  target: Target,
  terminal: Terminal,
  timer: Timer,
  trendingup: TrendingUp,
  upload: Upload,
  users: Users,
  video: Video,
  workflow: Workflow,
  wrench: Wrench,
  zap: Zap,
}

const ICON_PALETTES = [
  { accent: 'oklch(0.63 0.16 42)', wash: 'oklch(0.95 0.04 42)' },
  { accent: 'oklch(0.61 0.15 168)', wash: 'oklch(0.95 0.04 168)' },
  { accent: 'oklch(0.59 0.14 236)', wash: 'oklch(0.95 0.04 236)' },
  { accent: 'oklch(0.58 0.15 292)', wash: 'oklch(0.95 0.04 292)' },
  { accent: 'oklch(0.66 0.13 92)', wash: 'oklch(0.96 0.04 92)' },
] as const

function paletteFor(label: string) {
  let total = 0
  for (let index = 0; index < label.length; index += 1) {
    total += label.charCodeAt(index)
  }
  return ICON_PALETTES[total % ICON_PALETTES.length] ?? ICON_PALETTES[0]
}

function resolveLucideIcon(iconName: string | null | undefined): LucideIcon | null {
  if (!iconName) return null
  const trimmed = iconName.trim()
  if (!trimmed.toLowerCase().startsWith('lucide:')) return null
  const rawName = trimmed.slice(trimmed.indexOf(':') + 1).trim()
  if (!rawName) return null
  const normalized = rawName.replace(/[\s_-]/g, '').toLowerCase()
  return LUCIDE_ICONS[normalized] ?? null
}

function emojiGlyph(iconName: string | null | undefined): string | null {
  if (!iconName) return null
  const trimmed = iconName.trim()
  if (!trimmed || trimmed.toLowerCase().startsWith('lucide:')) return null
  return Array.from(trimmed).slice(0, 4).join('')
}

export function SkillMarketIcon({
  item,
  size = 'md',
}: {
  item: Pick<SkillMarketItem, 'displayName' | 'slug' | 'icon' | 'iconProxy' | 'iconName' | 'ownerImage' | 'ownerImageProxy'>
  size?: 'sm' | 'md' | 'lg'
}) {
  const [failedSrc, setFailedSrc] = useState<string | null>(null)
  const label = item.displayName || item.slug || 'S'
  const palette = paletteFor(label)
  const iconSrc = skillMarketIconSrc(item)
  const ownerSrc = skillMarketOwnerImageSrc(item)
  const LucideGlyph = resolveLucideIcon(item.iconName)
  const glyph = emojiGlyph(item.iconName)
  const fallbackLetter = label.trim().charAt(0).toUpperCase() || 'S'
  const dimension = size === 'sm' ? 'h-8 w-8' : size === 'lg' ? 'h-12 w-12' : 'h-10 w-10'
  const iconSize = size === 'sm' ? 16 : size === 'lg' ? 22 : 19
  const style = {
    backgroundColor: palette.wash,
    color: palette.accent,
    '--skill-icon-accent': palette.accent,
    '--skill-icon-wash': palette.wash,
  } as CSSProperties

  let content: ReactNode
  if (iconSrc && failedSrc !== iconSrc) {
    content = (
      <img
        src={iconSrc}
        alt=""
        loading="lazy"
        referrerPolicy="no-referrer"
        className="h-full w-full object-cover"
        onError={() => setFailedSrc(iconSrc)}
      />
    )
  } else if (LucideGlyph) {
    content = <LucideGlyph size={iconSize} strokeWidth={1.8} aria-hidden="true" />
  } else if (glyph) {
    content = <span className="text-[17px] leading-none" aria-hidden="true">{glyph}</span>
  } else if (ownerSrc && failedSrc !== ownerSrc) {
    content = (
      <img
        src={ownerSrc}
        alt=""
        loading="lazy"
        referrerPolicy="no-referrer"
        className="h-full w-full object-cover"
        onError={() => setFailedSrc(ownerSrc)}
      />
    )
  } else {
    content = <span className="text-[15px] font-bold leading-none">{fallbackLetter}</span>
  }

  return (
    <span
      className={`inline-flex ${dimension} shrink-0 items-center justify-center overflow-hidden rounded-xl`}
      style={style}
      aria-hidden="true"
    >
      {content}
    </span>
  )
}
