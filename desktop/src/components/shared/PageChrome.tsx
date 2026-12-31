// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { ReactNode } from 'react'
import { useTranslation } from '../../i18n'

export function PageHeader({
  icon,
  iconColor,
  title,
  subtitle,
  actions,
  onBack,
}: {
  icon: string
  iconColor?: string
  title: string
  subtitle?: string
  actions?: ReactNode
  onBack?: () => void
}) {
  const t = useTranslation()
  return (
    <div className="flex flex-shrink-0 flex-wrap items-center gap-3 px-6 pb-4 pt-5">
      {onBack && (
        <button
          type="button"
          onClick={onBack}
          title={t('common.back')}
          aria-label={t('common.back')}
          className="flex h-8 w-8 items-center justify-center rounded-lg text-[var(--color-text-tertiary)] hover:bg-[var(--color-surface-hover)] hover:text-[var(--color-text-primary)]"
        >
          <span className="material-symbols-outlined text-[18px]">arrow_back</span>
        </button>
      )}
      <span
        className="flex h-9 w-9 flex-shrink-0 items-center justify-center rounded-xl"
        style={
          iconColor
            ? { backgroundColor: iconColor, color: '#fff' }
            : { backgroundColor: 'var(--color-surface-container-high)', color: 'var(--color-text-secondary)' }
        }
      >
        <span className="material-symbols-outlined text-[20px]">{icon}</span>
      </span>
      <div className="min-w-0 flex-[1_1_12rem]">
        <h1 className="truncate text-base font-bold text-[var(--color-text-primary)]">{title}</h1>
        {subtitle && (
          <p className="truncate text-[13px] text-[var(--color-text-tertiary)]" title={subtitle}>
            {subtitle}
          </p>
        )}
      </div>
      {actions && <div className="flex min-w-0 max-w-full flex-wrap items-center gap-2">{actions}</div>}
    </div>
  )
}

export function EmptyState({
  icon,
  title,
  hint,
  action,
}: {
  icon: string
  title: string
  hint?: string
  action?: ReactNode
}) {
  return (
    <div className="flex flex-col items-center justify-center rounded-2xl border border-dashed border-[var(--color-border)] bg-[var(--color-surface-container-low)] px-6 py-14 text-center">
      <span className="material-symbols-outlined mb-2 text-[36px] text-[var(--color-text-tertiary)]">{icon}</span>
      <p className="text-sm font-medium text-[var(--color-text-secondary)]">{title}</p>
      {hint && <p className="mt-1 max-w-md text-[13px] text-[var(--color-text-tertiary)]">{hint}</p>}
      {action && <div className="mt-4">{action}</div>}
    </div>
  )
}

export function LoadingState() {
  return (
    <div className="flex flex-1 items-center justify-center py-16">
      <div className="h-6 w-6 animate-spin rounded-full border-2 border-[var(--color-brand)] border-t-transparent" />
    </div>
  )
}

export function SearchInput({
  value,
  onChange,
  placeholder,
  className = '',
}: {
  value: string
  onChange: (value: string) => void
  placeholder: string
  className?: string
}) {
  return (
    <div className={`relative min-w-0 max-w-full ${className}`}>
      <span className="material-symbols-outlined pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-[16px] text-[var(--color-text-tertiary)]">
        search
      </span>
      <input
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        className="h-9 w-full rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] pl-8 pr-2.5 text-sm text-[var(--color-text-primary)] outline-none placeholder:text-[var(--color-text-tertiary)] focus:border-[var(--color-border-focus)]"
      />
    </div>
  )
}

export const INPUT_CLASS =
  'w-full rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] min-h-9 px-2.5 py-1.5 text-sm text-[var(--color-text-primary)] outline-none placeholder:text-[var(--color-text-tertiary)] focus:border-[var(--color-border-focus)]'

export function FormField({
  label,
  hint,
  group = false,
  children,
}: {
  label: string
  hint?: string
  group?: boolean
  children: ReactNode
}) {
  const Wrapper = group ? 'div' : 'label'
  return (
    <Wrapper className="block min-w-0" role={group ? 'group' : undefined} aria-label={group ? label : undefined}>
      <span className="mb-1 block text-[13px] font-medium text-[var(--color-text-secondary)]">{label}</span>
      {children}
      {hint && <span className="mt-1 block text-[13px] text-[var(--color-text-tertiary)]">{hint}</span>}
    </Wrapper>
  )
}

export function SectionTitle({ children, actions }: { children: ReactNode; actions?: ReactNode }) {
  return (
    <div className="mb-2 flex items-center gap-2">
      <h3 className="min-w-0 flex-1 truncate text-[13px] font-semibold tracking-wide text-[var(--color-outline)]">
        {children}
      </h3>
      {actions}
    </div>
  )
}

export function SideCard({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="rounded-xl border border-[var(--color-border)] bg-[var(--color-surface)] p-3">
      <SectionTitle>{title}</SectionTitle>
      {children}
    </section>
  )
}

export function ToggleChip({
  active,
  onClick,
  disabled = false,
  children,
}: {
  active: boolean
  onClick: () => void
  disabled?: boolean
  children: ReactNode
}) {
  return (
    <button
      type="button"
      aria-pressed={active}
      disabled={disabled}
      onClick={onClick}
      className={`inline-flex min-h-8 max-w-full items-center gap-1 rounded-full border px-2.5 py-0.5 text-[13px] transition-colors disabled:cursor-not-allowed disabled:opacity-45 ${
        active
          ? 'border-[var(--color-brand)]/40 bg-[var(--color-primary-fixed)] text-[var(--color-brand)]'
          : 'border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
      }`}
    >
      <span className="truncate">{children}</span>
    </button>
  )
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T
  options: Array<{ id: T; label: string; icon?: string; disabled?: boolean }>
  onChange: (value: T) => void
  label?: string
}) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex flex-wrap rounded-lg bg-[var(--color-surface-container-high)] p-0.5">
      {options.map((option) => {
        const active = option.id === value
        return (
          <button
            key={option.id}
            type="button"
            role="radio"
            aria-checked={active}
            disabled={option.disabled}
            onClick={() => onChange(option.id)}
            className={`inline-flex min-h-8 items-center gap-1 rounded-md px-2.5 py-1 text-[13px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-45 ${
              active
                ? 'bg-[var(--color-surface)] text-[var(--color-text-primary)] shadow-sm'
                : 'text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]'
            }`}
          >
            {option.icon && <span className="material-symbols-outlined text-[14px]">{option.icon}</span>}
            {option.label}
          </button>
        )
      })}
    </div>
  )
}

export function ErrorBanner({ message }: { message: string }) {
  return (
    <div className="rounded-lg border border-[var(--color-error)]/20 bg-[var(--color-error)]/5 px-3 py-2 text-[13px] text-[var(--color-error)] [overflow-wrap:anywhere]">
      {message}
    </div>
  )
}

export function FilterChip({
  active,
  onClick,
  children,
}: {
  active: boolean
  onClick: () => void
  children: ReactNode
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`inline-flex min-h-8 items-center gap-1 rounded-full border px-3 py-1 text-[13px] transition-colors ${
        active
          ? 'border-[var(--color-brand)]/40 bg-[var(--color-primary-fixed)] font-medium text-[var(--color-brand)]'
          : 'border-[var(--color-border)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
      }`}
    >
      {children}
    </button>
  )
}
