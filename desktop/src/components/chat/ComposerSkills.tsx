import { useEffect, useRef, useState } from 'react'
import { skillsApi, type SkillStageReport } from '../../api/skills'
import { packagesApi } from '../../api/packages'
import { canUseNativeDialogs, chooseBrowserFiles, pickFiles } from '../../lib/nativeDialogs'
import { openPage } from '../../lib/navigation'
import { useSettingsStore } from '../../stores/settingsStore'
import { useSkillStore } from '../../stores/skillStore'
import { useUIStore } from '../../stores/uiStore'
import { Modal } from '../shared/Modal'

export type ComposerSkill = { name: string; description?: string }
const row = 'sw-menu-item flex h-9 w-full items-center gap-2 px-2 text-left text-sm disabled:opacity-50'

export function ComposerSkills({ skills, disabled, selected, onToggle, close, onImport }: {
  skills: readonly ComposerSkill[]
  disabled: boolean
  selected: readonly string[]
  onToggle: (name: string) => void
  close: () => void
  onImport: () => void
}) {
  const zh = useSettingsStore(s => s.locale).startsWith('zh')
  const [query, setQuery] = useState('')
  const filter = query.trim().replace(/^\//, '').toLowerCase()
  const matches = skills.filter(skill => `${skill.name} ${skill.description ?? ''}`.toLowerCase().includes(filter))
  const search = zh ? '搜索技能' : 'Search skills'
  return <>
    <input type="search" aria-label={search} placeholder={search} value={query} onChange={e => setQuery(e.target.value)} className="h-9 w-full border-b border-[var(--color-border)] bg-transparent px-2 outline-none focus:border-[var(--color-brand)]" />
    <div className="max-h-[min(300px,45vh)] overflow-y-auto">
      {!matches.length && <div role="status" className="p-3">{zh ? '暂无匹配技能' : 'No matching skills'}</div>}
      {matches.map(skill => {
        const name = skill.name.replace(/^\//, '')
        const active = selected.includes(name)
        return <button data-result key={skill.name} type="button" aria-pressed={active} disabled={disabled} title={skill.description} className={`${row} ${active ? 'bg-[var(--color-primary-fixed)] text-[var(--color-brand)]' : ''}`} onClick={() => onToggle(name)}>
          <span className="material-symbols-outlined text-[16px]">{active ? 'check_box' : 'check_box_outline_blank'}</span>
          <span className="max-w-[65%] truncate">{skill.name}</span>
          <span className="min-w-0 flex-1 truncate text-xs text-[var(--color-text-secondary)]">{skill.description}</span>
        </button>
      })}
    </div>
    <div className="border-t border-[var(--color-border)] pt-1">
      <button type="button" className={row} onClick={onImport}><span className="material-symbols-outlined text-[16px]">upload_file</span>{zh ? '导入技能' : 'Import skills'}</button>
      <button type="button" className={row} onClick={() => { close(); useSkillStore.getState().clearSelection(); openPage('skills') }}><span className="material-symbols-outlined text-[16px]">settings</span>{zh ? '管理技能' : 'Manage skills'}</button>
    </div>
  </>
}

export function ComposerSkillImport({ onClose, onInstalled }: { onClose: () => void; onInstalled: (skills: ComposerSkill[]) => void }) {
  const zh = useSettingsStore(s => s.locale).startsWith('zh')
  const [report, setReport] = useState<SkillStageReport | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const root = useRef<HTMLDivElement>(null)
  useEffect(() => {
    root.current?.querySelector('button')?.focus()
    return () => { if (report) void packagesApi.discard(report.stagingId).catch(() => {}) }
  }, [report])
  const choose = async () => {
    setBusy(true)
    setError('')
    try {
      const title = zh ? '选择技能文件' : 'Choose skill file'
      if (canUseNativeDialogs()) {
        const [path] = await pickFiles(title, [{ name: 'Skill', extensions: ['zip', 'md'] }])
        if (path) setReport(await skillsApi.stage({ path }))
      } else {
        const [file] = await chooseBrowserFiles('.zip,.md', false)
        if (file) setReport(await skillsApi.stageArchive(file))
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally { setBusy(false) }
  }
  const install = async () => {
    if (!report || !report.audits.length) return
    setBusy(true)
    try {
      const { results } = await skillsApi.installStaged(report.stagingId, report.audits.map(a => a.relativePath), 'rename')
      const installed = results.filter(item => ['installed', 'renamed'].includes(item.status))
      const failures = results.filter(item => !installed.includes(item))
      if (installed.length) {
        onInstalled(installed.map(item => ({ name: item.name, description: report.audits.find(a => a.relativePath === item.source)?.description })))
        void useSkillStore.getState().fetchSkills()
        useUIStore.getState().addToast({ type: 'success', message: zh ? `已导入 ${installed.length} 个技能` : `Imported ${installed.length} skills` })
      }
      setReport(null)
      if (failures.length) setError(failures.map(item => `${item.name}: ${item.error || item.status}`).join('\n'))
      else onClose()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally { setBusy(false) }
  }
  return <Modal open title={zh ? '导入技能' : 'Import skills'} onClose={() => { if (!busy) onClose() }}>
    <div ref={root} className="space-y-2 text-sm">
      {report ? <>
        {report.audits.map(item => <div key={item.relativePath} className="break-words rounded-lg border border-[var(--color-border)] p-2">
          <strong>{item.name}</strong> · {item.filesScanned} {zh ? '个文件' : 'files'}
          <p>{item.description}</p>
          {item.exists && <p>{zh ? '同名技能将自动重命名' : 'Existing name will be renamed'}</p>}
          {!item.clean && <p role="alert" className="text-[var(--color-error)]">{zh ? '发现风险' : 'Review risks'}: {item.findings.join(' · ')}</p>}
        </div>)}
        {!report.audits.length && <div role="alert">{zh ? '未找到技能' : 'No skills found'}</div>}
        <button type="button" disabled={busy} className={row} onClick={() => setReport(null)}>{zh ? '重新选择' : 'Choose another file'}</button>
        <button type="button" disabled={busy || !report.audits.length} className={row} onClick={() => void install()}>{zh ? '确认安装' : 'Confirm installation'}</button>
      </> : <button type="button" className={row} disabled={busy} onClick={() => void choose()}>{zh ? '选择技能文件 (.zip / .md)' : 'Choose skill file (.zip / .md)'}</button>}
      {busy && <div role="status">{zh ? '正在处理…' : 'Processing…'}</div>}
      {error && <div role="alert" className="whitespace-pre-wrap text-[var(--color-error)]">{error}</div>}
    </div>
  </Modal>
}
