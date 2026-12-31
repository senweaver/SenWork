import { useId } from 'react'
import type { TemplateItem } from '../../api/templateLibrary'

type ArtworkLayout = 'portrait' | 'landscape'
type ArtworkKind = 'dashboard' | 'portrait' | 'game' | 'infographic' | 'illustration' | 'poster'

const detailedCovers = import.meta.glob<string>('../home/covers/*.svg', {
  eager: true,
  query: '?url&no-inline',
  import: 'default',
})

const palettes = [
  ['#172b3a', '#31566a', '#9ad4c3', '#f2bf75'],
  ['#39273b', '#70405d', '#ffc5a1', '#f7ce72'],
  ['#263b36', '#4e705e', '#d7dfb2', '#f0a875'],
  ['#25304c', '#48547b', '#a8c9df', '#f4b899'],
  ['#413229', '#825442', '#efd0a6', '#d78961'],
  ['#29334a', '#53617a', '#d3dbe0', '#ebbd71'],
] as const

function paletteFor(item: TemplateItem) {
  const value = `${item.id}:${item.category}`
  let hash = 0
  for (const char of value) hash = (hash * 31 + char.charCodeAt(0)) >>> 0
  return palettes[hash % palettes.length]!
}

function kindFor(item: TemplateItem): ArtworkKind {
  const value = `${item.category} ${item.name} ${(item.tags ?? []).join(' ')}`.toLowerCase()
  if (/dashboard|live artifact|web design|app design|game ui|看板|仪表盘/.test(value)) return 'dashboard'
  if (/avatar|portrait|fashion|photo|自拍|头像|人像|写真/.test(value)) return 'portrait'
  if (/game|hud|游戏/.test(value)) return 'game'
  if (/infographic|map|diagram|timeline|信息图|地图|图表/.test(value)) return 'infographic'
  if (/illustration|anime|animation|漫画|插画|动画/.test(value)) return 'illustration'
  return 'poster'
}

function ArtworkScene({ kind, colors }: { kind: ArtworkKind; colors: readonly [string, string, string, string] }) {
  const [, panel, detail, accent] = colors
  if (kind === 'dashboard') {
    return <g>
      <rect x="38" y="22" width="324" height="198" rx="18" fill="#ffffff" opacity=".94" />
      <path d="M38 56h324" stroke={panel} strokeWidth="2" opacity=".18" />
      <circle cx="58" cy="40" r="5" fill={accent} /><path d="M76 40h76" stroke={panel} strokeWidth="7" strokeLinecap="round" opacity=".6" />
      {[0, 1, 2].map((index) => <g key={index}>
        <rect x={58 + index * 96} y="70" width="80" height="42" rx="8" fill={detail} opacity=".48" />
        <path d={`M68 ${88 + index * 0}h28m-28 11h45`} stroke={panel} strokeWidth="4" strokeLinecap="round" opacity=".55" />
      </g>)}
      <path d="M60 184h278M60 164h278M60 144h278" stroke={panel} strokeWidth="1" opacity=".14" />
      <path d="M66 175l48-24 41 12 38-38 40 14 43-33 49 18" fill="none" stroke={accent} strokeWidth="6" strokeLinecap="round" strokeLinejoin="round" />
      <path d="M66 175l48-24 41 12 38-38 40 14 43-33 49 18v31H66z" fill={accent} opacity=".13" />
    </g>
  }
  if (kind === 'portrait') {
    return <g>
      <circle cx="200" cy="111" r="91" fill={detail} opacity=".24" />
      <path d="M93 230q7-72 66-82h82q60 13 68 82z" fill={accent} />
      <path d="M151 151l49 55 50-55-13-20h-74z" fill="#f7eee0" />
      <path d="M128 105q-14-83 68-82 83 9 66 106l-20 36-23-37-91 7z" fill={panel} />
      <path d="M145 85q4-38 54-38 47 6 49 47v40q-16 41-51 41-42-8-53-50z" fill="#e9ad89" />
      <path d="M142 85q31 13 91-13l23 25q-19-64-67-60-44 0-47 48z" fill={panel} />
      <path d="M163 112h12m38 0h12" stroke={panel} strokeWidth="5" strokeLinecap="round" />
      <path d="M181 139q18 11 35-1" fill="none" stroke="#a5534d" strokeWidth="4" strokeLinecap="round" />
      <circle cx="94" cy="51" r="8" fill={accent} /><path d="M296 70l10 20 22 3-16 15 4 22-20-11-20 11 4-22-16-15 22-3z" fill={detail} />
    </g>
  }
  if (kind === 'game') {
    return <g>
      <path d="M48 28h304v194H48z" fill="#101823" stroke={detail} strokeWidth="4" />
      <path d="M56 36h288v178H56z" fill={panel} />
      <path d="M56 155l56-45 39 22 48-62 42 35 44-42 59 48v103H56z" fill={detail} opacity=".75" />
      <path d="M56 179l76-28 45 20 64-44 51 28 52-22v81H56z" fill={panel} />
      <path d="M68 53h90m-90 10h56" stroke="#ffffff" strokeWidth="4" opacity=".7" />
      <path d="M191 95h18m-9-9v18" stroke={accent} strokeWidth="3" />
      <circle cx="200" cy="95" r="25" fill="none" stroke={accent} strokeWidth="2" opacity=".7" />
      <rect x="73" y="190" width="82" height="9" rx="4" fill={accent} /><rect x="160" y="190" width="48" height="9" rx="4" fill="#ffffff" opacity=".4" />
      <path d="M287 48v48m-12-36h24" stroke={accent} strokeWidth="3" />
    </g>
  }
  if (kind === 'infographic') {
    return <g>
      <rect x="52" y="22" width="296" height="200" rx="13" fill="#fffaf0" />
      <path d="M74 52h170" stroke={panel} strokeWidth="10" strokeLinecap="round" />
      <path d="M74 70h108" stroke={accent} strokeWidth="5" strokeLinecap="round" />
      <path d="M79 185V134h34v51zm51 0V99h34v86zm51 0V119h34v66zm51 0V78h34v107z" fill={detail} />
      <path d="M79 185V134h34v51zm51 0V99h34v86zm51 0V119h34v66zm51 0V78h34v107z" fill="none" stroke={panel} strokeWidth="2" />
      <path d="M275 132h45m-45 12h36m-36 12h42" stroke={panel} strokeWidth="4" strokeLinecap="round" opacity=".6" />
      <circle cx="306" cy="53" r="17" fill={accent} opacity=".75" />
    </g>
  }
  if (kind === 'illustration') {
    return <g>
      <circle cx="293" cy="53" r="34" fill={accent} />
      <path d="M44 207l89-125 69 96 57-76 98 105z" fill={detail} opacity=".95" />
      <path d="M44 207l89-78 44 49 73-68 98 97z" fill={panel} opacity=".88" />
      <path d="M48 199q31-46 64-24 28-38 59-7 35-44 67-8 28-37 58-11 20-22 49 8v57H48z" fill={panel} />
      <path d="M115 189l24-37 23 37zm102 9l19-28 19 28z" fill="#f7eee0" opacity=".84" />
      <path d="M62 52q18-29 36 0 16-28 34 0" fill="none" stroke="#fff" strokeWidth="5" strokeLinecap="round" opacity=".8" />
    </g>
  }
  return <g>
    <rect x="67" y="22" width="266" height="202" rx="8" fill="#fffaf1" />
    <path d="M84 40h232v166H84z" fill={detail} opacity=".62" />
    <circle cx="270" cy="81" r="33" fill={accent} />
    <path d="M84 174l68-73 45 42 48-57 71 73v32H84z" fill={panel} />
    <path d="M112 58h83m-83 12h55" stroke="#fff" strokeWidth="5" strokeLinecap="round" opacity=".8" />
    <path d="M100 191h129" stroke={accent} strokeWidth="5" strokeLinecap="round" />
    <path d="M249 192h54" stroke={panel} strokeWidth="5" strokeLinecap="round" opacity=".5" />
  </g>
}

function wrapTitle(title: string, maxLength: number, maxLines: number) {
  const words = title.trim().split(/\s+/)
  const lines: string[] = []
  let line = ''
  for (const word of words) {
    const next = line ? `${line} ${word}` : word
    if (next.length > maxLength && line) {
      lines.push(line)
      line = word
      if (lines.length === maxLines - 1) break
    } else {
      line = next
    }
  }
  if (line && lines.length < maxLines) lines.push(line)
  if (lines.length === maxLines && words.join(' ').length > lines.join(' ').length) {
    lines[maxLines - 1] = `${lines[maxLines - 1]!.slice(0, maxLength - 1)}…`
  }
  return lines
}

export function TemplateArtwork({ item, layout = 'portrait' }: { item: TemplateItem; layout?: ArtworkLayout }) {
  const instanceId = useId().replace(/:/g, '')
  const specificCover = item.source === 'builtin' ? detailedCovers[`../home/covers/${item.id}.svg`] : undefined
  if (specificCover) {
    return <img src={specificCover} alt="" className="absolute inset-0 h-full w-full object-cover" />
  }

  const colors = paletteFor(item)
  const kind = kindFor(item)
  const wide = layout === 'landscape'
  const height = wide ? 250 : 500
  const titleLines = wrapTitle(item.name, wide ? 39 : 24, wide ? 1 : 3)
  const titleY = wide ? 208 : 370
  const category = item.category || (item.kind === 'curator-template' ? 'Curated workflow' : 'Creative template')

  return <div className="absolute inset-0 overflow-hidden" style={{ backgroundColor: colors[0] }}>
    <svg aria-hidden="true" viewBox={`0 0 400 ${height}`} preserveAspectRatio="xMidYMid slice" className="absolute inset-0 h-full w-full">
      <defs>
        <linearGradient id={`template-cover-${instanceId}`} x1="0" y1="0" x2="1" y2="1">
          <stop stopColor={colors[0]} />
          <stop offset="1" stopColor={colors[1]} />
        </linearGradient>
        <pattern id={`template-grid-${instanceId}`} width="24" height="24" patternUnits="userSpaceOnUse">
          <circle cx="2" cy="2" r="1" fill="#ffffff" opacity=".1" />
        </pattern>
      </defs>
      <path fill={`url(#template-cover-${instanceId})`} d={`M0 0h400v${height}H0z`} />
      <path fill={`url(#template-grid-${instanceId})`} d={`M0 0h400v${height}H0z`} />
      <circle cx="360" cy={wide ? 18 : 45} r={wide ? 82 : 115} fill={colors[2]} opacity=".12" />
      <circle cx="28" cy={wide ? 222 : 462} r="76" fill={colors[3]} opacity=".1" />
      <g transform={wide ? 'translate(85 22) scale(.72)' : 'translate(0 93) scale(1)'}>
        <ArtworkScene kind={kind} colors={colors} />
      </g>
      <path d={wide ? 'M28 190h344' : 'M28 350h344'} stroke="#ffffff" strokeWidth="1" opacity=".2" />
      <text x="30" y={wide ? 20 : 39} fill="#ffffff" fontFamily="Inter,Arial,sans-serif" fontSize={wide ? 10 : 12} fontWeight="700" letterSpacing="1.7" opacity=".75">
        {category.toUpperCase().slice(0, wide ? 36 : 30)}
      </text>
      <circle cx="360" cy={wide ? 20 : 38} r={wide ? 9 : 11} fill={colors[3]} opacity=".9" />
      <path d={wide ? 'M356 20h8m-4-4v8' : 'M355 38h10m-5-5v10'} stroke={colors[0]} strokeWidth="2" strokeLinecap="round" />
      <text x="30" y={titleY} fill="#ffffff" fontFamily="Inter,Arial,sans-serif" fontSize={wide ? 16 : 23} fontWeight="700">
        {titleLines.map((line, index) => <tspan key={index} x="30" dy={index === 0 ? 0 : wide ? 0 : 29}>{line}</tspan>)}
      </text>
      {!wide && <text x="30" y="468" fill="#ffffff" fontFamily="Inter,Arial,sans-serif" fontSize="11" fontWeight="600" letterSpacing="1.4" opacity=".7">SENWORK  /  {item.surface?.toUpperCase() ?? 'TEMPLATE'}</text>}
    </svg>
  </div>
}
