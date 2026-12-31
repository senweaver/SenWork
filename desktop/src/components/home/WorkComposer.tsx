import { useEffect, useState, type ReactNode } from 'react'
import { readPromptTemplate, type TemplateItem } from '../../api/templateLibrary'
import { TemplateCover } from '../templateLibrary/TemplateCover'
import { libraryApi, type LibraryItem } from '../../api/library'
import { useLibraryFileUrl } from '../library/LibraryThumb'
import { openPage } from '../../lib/navigation'
import { useTranslation } from '../../i18n'
import { fillComposer } from '../../lib/composerBus'
import { buildMediaDirective } from '../../lib/mediaDirective'
import { useSettingsStore } from '../../stores/settingsStore'
import { useTemplateLibraryStore } from '../../stores/templateLibraryStore'
import { useUIStore } from '../../stores/uiStore'
import { useWorkTopicStore, type WorkTopicId } from '../../stores/workTopicStore'

type Localized = readonly [zh: string, en: string]
type Suggestion = readonly [title: Localized, prompt: Localized]
type Topic = readonly [icon: string, title: Localized, suggestions: readonly Suggestion[]]

const topics: readonly Topic[] = [
  ['description', ['文档', 'Docs'], [
    [['整理会议纪要', 'Meeting minutes'], ['根据附件或粘贴的会议记录整理纪要。先概括会议目的，再按议题列出已确认的决定和未决问题。用表格列出行动项、负责人和截止时间；未提及的信息标为「待确认」，不要自行推断。', 'Turn the attached or pasted notes into minutes. Summarize the meeting purpose, then list decisions and open questions by topic. Put action items, owners and deadlines in a table. Mark missing details as unconfirmed.']],
    [['撰写项目周报', 'Project weekly report'], ['根据现有材料写一份面向项目相关方的周报。开头用三句话概括进展；按已完成、进行中、风险与依赖、下周计划组织正文。尽可能关联材料中的交付物和指标，缺失信息用占位符，不虚构成果。', 'Draft a weekly report for project stakeholders. Start with a three-sentence summary, then cover completed work, work in progress, risks and dependencies, and next week’s plan. Tie claims to supplied deliverables or metrics and use placeholders for gaps.']],
    [['对比两版合同', 'Compare contract drafts'], ['对比提供的两版合同，按条款编号列出新增、删除和修改。表格包含旧版摘录、新版摘录、变化说明和待确认问题；优先标出付款、期限、责任和退出条款。区分原文与解读，不作法律结论。', 'Compare the two contract drafts by clause. Table additions, removals and edits with old and new excerpts, implications and open questions. Prioritize payment, term, liability and exit clauses. Separate source text from interpretation; do not give legal conclusions.']],
    [['起草项目通知', 'Draft a project announcement'], ['把提供的背景整理为一封简明的项目通知，包含标题、变更原因、影响范围、生效时间、需要采取的行动和联系渠道。先给正式邮件版，再给适合团队群发布的简短版；未知内容用占位符。', 'Turn the supplied background into a project announcement with a subject, reason, scope, effective date, required actions and a contact. Provide an email and a shorter team-chat version. Use placeholders for unknown details.']],
  ]],
  ['analytics', ['数据分析', 'Data analysis'], [
    [['检查数据质量', 'Audit data quality'], ['检查附件表格的字段类型、缺失值、重复记录和异常值。逐项给出数量、比例、代表样例和修复建议，说明检测口径。不要修改原始数据；最后按影响程度列出清洗优先级。', 'Audit the spreadsheet for column types, missing values, duplicates and outliers. Report counts, rates, examples and suggested fixes with detection rules. Leave the source unchanged and rank cleanup steps by impact.']],
    [['分析渠道销售变化', 'Analyze sales by channel'], ['按月份和渠道汇总销售额，比较环比及有可比数据时的同比。用表格标出各渠道的变化和贡献，建议一张趋势图与一张贡献分解图。区分观察和可能原因，注明口径、缺失数据及不可比项。', 'Aggregate sales by month and channel; compare month over month and year over year where comparable. Table each channel’s change and contribution and recommend trend and contribution charts. Separate observations from hypotheses and state limitations.']],
    [['制作留存分组表', 'Build a retention cohort table'], ['以注册月份划分用户分组，先说明活跃定义和留存分母，再制作各月份的留存矩阵；有数据时同时给出样本数。区分尚未观察到的月份和零留存，最后总结趋势与限制。', 'Group users by signup month. Define activity and the retention denominator, then build a monthly retention matrix with cohort sizes where available. Distinguish not-yet-observed months from zero retention and summarize trends and limitations.']],
    [['设计业务指标看板', 'Design a KPI dashboard'], ['根据现有数据和业务目标设计指标看板。给出核心指标、计算公式、数据字段、推荐图表及筛选维度，并说明每一项支持什么决策。缺少数据的指标单独列出，不生成虚假数值。', 'Design a KPI dashboard from the available data and business goals. List metrics, formulas, source columns, charts, filters and the decision each supports. Flag metrics without data rather than inventing values.']],
  ]],
  ['code', ['代码', 'Code'], [
    [['梳理代码库结构', 'Map repository structure'], ['阅读当前工作区，定位启动入口、主要模块、配置和运行命令。以文件路径为依据解释一条典型请求从入口到结果的数据流，列出关键依赖和阅读顺序。不确定的部分明确标注，不修改文件。', 'Inspect the workspace for entry points, modules, configuration and run commands. Trace one representative request end to end with file paths, then list key dependencies and a reading order. Flag uncertainty and leave files unchanged.']],
    [['定位报错并拟定修复', 'Diagnose an error'], ['根据提供的日志定位触发条件和相关调用链，区分直接原因、根因和待验证假设。用文件路径说明依据，给出最小修复范围与验证步骤；在修改前先说明会影响哪些行为。', 'Trace the supplied error to its trigger and call chain. Separate the immediate cause, root cause and hypotheses. Cite paths, propose the smallest fix and verification steps, and explain affected behavior before editing.']],
    [['审查近期代码改动', 'Review recent code changes'], ['审查指定文件或变更，重点找数据边界、并发、状态恢复、兼容性和性能问题。按影响排序，每项给出文件位置、触发条件、影响和建议；明确区分已确认问题和推测，不直接编辑。', 'Review the specified files or changes for data boundaries, concurrency, state recovery, compatibility and performance. Rank findings with file locations, triggers, impact and fixes. Distinguish confirmed issues from hypotheses and do not edit.']],
    [['制定功能实施计划', 'Plan a feature'], ['把我的功能描述整理为可实施计划。先查找现有接入点和可复用组件，再列出数据流、改动文件、边界条件以及静态和手动验收项。对未确定的需求单独提问，确认前不修改代码。', 'Turn my feature description into an implementation plan. Identify existing integration points and reusable components, then list data flow, files, edge cases and static and manual acceptance checks. Ask about unclear requirements before editing.']],
  ]],
  ['design_services', ['UI/UX', 'UI/UX'], []],
  ['perm_media', ['图片视频', 'Image & video'], []],
  ['account_balance', ['金融', 'Finance'], [
    [['阅读财报关键指标', 'Analyze financial statements'], ['根据提供的财报拆解收入、利润率、经营现金流和资本开支，统一报告期与货币单位。逐项标明出处，区分经常性与一次性因素，指出会计口径差异和缺失项，不给出投资结论。', 'Analyze revenue, margins, operating cash flow and capex from the supplied statements. Align periods and currencies, cite sources, distinguish recurring from one-off effects and flag gaps. Do not give investment conclusions.']],
    [['分析预算执行差异', 'Analyze budget variances'], ['按科目比较附件中的预算与实际支出，展示差额、差异率和主要贡献项。注明期间、单位及零预算的处理方式，区分有材料支持的原因与待核实项，并列出跟进建议。', 'Compare budget and actual spending by account. Report absolute and percentage variances and key contributors, with periods, units and handling of zero budgets. Separate supported causes from open questions and propose follow-up actions.']],
    [['做现金流情景测算', 'Model cash flow scenarios'], ['基于给定期初余额、收入、回款周期和成本构建基准、乐观和保守三种现金流情景。按期列出净流量和期末余额，标注假设及公式，说明哪两个变量最影响结果；缺失数据不自行填入。', 'Model baseline, upside and downside cash flow from the supplied opening balance, revenue, collection timing and costs. Show periodic net flows and ending balances, document formulas and assumptions, and identify the two most sensitive variables.']],
    [['梳理应收账款风险', 'Review receivables risk'], ['依据应收明细按未到期、逾期 1–30 天、31–60 天和更久分组。列出各组金额、占比及集中度，说明计算日期和缺失值，并提出核对或跟进顺序，不虚构客户信息。', 'Bucket receivables by current, 1–30, 31–60 and over 60 days past due. Show balance, share and concentration by bucket, state the as-of date and gaps, and prioritize follow-up without inventing customer information.']],
  ]],
  ['slideshow', ['PPT', 'PPT'], [
    [['制作十页成果汇报', 'Create a ten-slide results deck'], ['根据附件制作一份十页的成果汇报 PPT，面向【听众】。依次安排封面、核心结论、目标、工作进展、关键项目、量化成果、案例、风险与复盘、后续路线图和行动建议。每页只讲一个结论，给出标题、2–4 个要点和适合的图表或版式；采用统一的商务配色，缺失数据标为【待补充】，不编造。', 'Create a ten-slide results deck for [audience] using the supplied material. Include a cover, takeaways, goals, progress, key projects, metrics, case study, risks and lessons, roadmap and next actions. Give each slide one takeaway, a title, two to four bullets and a suitable visual. Use a consistent business palette and mark missing figures.']],
    [['设计产品发布演示', 'Design a product launch deck'], ['为【产品】制作发布会演示文稿。以目标用户的痛点开场，串联产品方案、差异化价值、核心功能、演示步骤、可信证据和下一步行动。逐页给标题、画面建议及讲稿要点；演示数据和案例仅使用已提供的信息。', 'Build a launch deck for [product]. Open with the audience’s problem, then connect the solution, differentiation, features, demo, evidence and next steps. Provide slide titles, visual directions and speaker notes. Use only supplied data and examples.']],
    [['制作管理层季度复盘', 'Build an executive review deck'], ['将季度材料整理为管理层演示文稿，先用一页概括业绩、主要风险和需要决策的事项，再覆盖目标对比、关键变化、原因、资源需求与下季度计划。每页附简短讲稿，所有数据标注口径和来源。', 'Turn quarterly materials into an executive deck. Start with one slide on performance, risks and decisions, then cover goals versus actuals, key changes, drivers, resource needs and next-quarter plans. Add brief speaker notes and cite metric definitions and sources.']],
    [['制作项目启动汇报', 'Prepare a project kickoff deck'], ['为【项目】制作启动会 PPT，包含背景、成功标准、范围内外、里程碑、角色分工、依赖与风险，以及会上需要确认的决定。用时间线和职责表呈现关键信息，并附一页会后行动清单。', 'Prepare a kickoff deck for [project] covering context, success criteria, in and out of scope, milestones, roles, dependencies, risks and decisions. Use a timeline and responsibility matrix, and finish with post-meeting actions.']],
  ]],
  ['travel_explore', ['深度研究', 'Deep research'], [
    [['建立研究证据清单', 'Build a research evidence map'], ['围绕【研究主题】先拆解核心问题和资料范围，再按问题列出证据、来源、日期及可靠性。区分事实、推断和争议，遇到互相矛盾的来源时并列说明，最后给出尚未验证的问题和下一步检索方向。', 'Break [research topic] into questions and define the scope. Map evidence to each question with sources, dates and reliability. Separate facts, inferences and disputes, document conflicting sources, and list open questions and next searches.']],
    [['制作竞品对比报告', 'Compare competitors'], ['比较【竞品名单】的定位、目标用户、功能和定价。使用统一维度制作对比表，逐项标注来源、查询日期和适用地区；公开资料未确认的内容写明未核实。总结差异和进一步调查方向。', 'Compare [competitors] on positioning, audience, capabilities and pricing. Use consistent dimensions and record sources, dates and regions. Mark unverified information and summarize differences and follow-up questions.']],
    [['综合阅读多篇文献', 'Synthesize multiple papers'], ['阅读所附文献，整理每篇的研究问题、样本、方法、核心结果和局限。用对照表展示一致与分歧，解释分歧可能来自哪些方法差异。引用原文页码或章节，无法定位的材料不作确定结论。', 'Extract questions, samples, methods, findings and limitations from the supplied papers. Table agreements and disagreements and relate differences to methodology. Cite pages or sections and avoid firm claims where sources cannot be located.']],
    [['撰写调研决策简报', 'Write a research decision brief'], ['针对【决策问题】写一份简报：先列可选方案与评价标准，再总结支持和反对每个方案的证据，注明来源和时效。分别给出结论、关键不确定性和下一步验证，不把假设写成事实。', 'Write a brief for [decision]. State options and criteria, then summarize evidence for and against each option with sources and dates. Separate conclusions, uncertainties and next validation steps; do not turn assumptions into facts.']],
  ]],
]

const width = 'mx-auto w-full max-w-[832px] px-4 @[560px]:px-8'

export function WorkComposer({ work, composer }: { work: boolean; composer: ReactNode }) {
  const zh = useSettingsStore(s => s.locale === 'zh')
  const language = zh ? 0 : 1
  const [active, setTopic] = useState(() => {
    const stored = useWorkTopicStore.getState().topic
    return Math.max(0, topics.findIndex(([icon]) => icon === stored))
  })
  const [icon, topicTitle, suggestions] = topics[active]!
  const topicId: WorkTopicId = icon === 'design_services' || icon === 'perm_media' ? icon : 'other'

  useEffect(() => {
    useWorkTopicStore.getState().setTopic(topicId)
  }, [topicId])

  return <div className="mt-5">
    {work && <div className={`${width} mb-3 flex flex-wrap justify-center gap-1.5`}>
      {topics.map(([icon, label], index) => (
        <button type="button" key={icon} aria-pressed={index === active} onClick={() => setTopic(index)}
          className="inline-flex min-h-8 items-center gap-1 rounded-full border border-[var(--color-border)] bg-[var(--color-surface)] px-2.5 py-1.5 text-[13px] font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)] aria-pressed:border-transparent aria-pressed:bg-[var(--color-text-primary)] aria-pressed:text-[var(--color-surface)]">
          <span aria-hidden className="material-symbols-outlined text-[16px]">{icon}</span>{label[language]}
        </button>
      ))}
    </div>}
    <div>{composer}</div>
    {work && <div className={`${width} mb-6 space-y-3`}>
      {topicId !== 'other' ? <MediaIdeas key={topicId} topicId={topicId} /> : (
        <section className="space-y-1">
          <h2 className="mb-2 text-xs font-semibold text-[var(--color-text-tertiary)]">{topicTitle[language]} · {zh ? '推荐建议' : 'Suggestions'}</h2>
          {suggestions.map(([title, prompt]) => (
            <button type="button" key={title[0]} onClick={() => fillComposer(prompt[language])} className="group flex min-h-9 w-fit max-w-full items-center gap-2 rounded-full border border-[var(--color-border)] bg-[var(--color-surface)] px-3 py-1.5 text-left text-sm text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]">
              <span aria-hidden className="material-symbols-outlined text-[17px] text-[var(--color-text-tertiary)]">lightbulb</span>
              <span className="min-w-0 flex-1">{title[language]}</span>
              <span aria-hidden className="material-symbols-outlined text-[16px] text-[var(--color-text-tertiary)] group-hover:text-[var(--color-brand)]">north_west</span>
            </button>
          ))}
        </section>
      )}
    </div>}
  </div>
}

function MediaIdeas({ topicId }: { topicId: Exclude<WorkTopicId, 'other'> }) {
  const zh = useSettingsStore(s => s.locale === 'zh')
  const t = useTranslation()
  const { catalog, load, loading, error } = useTemplateLibraryStore()
  const [assets, setAssets] = useState<LibraryItem[]>([])
  const video = topicId === 'perm_media'
  const surface = video ? 'video' : 'image'
  const items = catalog?.promptTemplates
    .filter(item => item.kind === 'prompt-template' && (item.surface || 'image') === surface)
    .slice(0, video ? 4 : 8) ?? []

  useEffect(() => {
    if (!useTemplateLibraryStore.getState().catalog && !useTemplateLibraryStore.getState().loading) void load()
    let active = true
    void libraryApi.items({ kind: surface, sort: 'recent', limit: video ? 2 : 4 }).then(result => {
      if (active) setAssets(result.items.filter(item => item.exists && item.kind === surface))
    }).catch(() => {
      if (active) setAssets([])
    })
    return () => { active = false }
  }, [load, surface, video])

  async function apply(item: TemplateItem) {
    try {
      const prompt = (await readPromptTemplate(item)).trim()
      if (useWorkTopicStore.getState().topic !== topicId) return
      if (!prompt) throw new Error(t('templateLibrary.toast.error'))
      fillComposer(prompt, {
        hiddenPrompt: buildMediaDirective(topicId, prompt, surface) ?? undefined,
      })
    } catch (err) {
      useUIStore.getState().addToast({ type: 'error', message: err instanceof Error ? err.message : String(err) })
    }
  }

  return <>
    <div className="flex flex-wrap items-center justify-end gap-2 text-sm font-medium text-[var(--color-brand)]">
      <button type="button" onClick={() => useUIStore.getState().openTemplateLibrary()} className="hover:underline">{t('templateLibrary.title')}</button>
    </div>
    {error && <button type="button" onClick={() => void load()} className="text-sm text-[var(--color-error)]">{error} · {t('common.retry')}</button>}
    {loading && <p role="status" className="text-sm text-[var(--color-text-secondary)]">{t('common.loading')}</p>}
    {(items.length > 0 || assets.length > 0) && (
      <section>
        <h2 className="mb-2 text-sm font-semibold text-[var(--color-text-primary)]">{video ? (zh ? '视频灵感' : 'Video ideas') : (zh ? '设计灵感' : 'Design ideas')}</h2>
        <div className={video ? 'grid gap-3 @[460px]:grid-cols-2' : 'grid grid-cols-2 gap-3 @[460px]:grid-cols-3 @[660px]:grid-cols-4'}>
          {assets.map(item => <LocalAssetCard key={`asset:${item.id}`} item={item} />)}
          {items.map(item => <button type="button" key={`template:${item.id}`} onClick={() => void apply(item)} className="group min-w-0 overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] text-left transition-colors hover:border-[var(--color-brand)]">
            <span className={`relative block overflow-hidden ${video ? 'aspect-video' : 'aspect-[3/4]'}`}>
              <TemplateCover item={item} layout={video ? 'landscape' : 'portrait'} />
              <span aria-hidden className="material-symbols-outlined absolute bottom-3 left-3 rounded-full bg-[var(--color-surface)] p-1.5 text-[18px]">{video ? 'movie' : 'palette'}</span>
            </span>
            <span className="block truncate p-2.5 text-sm font-medium text-[var(--color-text-primary)]">{item.name}</span>
          </button>)}
        </div>
      </section>
    )}
  </>
}

function LocalAssetCard({ item }: { item: LibraryItem }) {
  const t = useTranslation()
  const url = useLibraryFileUrl(item.id)
  const video = item.kind === 'video'
  const [failedUrl, setFailedUrl] = useState<string | null>(null)
  return <button type="button" onClick={() => openPage('library', item.id)} className="group min-w-0 overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] text-left hover:border-[var(--color-brand)]">
    <span className={`relative flex items-center justify-center bg-[var(--color-surface-container-low)] text-[var(--color-text-secondary)] ${video ? 'aspect-video' : 'aspect-[3/4]'}`}>
      {url && url !== failedUrl ? (video
        ? <video muted playsInline preload="metadata" src={url} onError={() => setFailedUrl(url)} className="absolute inset-0 h-full w-full object-cover" />
        : <img src={url} alt="" loading="lazy" onError={() => setFailedUrl(url)} className="absolute inset-0 h-full w-full object-cover" />)
        : <span aria-hidden className="material-symbols-outlined text-2xl">{video ? 'movie' : 'image'}</span>}
    </span>
    <span className="block truncate px-2.5 pt-2 text-sm font-medium text-[var(--color-text-primary)]">{item.title}</span>
    <span className="block px-2.5 pb-2 text-xs text-[var(--color-text-tertiary)]">{t('studio.openLibrary')}</span>
  </button>
}
