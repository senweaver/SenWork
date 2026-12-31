// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation, type TranslationKey } from '../../i18n'
import { useAnchoredDropdown } from '../../hooks/useAnchoredDropdown'
import { useProviderStore } from '../../stores/providerStore'
import { DRAFT_RUNTIME_SELECTION_KEY, useSessionRuntimeStore } from '../../stores/sessionRuntimeStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useUIStore } from '../../stores/uiStore'
import type { SavedProvider } from '../../types/provider'
import type { RuntimeSelection } from '../../types/runtime'
import type { EffortLevel, ModelInfo } from '../../types/settings'
import { isValidRuntimeSelection, persistRuntimeSelection, resolveEffectiveRuntimeSelection } from '../../utils/runtimeSelection'
import { syncRuntimeSelectionToBackend } from '../../utils/runtimeSync'
import { enabledProviderModelIds } from '../../utils/providerModels'
import { DEFAULT_MODEL_TYPE, buildModelTypeLookup, modelMatchesType, modelTypeLabelKey, modelTypesForId } from '../../utils/modelTypes'
import { resolveDraftRuntimeSelection } from './draftRuntimeSelection'

type ProviderChoice = {
  providerId: string
  providerName: string
  isDefault: boolean
  models: ModelInfo[]
  provider: SavedProvider
}

type Props = {
  value?: string
  onChange?: (modelId: string) => void
  runtimeKey?: string
  disabled?: boolean
  requiredType?: string
  modelPool?: ModelInfo[]
}

function buildProviderModels(provider: SavedProvider, requiredType: string): ModelInfo[] {
  return enabledProviderModelIds(provider).filter(id => modelTypesForId(provider, id).some(type => type === requiredType)).map((id) => ({
    id,
    name: id,
    description: '',
    context: '',
  }))
}

function buildProviderChoices(
  providers: SavedProvider[],
  activeId: string | null,
  requiredType: string,
): ProviderChoice[] {

  return providers
    .map((provider) => ({
      provider,
      providerId: provider.id,
      providerName: provider.name,
      isDefault: activeId === provider.id,
      models: buildProviderModels(provider, requiredType),
    }))
    .filter((choice) => choice.models.length > 0)
}

function resolveDefaultRuntimeSelection(
  runtimeKey: string,
  activeId: string | null,
  activeProviderName: string | null,
  providers: SavedProvider[],
  currentModelId: string | undefined,
): RuntimeSelection | null {
  const preferredProviderId = activeId ?? (
    activeProviderName
      ? providers.find((provider) => provider.name === activeProviderName)?.id ?? null
      : null
  )
  if (runtimeKey === DRAFT_RUNTIME_SELECTION_KEY) {
    return resolveDraftRuntimeSelection(providers, preferredProviderId, currentModelId)
  }
  return resolveEffectiveRuntimeSelection(
    runtimeKey,
    providers,
    preferredProviderId,
    currentModelId,
  )
}

export function ModelSelector({
  value,
  onChange,
  runtimeKey,
  disabled = false,
  requiredType = DEFAULT_MODEL_TYPE,
  modelPool,
}: Props = {}) {
  const t = useTranslation()
  const storeModel = useSettingsStore((s) => s.currentModel)
  const availableModels = useSettingsStore((s) => s.availableModels)
  const effortLevel = useSettingsStore((s) => s.effortLevel)
  const activeProviderName = useSettingsStore((s) => s.activeProviderName)
  const setModel = useSettingsStore((s) => s.setModel)
  const setEffort = useSettingsStore((s) => s.setEffort)
  const providers = useProviderStore((s) => s.providers)
  const activeId = useProviderStore((s) => s.activeId)
  const providersLoading = useProviderStore((s) => s.isLoading)
  const fetchProviders = useProviderStore((s) => s.fetchProviders)
  const runtimeSelection = useSessionRuntimeStore((state) =>
    runtimeKey ? state.selections[runtimeKey] : undefined,
  )
  const [open, setOpen] = useState(false)
  const { triggerRef, menuRef, style, portalTarget } = useAnchoredDropdown<HTMLButtonElement>(
    open,
    () => setOpen(false),
    { estimatedHeight: 420, align: 'right', overflow: 'hidden', minVisible: 160 },
  )
  const requestedProvidersRef = useRef(false)

  const EFFORT_OPTIONS: { value: EffortLevel; label: string }[] = [
    { value: 'low', label: t('settings.general.effort.low') },
    { value: 'medium', label: t('settings.general.effort.medium') },
    { value: 'high', label: t('settings.general.effort.high') },
    { value: 'max', label: t('settings.general.effort.max') },
  ]

  const isControlled = value !== undefined
  const isRuntimeScoped = !isControlled && runtimeKey !== undefined

  useEffect(() => {
    if (!isRuntimeScoped || providersLoading || requestedProvidersRef.current) return
    requestedProvidersRef.current = true
    void fetchProviders()
  }, [fetchProviders, isRuntimeScoped, providersLoading])

  const typeLookup = useMemo(() => buildModelTypeLookup(providers), [providers])

  const typeLabel = (id: string) => (typeLookup.get(id) ?? [DEFAULT_MODEL_TYPE])
    .map(type => t(modelTypeLabelKey(type) as TranslationKey)).join(', ')

  const providerChoices = useMemo(
    () => buildProviderChoices(providers, activeId, requiredType),
    [activeId, providers, requiredType],
  )

  const baseModels = isControlled && modelPool ? modelPool : availableModels

  const filteredAvailableModels = useMemo(
    () =>
      baseModels.filter((model) =>
        modelMatchesType(typeLookup, model.id, requiredType),
      ),
    [baseModels, typeLookup, requiredType],
  )

  const controlledValue = isControlled ? (value ?? '').trim() : ''
  const controlledIsAuto =
    isControlled && (controlledValue === '' || controlledValue.toLowerCase() === 'auto')

  const selectedModel = isControlled
    ? baseModels.find((model) => model.id === value) || null
    : storeModel

  const validRuntimeSelection = useMemo(() => {
    if (!isRuntimeScoped) return null
    return isValidRuntimeSelection(runtimeSelection, providers) ? runtimeSelection : null
  }, [isRuntimeScoped, runtimeSelection, providers])

  useEffect(() => {
    if (!isRuntimeScoped || !runtimeKey) return
    if (providersLoading) return
    if (providers.length === 0) return
    if (!runtimeSelection) return
    if (!isValidRuntimeSelection(runtimeSelection, providers)) {
      useSessionRuntimeStore.getState().clearSelection(runtimeKey)
    }
  }, [isRuntimeScoped, runtimeKey, providersLoading, providers, runtimeSelection])

  const activeRuntimeSelection = isRuntimeScoped && runtimeKey
    ? validRuntimeSelection ?? resolveDefaultRuntimeSelection(
      runtimeKey,
      activeId,
      activeProviderName,
      providers,
      storeModel?.id,
    )
    : null

  const selectedProviderChoice = activeRuntimeSelection
    ? providerChoices.find((choice) => choice.providerId === activeRuntimeSelection.providerId) ?? null
    : null

  const selectedRuntimeModel = activeRuntimeSelection
    ? selectedProviderChoice?.models.find((model) => model.id === activeRuntimeSelection.modelId)
      ?? {
        id: activeRuntimeSelection.modelId,
        name: activeRuntimeSelection.modelId,
        description: '',
        context: '',
      }
    : null

  const noConfiguredModels = isControlled
    ? false
    : isRuntimeScoped
      ? providerChoices.length === 0
      : filteredAvailableModels.length === 0
  const buttonModelLabel = noConfiguredModels
    ? t('model.unconfiguredPlaceholder')
    : isControlled
      ? controlledIsAuto
        ? t('model.autoDefault')
        : selectedModel?.name ?? controlledValue
      : isRuntimeScoped
        ? selectedRuntimeModel?.name ?? t('model.selectModel')
        : selectedModel?.name ?? t('model.selectModel')
  const buttonProviderLabel = noConfiguredModels
    ? null
    : isRuntimeScoped
      ? selectedProviderChoice?.providerName ?? null
      : null
  const buttonDisabled = disabled
  const renderRow = (key: string, label: string, checked: boolean, select: () => void, source?: string, title?: string) => (
    <button type="button" key={key} role="menuitemradio" aria-checked={checked} title={title ?? label}
      onClick={select} className="sw-menu-item flex h-9 w-full items-center gap-2 rounded-lg px-2 text-left text-[13px] hover:bg-neutral-500/10 focus-visible:bg-neutral-500/10">
      <span aria-hidden="true" className="material-symbols-outlined text-[16px]">{key === 'auto' ? 'auto_awesome' : 'memory'}</span>
      <span className="min-w-0 flex-1 truncate">{label}</span>
      {source && <span className="max-w-[35%] truncate text-xs text-[var(--color-text-tertiary)]">{source}</span>}
      <span aria-hidden="true" className="material-symbols-outlined w-4 text-[16px]">{checked && 'check'}</span>
    </button>
  )

  const handleRuntimeSelect = (selection: RuntimeSelection) => {
    if (!runtimeKey) return
    persistRuntimeSelection(runtimeKey, selection)
    const scopedSessionId = runtimeKey !== DRAFT_RUNTIME_SELECTION_KEY ? runtimeKey : null
    syncRuntimeSelectionToBackend(selection, scopedSessionId, scopedSessionId === null).catch(() => {
      useUIStore.getState().addToast({
        type: 'warning',
        message: t('runtime.syncFailed'),
        duration: 6000,
      })
    })
    setOpen(false)
  }

  return (
    <div className="relative">
      <button
        ref={triggerRef}
        onClick={() => !buttonDisabled && setOpen(!open)}
        disabled={buttonDisabled}
        title={noConfiguredModels ? t('model.unconfiguredPlaceholder') : [buttonModelLabel, buttonProviderLabel].filter(Boolean).join(' · ')}
        type="button"
        aria-expanded={open}
        aria-haspopup="menu"
        className="flex h-8 min-w-0 max-w-full items-center gap-1.5 rounded-lg px-2 text-sm hover:bg-neutral-500/10 focus-visible:outline-2 disabled:opacity-50 sm:max-w-[15rem]"
      >
        <span className="material-symbols-outlined shrink-0 text-[16px]" aria-hidden="true">memory</span>
        <span className="min-w-0 truncate text-[0.8125rem] font-medium text-[var(--color-text-primary)]" title={[buttonModelLabel, buttonProviderLabel].filter(Boolean).join(' · ')}>
          {buttonModelLabel}
        </span>
        <span className="material-symbols-outlined flex-shrink-0 text-[12px]">expand_more</span>
      </button>

      {open && style && createPortal(
        <div
          ref={menuRef}
          role="menu"
          className="sw-menu flex w-[340px] flex-col [&_button:focus-visible]:outline-2 [&_button:focus-visible]:-outline-offset-2"
          style={style}
        >
          <div data-menu-scroll className="min-h-0 max-h-[360px] overflow-y-auto p-1">
            {isControlled && renderRow('auto', t('model.autoDefault'), controlledIsAuto, () => {
              onChange?.('auto')
              setOpen(false)
            })}
            {noConfiguredModels && <div className="p-4 text-center text-xs text-[var(--color-text-tertiary)]">{t('model.unconfiguredPlaceholder')}</div>}
            {isRuntimeScoped ? providerChoices.flatMap(choice => choice.models.map(model => renderRow(
              `${choice.providerId}:${model.id}`, model.name,
              activeRuntimeSelection?.providerId === choice.providerId && activeRuntimeSelection.modelId === model.id,
              () => handleRuntimeSelect({ providerId: choice.providerId, modelId: model.id }),
              providerChoices.length > 1 ? choice.providerName : undefined,
              [model.name, choice.providerName, choice.isDefault && t('settings.providers.default'), modelTypesForId(choice.provider, model.id).map(type => t(modelTypeLabelKey(type) as TranslationKey)).join(', ')].filter(Boolean).join(' · '),
            ))) : filteredAvailableModels.map(model => renderRow(
              `model:${model.id}`, model.name || model.id, model.id === selectedModel?.id,
              () => {
                if (isControlled) onChange?.(model.id)
                else void setModel(model.id)
                setOpen(false)
              }, undefined, [model.name, model.id, model.description, typeLabel(model.id)].filter(Boolean).join(' · '),
            ))}
          </div>

          {!isControlled && !isRuntimeScoped && (
            <div className="border-t border-[var(--color-border)] p-2">
              <div className="mb-1.5 px-1 text-[10px] font-bold uppercase tracking-widest text-[var(--color-outline)]">
                {t('model.effort')}
              </div>
              <div className="grid grid-cols-4 gap-1">
                {EFFORT_OPTIONS.map((opt) => {
                  const isSelected = opt.value === effortLevel
                  return (
                    <button
                      key={opt.value}
                      onClick={() => {
                        void setEffort(opt.value)
                        setOpen(false)
                      }}
                      title={opt.label}
                      className={`
                        rounded-lg py-1.5 text-center text-xs font-semibold transition-colors
                        ${isSelected
                          ? 'bg-[var(--color-brand)] text-[var(--color-on-primary)]'
                          : 'bg-[var(--color-surface-container-high)] text-[var(--color-text-secondary)] hover:bg-[var(--color-surface-hover)]'
                        }
                      `}
                    >
                      {opt.label}
                    </button>
                  )
                })}
              </div>
            </div>
          )}
          <div className="shrink-0 border-t border-[var(--color-border)] p-1">
            <button type="button" role="menuitem" className="sw-menu-item flex h-9 w-full items-center gap-2 rounded-lg px-2 text-[13px] hover:bg-neutral-500/10"
              onClick={() => {
                setOpen(false)
                useUIStore.getState().openSettingsOverlay('providers')
              }}>
              <span aria-hidden="true" className="material-symbols-outlined text-[16px]">settings</span>
              {t('model.configuration')}
            </button>
          </div>
        </div>,
        portalTarget,
      )}
    </div>
  )
}
