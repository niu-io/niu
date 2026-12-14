import { useEffect, useMemo, useRef, useState } from 'react';
import { IconCheck as Check, IconFlask as FlaskConical, IconSearch as Search, IconX as X } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia } from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import ProviderLogo from '@/components/ProviderLogo';
import { disambiguatedCatalogTitle, modelIdentity } from '@/lib/providers';
import type { Model } from '@/shell/dashboard-context';
import { useLocale as useUILocale } from '@/shell/ui-locale';

export type ModelRateDetails = {
  unitLabel: string | null;
  rateLine: string | null;
  fullLine: string | null;
};

type PlaygroundModelPickerDialogProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initialMode: 'switch' | 'compare';
  onCloseRestoreFocus: (event: Event) => void;
  usableModels: string[];
  selectedModels: string[];
  maxModels: number;
  unverifiedModels: string[];
  catalogModels?: Model[];
  rateDetailsForModel: (alias: string) => ModelRateDetails;
  modelsLoading: boolean;
  modelsError: string;
  query: string;
  onQueryChange: (query: string) => void;
  category: string;
  onCategoryChange: (category: string) => void;
  onSelectSingleModel: (model: string) => void;
  onApplyComparison: (models: string[]) => void;
};

export default function PlaygroundModelPickerDialog({
  open,
  onOpenChange,
  initialMode,
  onCloseRestoreFocus,
  usableModels,
  selectedModels,
  maxModels,
  unverifiedModels,
  catalogModels,
  rateDetailsForModel,
  modelsLoading,
  modelsError,
  query,
  onQueryChange,
  category,
  onCategoryChange,
  onSelectSingleModel,
  onApplyComparison,
}: PlaygroundModelPickerDialogProps) {
  const { t: uiT, format: uiF } = useUILocale();
  const [mode, setMode] = useState<'switch' | 'compare'>(initialMode);
  const [draftCompareModels, setDraftCompareModels] = useState<string[]>(selectedModels);
  const canCompare = usableModels.length >= 2 && maxModels >= 2;

  useEffect(() => {
    if (!open) return;
    const nextMode = initialMode === 'compare' && canCompare ? 'compare' : 'switch';
    setMode(nextMode);
    const seed = selectedModels.filter(model => usableModels.includes(model));
    setDraftCompareModels(seed.length > 0 ? seed : usableModels.slice(0, 1));
  }, [open, initialMode, canCompare]);

  const modelCategories = useMemo(() => {
    const coding = usableModels.filter(model =>
      /(?:^|[\/_ .-])(?:code|coder|codex|codestral|devstral|starcoder)(?:$|[\/_ .:-])/i.test(model),
    );
    const reasoning = usableModels.filter(model =>
      /reason|thinking|deepseek-r1|qwq|(?:^|[\/_ .-])o[134](?:$|[\/_ .:-])/i.test(model),
    );
    return [
      { id: 'all', label: 'All models', models: usableModels },
      ...(coding.length >= 2 ? [{ id: 'coding', label: 'Coding', models: coding }] : []),
      ...(reasoning.length >= 2 ? [{ id: 'reasoning', label: 'Reasoning', models: reasoning }] : []),
    ];
  }, [usableModels]);

  const activeCategory = modelCategories.find(item => item.id === category) ?? modelCategories[0];

  const matchedModels = useMemo(() => {
    const normalized = query.trim().toLowerCase();
    const source = normalized ? usableModels : activeCategory?.models ?? usableModels;
    if (!normalized) return source;
    return source.filter(model => {
      if (model.toLowerCase().includes(normalized)) return true;
      const modelObj = catalogModels?.find(item => item.id === model) ?? { id: model };
      return disambiguatedCatalogTitle(modelObj, catalogModels ?? []).toLowerCase().includes(normalized);
    });
  }, [usableModels, query, activeCategory, catalogModels]);

  const uniformUnitLabel = useMemo(() => {
    const priced = matchedModels
      .map(model => rateDetailsForModel(model))
      .filter(details => Boolean(details.fullLine));
    if (priced.length === 0) return null;
    const firstUnit = priced[0].unitLabel;
    if (!firstUnit) return null;
    return priced.every(details => details.unitLabel === firstUnit) ? firstUnit : null;
  }, [matchedModels, rateDetailsForModel]);

  const listRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);

  const currentSelectionLabel = useMemo(() => {
    const names = selectedModels
      .map(model => {
        const modelObj = catalogModels?.find(item => item.id === model) ?? { id: model };
        return disambiguatedCatalogTitle(modelObj, catalogModels ?? []);
      })
      .filter(Boolean);
    return names.join(' · ');
  }, [selectedModels, catalogModels]);

  useEffect(() => {
    if (listRef.current) listRef.current.scrollTop = 0;
  }, [query, category, open, mode]);

  const showSearch = mode === 'switch' ? usableModels.length >= 2 : usableModels.length > 4;

  function enterCompareMode() {
    if (!canCompare) return;
    const seed = selectedModels.filter(model => usableModels.includes(model));
    setDraftCompareModels(seed.length > 0 ? seed : usableModels.slice(0, 1));
    onQueryChange('');
    setMode('compare');
  }

  function toggleDraftCompareModel(model: string) {
    setDraftCompareModels(current => {
      if (current.includes(model)) {
        // Never allow removing the last remaining model.
        if (current.length <= 1) return current;
        return current.filter(item => item !== model);
      }
      if (current.length >= maxModels) return current;
      return [...current, model];
    });
  }

  const compareConfirmLabel =
    draftCompareModels.length === 2
      ? uiT('Use these 2 models', '使用这两个模型')
      : draftCompareModels.length > 2
        ? uiF('Use these {0} models', [draftCompareModels.length])
        : uiT('Use these 2 models', '使用这两个模型');

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        className="niu-modal playground-model-dialog"
        showCloseButton={false}
        onCloseAutoFocus={event => {
          onCloseRestoreFocus(event);
        }}
      >
        <DialogHeader className="niu-modal-heading flex-row text-left playground-model-dialog-header">
          <div className="min-w-0 space-y-1">
            <DialogTitle>
              {mode === 'compare'
                ? uiT('Compare models', '对比模型')
                : uiT('Switch model', '切换模型')}
            </DialogTitle>
            {mode === 'compare' ? (
              <DialogDescription>
                {uiT(
                  'The same message is sent separately to each selected model, and each model is billed separately.',
                  '同一条消息会分别发送给所选模型，每个模型单独计费。',
                )}
              </DialogDescription>
            ) : (
              <DialogDescription className="sr-only">
                {uiT('Switch model', '切换模型')}
              </DialogDescription>
            )}
          </div>
          <DialogClose className="niu-modal-close" aria-label={uiT('Close dialog')}>
            <X size={18} />
          </DialogClose>
        </DialogHeader>

        <div className="playground-model-picker">
          {(showSearch || modelCategories.length > 1 || uniformUnitLabel) && (
            <div className="playground-model-controls">
              {showSearch && (
                <div className="playground-model-search">
                  <Search size={16} aria-hidden="true" className="playground-model-search-icon" />
                  <Label htmlFor="playground-model-search-input" className="sr-only">
                    {uiT('Search models')}
                  </Label>
                  <Input
                    ref={searchInputRef}
                    id="playground-model-search-input"
                    type="search"
                    data-has-clear-button="true"
                    autoFocus
                    value={query}
                    onChange={event => onQueryChange(event.target.value)}
                    placeholder={uiT('Search models', '搜索模型')}
                    className={query ? 'pl-9 pr-8' : 'pl-9'}
                  />
                  {query && (
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-xs"
                      data-search-clear="true"
                      className="playground-model-search-clear"
                      aria-label={uiT('Clear search')}
                      onClick={() => onQueryChange('')}
                    >
                      <X size={14} />
                    </Button>
                  )}
                </div>
              )}

              {modelCategories.length > 1 && (
                <Tabs
                  value={activeCategory?.id}
                  onValueChange={value => {
                    onCategoryChange(value);
                    onQueryChange('');
                  }}
                >
                  <TabsList className="playground-model-categories" aria-label={uiT('Model categories')}>
                    {modelCategories.map(item => (
                      <TabsTrigger key={item.id} value={item.id} className="playground-model-category">
                        {uiT(item.label)}
                        <span>{item.models.length}</span>
                      </TabsTrigger>
                    ))}
                  </TabsList>
                </Tabs>
              )}

              {uniformUnitLabel && matchedModels.length > 0 && (
                <p className="text-xs text-muted-foreground">{uniformUnitLabel}</p>
              )}
            </div>
          )}

          <div ref={listRef} className="playground-model-picker-list">
            {mode === 'switch'
              ? matchedModels.map(model => {
                  const selected = selectedModels.length === 1 && selectedModels[0] === model;
                  const modelObj = catalogModels?.find(item => item.id === model) ?? { id: model };
                  const displayTitle = disambiguatedCatalogTitle(modelObj, catalogModels ?? []);
                  const details = rateDetailsForModel(model);
                  const rate = uniformUnitLabel ? details.rateLine : details.fullLine;
                  const unverified = unverifiedModels.includes(model);
                  return (
                    <Button
                      key={model}
                      type="button"
                      variant="ghost"
                      className="playground-model-picker-option"
                      aria-pressed={selected}
                      onClick={() => {
                        onSelectSingleModel(model);
                        onOpenChange(false);
                      }}
                    >
                      <ProviderLogo provider={modelIdentity(modelObj)} size="small" />
                      <span className="playground-model-option-body">
                        <span className="playground-model-option-title">
                          {displayTitle}
                          {displayTitle !== model && <span className="sr-only"> {model}</span>}
                        </span>
                        {(rate || unverified) && (
                          <span className="playground-model-option-meta tabular-nums">
                            {rate && <span>{rate}</span>}
                            {rate && unverified && <span aria-hidden="true">·</span>}
                            {unverified && (
                              <span className="playground-model-option-unverified">
                                {uiT('Chat support unverified')}
                              </span>
                            )}
                          </span>
                        )}
                      </span>
                      <span className="playground-model-option-check" aria-hidden="true">
                        {selected && <Check size={16} />}
                      </span>
                    </Button>
                  );
                })
              : matchedModels.map(model => {
                  const checked = draftCompareModels.includes(model);
                  const isLastRemaining = checked && draftCompareModels.length <= 1;
                  const atLimit = !checked && draftCompareModels.length >= maxModels;
                  const disabled = isLastRemaining || atLimit;
                  const modelObj = catalogModels?.find(item => item.id === model) ?? { id: model };
                  const displayTitle = disambiguatedCatalogTitle(modelObj, catalogModels ?? []);
                  const details = rateDetailsForModel(model);
                  const rate = uniformUnitLabel ? details.rateLine : details.fullLine;
                  const unverified = unverifiedModels.includes(model);
                  const checkboxId = `playground-compare-${model.replace(/[^a-zA-Z0-9_-]/g, '_')}`;
                  return (
                    <label
                      key={model}
                      htmlFor={checkboxId}
                      className={`playground-model-picker-option ${disabled ? 'opacity-60 cursor-not-allowed' : ''}`}
                    >
                      <Checkbox
                        id={checkboxId}
                        checked={checked}
                        disabled={disabled}
                        onCheckedChange={() => toggleDraftCompareModel(model)}
                      />
                      <ProviderLogo provider={modelIdentity(modelObj)} size="small" />
                      <span className="playground-model-option-body">
                        <span className="playground-model-option-title">
                          {displayTitle}
                          {displayTitle !== model && <span className="sr-only"> {model}</span>}
                        </span>
                        {(rate || unverified) && (
                          <span className="playground-model-option-meta tabular-nums">
                            {rate && <span>{rate}</span>}
                            {rate && unverified && <span aria-hidden="true">·</span>}
                            {unverified && (
                              <span className="playground-model-option-unverified">
                                {uiT('Chat support unverified')}
                              </span>
                            )}
                          </span>
                        )}
                      </span>
                    </label>
                  );
                })}
            {matchedModels.length === 0 &&
              (modelsLoading ? (
                <p className="model-no-results">{uiT('Loading models…')}</p>
              ) : modelsError ? (
                <Empty className="model-no-results min-h-32 border-0 bg-transparent">
                  <EmptyHeader>
                    <EmptyMedia variant="icon">
                      <FlaskConical size={18} aria-hidden="true" />
                    </EmptyMedia>
                    <EmptyDescription>{uiT('Model catalog unavailable.')}</EmptyDescription>
                  </EmptyHeader>
                </Empty>
              ) : (
                <div className="space-y-3 px-2 py-4 text-left" role="status">
                  <div className="space-y-1">
                    <p className="text-sm font-semibold text-foreground">
                      {uiT('No matching model found', '没有找到这个模型')}
                    </p>
                    {currentSelectionLabel && (
                      <p className="text-xs text-muted-foreground">
                        {uiF('Still using {0}', [currentSelectionLabel])}
                      </p>
                    )}
                  </div>
                  {query.trim() && (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() => {
                        onQueryChange('');
                        requestAnimationFrame(() => searchInputRef.current?.focus());
                      }}
                    >
                      {uiT('Show all models', '显示全部模型')}
                    </Button>
                  )}
                </div>
              ))}
          </div>

          {mode === 'switch' ? (
            canCompare && !(matchedModels.length === 0 && query.trim()) && (
              <div className="playground-model-dialog-footer">
                <Button type="button" variant="ghost" size="sm" onClick={enterCompareMode}>
                  {uiT('Compare models', '对比模型')}
                </Button>
              </div>
            )
          ) : (
            <div className="playground-model-dialog-footer justify-end">
              <div className="flex items-center gap-2">
                <Button type="button" variant="outline" size="sm" onClick={() => onOpenChange(false)}>
                  {uiT('Cancel', '取消')}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  disabled={draftCompareModels.length < 2}
                  onClick={() => {
                    onApplyComparison(draftCompareModels);
                    onOpenChange(false);
                  }}
                >
                  {compareConfirmLabel}
                </Button>
              </div>
            </div>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
