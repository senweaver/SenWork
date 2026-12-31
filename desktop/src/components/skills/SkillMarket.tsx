import { useRef, useState } from 'react'
import { skillsApi, type SkillMarketItem, type SkillStageReport } from '../../api/skills'
import { Button } from '../shared/Button'
import { EmptyState, ErrorBanner, SearchInput } from '../shared/PageChrome'
import { Modal } from '../shared/Modal'
import { useTranslation } from '../../i18n'
import { normalizeSkillIdentity } from '../../utils/skillIdentity'
import { SkillMarketIcon } from './SkillMarketIcon'

type Props = {
  query: string
  onQueryChange: (value: string) => void
  category: string
  categories: Array<{ slug: string; name?: string }>
  onCategoryChange: (value: string) => void
  sort: string
  onSortChange: (value: string) => void
  items: SkillMarketItem[]
  installedSlugs: ReadonlySet<string>
  loading: boolean
  error: string | null
  nextCursor: string | null
  onRetry: () => void
  onLoadMore: () => void
  onStage: (report: SkillStageReport) => void
}

function formatCount(value?: number | null): string | null {
  if (typeof value !== 'number' || !Number.isFinite(value)) return null
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(1)}M`
  if (value >= 1_000) return `${(value / 1_000).toFixed(1)}K`
  return String(value)
}

function marketInstallKey(item: Pick<SkillMarketItem, 'slug' | 'ownerHandle' | 'owner'>): string {
  return `${item.ownerHandle || item.owner || ''}:${item.slug}`
}

export function SkillMarket({
  query,
  onQueryChange,
  category,
  categories,
  onCategoryChange,
  sort,
  onSortChange,
  items,
  installedSlugs,
  loading,
  error,
  nextCursor,
  onRetry,
  onLoadMore,
  onStage,
}: Props) {
  const t = useTranslation()
  const [detail, setDetail] = useState<SkillMarketItem | null>(null)
  const [detailLoading, setDetailLoading] = useState(false)
  const [detailError, setDetailError] = useState<string | null>(null)
  const [detailReadme, setDetailReadme] = useState('')
  const [installingKey, setInstallingKey] = useState<string | null>(null)
  const [installError, setInstallError] = useState<string | null>(null)
  const installingRef = useRef<string | null>(null)
  const isInstalled = (item: Pick<SkillMarketItem, 'slug' | 'displayName'>) =>
    installedSlugs.has(normalizeSkillIdentity(item.slug)) ||
    (!!item.displayName && installedSlugs.has(normalizeSkillIdentity(item.displayName)))

  const openDetail = async (item: SkillMarketItem) => {
    setDetail(item)
    setDetailLoading(true)
    setDetailError(null)
    try {
      const result = await skillsApi.marketDetail(item.slug, item.ownerHandle || item.owner)
      const full = result.detail
      const details = [full.summary, full.description, full.readme]
        .filter((value): value is string => typeof value === 'string' && value.trim().length > 0)
        .join('\\n\\n')
      const fresh = result.item
      setDetail({
        ...item,
        ...fresh,
        icon: fresh.icon ?? item.icon,
        iconProxy: fresh.iconProxy ?? item.iconProxy,
        iconName: fresh.iconName ?? item.iconName,
        ownerImage: fresh.ownerImage ?? item.ownerImage,
        ownerImageProxy: fresh.ownerImageProxy ?? item.ownerImageProxy,
        summary: details || fresh.summary || item.summary,
      })
      setDetailReadme(typeof full.readme === 'string' ? full.readme : '')
    } catch (err) {
      setDetailError(err instanceof Error ? err.message : String(err))
    } finally {
      setDetailLoading(false)
    }
  }

  const install = async (item: SkillMarketItem) => {
    if (installingRef.current !== null) return
    const key = marketInstallKey(item)
    installingRef.current = key
    setInstallingKey(key)
    setInstallError(null)
    try {
      onStage(await skillsApi.stageMarket(item.slug, item.version ?? undefined, item.ownerHandle || item.owner))
      setDetail(null)
    } catch (err) {
      setInstallError(err instanceof Error ? err.message : String(err))
    } finally {
      installingRef.current = null
      setInstallingKey(null)
    }
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-2">
        <SearchInput value={query} onChange={onQueryChange} placeholder={t('skills.market.search')} className="w-72" />
        <select className="h-9 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-3 text-xs text-[var(--color-text-secondary)]" value={category} onChange={(event) => onCategoryChange(event.target.value)} aria-label={t('skills.market.category')}>
          <option value="">{t('skills.market.allCategories')}</option>
          {categories.map((item) => <option key={item.slug} value={item.slug}>{item.name || item.slug}</option>)}
        </select>
        <select className="h-9 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] px-3 text-xs text-[var(--color-text-secondary)]" aria-label={t('skills.market.sort')} value={sort} onChange={(event) => onSortChange(event.target.value)}>
          <option value="recommended">{t('skills.market.sortRecommended')}</option>
          <option value="downloads">{t('skills.market.sortDownloads')}</option>
          <option value="updated">{t('skills.market.sortUpdated')}</option>
        </select>
        <span className="text-xs text-[var(--color-text-tertiary)]">{t('skills.market.source')}</span>
        <a
          href="https://clawhub.ai/skills"
          target="_blank"
          rel="noreferrer"
          className="text-xs text-[var(--color-brand)] hover:underline"
        >
          clawhub.ai
        </a>
      </div>
      {error && (
        <ErrorBanner message={error} />
      )}
      {installError && <ErrorBanner message={installError} />}
      {loading && items.length === 0 && (
        <div className="flex justify-center py-16">
          <div className="h-6 w-6 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
        </div>
      )}
      {!loading && !error && items.length === 0 && (
        <EmptyState
          icon="storefront"
          title={query.trim() ? t('skills.market.noMatch') : t('skills.market.empty')}
          hint={query.trim() ? t('skills.market.noMatchHint') : t('skills.market.emptyHint')}
          action={error ? undefined : <Button variant="secondary" size="sm" onClick={onRetry}>{t('common.retry')}</Button>}
        />
      )}
      {items.length > 0 && (
        <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
          {items.map((item) => {
            const downloads = formatCount(item.downloads)
            const stars = formatCount(item.stars)
            return (
              <article
                key={`${item.ownerHandle || item.owner}:${item.slug}`}
                className="group flex min-h-[180px] flex-col rounded-2xl border border-[var(--color-border)] bg-[var(--color-surface)] p-4 transition-colors hover:border-[var(--color-border-focus)] hover:bg-[var(--color-surface-hover)]"
              >
                <button type="button" className="min-w-0 text-left" onClick={() => void openDetail(item)}>
                  <div className="flex items-start gap-3">
                    <SkillMarketIcon item={item} />
                    <div className="min-w-0 flex-1">
                      <h3 className="truncate text-sm font-semibold text-[var(--color-text-primary)]">{item.displayName || item.slug}</h3>
                      <p className="mt-0.5 truncate text-[11px] text-[var(--color-text-tertiary)]">{item.owner} · {item.slug}</p>
                    </div>
                  </div>
                  <p className="mt-3 line-clamp-3 text-xs leading-5 text-[var(--color-text-secondary)]">{item.summary || t('skills.market.noDescription')}</p>
                </button>
                <div className="mt-auto flex items-center justify-between gap-2 pt-4 text-[11px] text-[var(--color-text-tertiary)]">
                  <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
                    {item.version && <span>v{item.version}</span>}
                    {downloads && <span>{t('skills.market.downloads', { count: downloads })}</span>}
                    {stars && <span>{t('skills.market.stars', { count: stars })}</span>}
                  </div>
                  <Button
                    size="sm"
                    variant={isInstalled(item) ? 'secondary' : 'primary'}
                    loading={installingKey === marketInstallKey(item)}
                    disabled={isInstalled(item)}
                    onClick={() => void install(item)}
                  >
                    {isInstalled(item) ? t('skills.market.installed') : t('skills.market.install')}
                  </Button>
                </div>
              </article>
            )
          })}
        </div>
      )}
      {nextCursor && (
        <div className="flex justify-center">
          <Button variant="secondary" size="sm" loading={loading} onClick={onLoadMore}>{t('skills.market.loadMore')}</Button>
        </div>
      )}
      <Modal open={detail !== null} onClose={() => setDetail(null)} title={detail?.displayName || detail?.slug} width={620}>
        {detail && (
          <div className="space-y-4">
            {detailLoading && <p className="text-xs text-[var(--color-text-tertiary)]">{t('common.loading')}</p>}
            {detailError && <ErrorBanner message={detailError} />}
            <div className="flex items-center gap-3">
              <SkillMarketIcon item={detail} size="lg" />
              <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--color-text-tertiary)]">
                <span>{detail.owner}</span>
                <span>{detail.slug}</span>
                {detail.version && <span>v{detail.version}</span>}
              </div>
            </div>
            <p className="whitespace-pre-wrap text-sm leading-6 text-[var(--color-text-secondary)]">{detailReadme || detail.summary || t('skills.market.noDescription')}</p>
            {detail.categories.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {detail.categories.map((category) => <span key={category} className="rounded-full bg-[var(--color-surface-container-high)] px-2 py-1 text-[11px] text-[var(--color-text-secondary)]">{category}</span>)}
              </div>
            )}
            <a href={detail.url} target="_blank" rel="noreferrer" className="text-xs text-[var(--color-brand)] hover:underline">{t('skills.market.openMarket')}</a>
            <div className="flex justify-end">
              <Button variant={isInstalled(detail) ? 'secondary' : 'primary'} loading={installingKey === marketInstallKey(detail)} disabled={isInstalled(detail)} onClick={() => void install(detail)}>{isInstalled(detail) ? t('skills.market.installed') : t('skills.market.install')}</Button>
            </div>
          </div>
        )}
      </Modal>
    </div>
  )
}
