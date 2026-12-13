import { useEffect, useMemo, useRef, useState } from 'react';
import { IconCheck, IconChevronDown, IconExternalLink, IconSparkles } from '@tabler/icons-react';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { amountFromNanos, formatExactUnitAtoms } from '@/lib/money';
import type { ProviderConnection } from '@/features/providers/api';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import {
  convertCurrencyNanosToCreditAtoms,
  matchOfficialReferencePrice,
  type MatchedOfficialReferencePrice,
  type OfficialReferenceCatalog,
} from './official-reference-prices';
import {
  activateProviderModel,
  fetchUnitBillingPlatformInfo,
  hasEnabledPoolKey,
  type UnitBillingPlatformInfo,
} from './provider-model-actions';
import type { ResolvedModelRow } from './ProviderModelsTable';
import {
  applyDiscountNanos,
  formatPer1MShort,
  parseDiscountPercent,
  parsePer1MAmountToNanos,
} from './upstream-pricing';

type MarkupPreset = '100' | '110' | '120' | '130';

const MARKUP_PRESETS: Array<{ value: MarkupPreset; labelEn: string; labelZh: string }> = [
  { value: '100', labelEn: '1.0x (match reference)', labelZh: '1.0x（按参考标准价）' },
  { value: '110', labelEn: '+10% markup', labelZh: '加价 10%' },
  { value: '120', labelEn: '+20% markup', labelZh: '加价 20%' },
  { value: '130', labelEn: '+30% markup', labelZh: '加价 30%' },
];

type DraftRow = {
  alias: string;
  upstreamModel: string;
  selected: boolean;
  input: string;
  output: string;
  cachedInput: string;
  cacheWriteInput: string;
  reasoningOutput: string;
  reference: MatchedOfficialReferencePrice | null;
  currencyMismatch: boolean;
};

function buildInitialDrafts(
  rows: ResolvedModelRow[],
  catalog: OfficialReferenceCatalog | null,
  currency: string,
): DraftRow[] {
  return rows.map(row => {
    const upstreamModel = row.primary?.model.upstream_model ?? row.alias;
    const reference = matchOfficialReferencePrice({
      catalog,
      alias: row.alias,
      upstreamModel,
      platformCurrency: currency,
    });
    const currencyMatches = Boolean(reference && (!currency || reference.currency === currency));
    const input = row.stdInputNanos
      ? amountFromNanos(row.stdInputNanos)
      : currencyMatches && reference
        ? reference.input
        : '';
    const output = row.stdOutputNanos
      ? amountFromNanos(row.stdOutputNanos)
      : currencyMatches && reference
        ? reference.output
        : '';
    const cachedInput = row.stdCachedNanos
      ? amountFromNanos(row.stdCachedNanos)
      : currencyMatches && reference?.cachedInput
        ? reference.cachedInput
        : '';
    const cacheWriteInput = row.stdCacheWriteNanos
      ? amountFromNanos(row.stdCacheWriteNanos)
      : currencyMatches && reference?.cacheWriteInput
        ? reference.cacheWriteInput
        : '';
    const reasoningOutput = row.stdReasoningOutputNanos
      ? amountFromNanos(row.stdReasoningOutputNanos)
      : currencyMatches && reference?.reasoningOutput
        ? reference.reasoningOutput
        : '';
    return {
      alias: row.alias,
      upstreamModel,
      selected: Boolean(input && output),
      input,
      output,
      cachedInput,
      cacheWriteInput,
      reasoningOutput,
      reference,
      currencyMismatch: Boolean(reference && currency && reference.currency !== currency),
    };
  });
}

export function BatchOfficialPricingDialog({
  open,
  inline = false,
  token,
  providerId,
  currency,
  defaultDiscountPercent,
  catalog,
  rows,
  connections,
  openerRef,
  onClose,
  onPublished,
}: {
  open: boolean;
  inline?: boolean;
  token: string;
  providerId: string;
  currency: string;
  defaultDiscountPercent: number;
  catalog: OfficialReferenceCatalog | null;
  rows: ResolvedModelRow[];
  connections: ProviderConnection[];
  openerRef?: React.RefObject<HTMLElement | null>;
  onClose: () => void;
  onPublished: (summary: { published: number; creditsPublished: number }) => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const internalOpenerRef = useRef<HTMLElement | null>(
    typeof document !== 'undefined' && document.activeElement instanceof HTMLElement ? document.activeElement : null,
  );
  const candidateRows = useMemo(
    () =>
      rows.filter(row => {
        const isMedia =
          row.offer?.rate_kind === 'media' ||
          row.routes.some(r => Boolean(r.model.capabilities?.video_schema));
        if (isMedia) return false;
        return row.routes.some(r => hasEnabledPoolKey(r.connection, connections));
      }),
    [rows, connections],
  );
  const rowByAlias = useMemo(() => {
    const map = new Map<string, ResolvedModelRow>();
    for (const row of candidateRows) map.set(row.alias, row);
    return map;
  }, [candidateRows]);

  const [drafts, setDrafts] = useState<DraftRow[]>(() => buildInitialDrafts(candidateRows, catalog, currency));
  const [markupPreset, setMarkupPreset] = useState<MarkupPreset>('100');
  const [discountInput, setDiscountInput] = useState(() => String(defaultDiscountPercent || 100));
  const [onlyUnpriced, setOnlyUnpriced] = useState(() => candidateRows.some(r => !r.isActive));
  const [unitInfo, setUnitInfo] = useState<UnitBillingPlatformInfo | null>(null);
  const [creditsPerCurrency, setCreditsPerCurrency] = useState('100');
  const [publishing, setPublishing] = useState(false);
  const [progressText, setProgressText] = useState('');
  const [error, setError] = useState('');

  useEffect(() => {
    if (!open || !token) return;
    const controller = new AbortController();
    void fetchUnitBillingPlatformInfo(token, controller.signal).then(info => {
      if (!controller.signal.aborted) setUnitInfo(info);
    });
    return () => controller.abort();
  }, [open, token]);

  const creditsModeActive = Boolean(unitInfo?.billingMode === 'credits' && unitInfo.definition);
  const markupPercent = Number(markupPreset);
  const discountPercent = parseDiscountPercent(discountInput);

  const visibleDrafts = useMemo(() => {
    if (!onlyUnpriced) return drafts;
    return drafts.filter(d => !rowByAlias.get(d.alias)?.isActive);
  }, [drafts, onlyUnpriced, rowByAlias]);

  const selectedPublishable = useMemo(() => {
    return visibleDrafts.filter(d => {
      if (!d.selected) return false;
      const inputNanos = parsePer1MAmountToNanos(d.input);
      const outputNanos = parsePer1MAmountToNanos(d.output);
      return inputNanos !== null && outputNanos !== null;
    });
  }, [visibleDrafts]);

  const matchedReferenceCount = useMemo(
    () => visibleDrafts.filter(d => d.reference !== null && !d.currencyMismatch).length,
    [visibleDrafts],
  );

  function updateDraft(alias: string, patch: Partial<DraftRow>) {
    setDrafts(prev => prev.map(item => (item.alias === alias ? { ...item, ...patch } : item)));
    setError('');
  }

  function selectAllMatched() {
    const visibleSet = new Set(visibleDrafts.map(d => d.alias));
    setDrafts(prev =>
      prev.map(item => {
        if (!visibleSet.has(item.alias)) return item;
        const hasValid = parsePer1MAmountToNanos(item.input) !== null && parsePer1MAmountToNanos(item.output) !== null;
        return { ...item, selected: hasValid };
      }),
    );
  }

  function clearSelection() {
    const visibleSet = new Set(visibleDrafts.map(d => d.alias));
    setDrafts(prev => prev.map(item => (visibleSet.has(item.alias) ? { ...item, selected: false } : item)));
  }

  async function handlePublish() {
    if (publishing || selectedPublishable.length === 0) return;
    if (!currency) {
      setError(uiT('Configure the platform currency in Settings first.', '请先在平台设置中配置计费币种。'));
      return;
    }
    if (discountPercent === null) {
      setError(uiT('Enter a valid purchase discount percentage (0.1 to 1000).', '请填写有效的采购折扣百分比（0.1 至 1000）。'));
      return;
    }
    if (creditsModeActive && unitInfo?.definition) {
      const sample = convertCurrencyNanosToCreditAtoms('1000000000', creditsPerCurrency, unitInfo.definition.atomsPerUnit);
      if (!sample) {
        setError(uiT('Enter a valid positive Credits per currency conversion rate.', '请填写有效的正数额度换算倍率。'));
        return;
      }
    }

    setPublishing(true);
    setError('');
    let published = 0;
    let creditsPublished = 0;
    const failures: string[] = [];
    let currentUnitRevision = unitInfo?.revision ?? '';
    const unitDef = unitInfo?.definition ?? null;

    try {
      for (let idx = 0; idx < selectedPublishable.length; idx += 1) {
        const draft = selectedPublishable[idx];
        const row = rowByAlias.get(draft.alias);
        if (!row) continue;
        setProgressText(uiF('Publishing {0}/{1}: {2}…', [idx + 1, selectedPublishable.length, draft.upstreamModel]));

        const baseInputNanos = parsePer1MAmountToNanos(draft.input);
        const baseOutputNanos = parsePer1MAmountToNanos(draft.output);
        const baseCachedNanos = draft.cachedInput.trim() ? parsePer1MAmountToNanos(draft.cachedInput) : null;
        const baseCacheWriteNanos = draft.cacheWriteInput.trim() ? parsePer1MAmountToNanos(draft.cacheWriteInput) : null;
        const baseReasoningNanos = draft.reasoningOutput.trim() ? parsePer1MAmountToNanos(draft.reasoningOutput) : null;
        if (!baseInputNanos || !baseOutputNanos) continue;

        const sellInputNanos = applyDiscountNanos(baseInputNanos, markupPercent);
        const sellOutputNanos = applyDiscountNanos(baseOutputNanos, markupPercent);
        const sellCachedNanos = baseCachedNanos ? applyDiscountNanos(baseCachedNanos, markupPercent) : null;
        const sellCacheWriteNanos = baseCacheWriteNanos ? applyDiscountNanos(baseCacheWriteNanos, markupPercent) : null;
        const sellReasoningNanos = baseReasoningNanos ? applyDiscountNanos(baseReasoningNanos, markupPercent) : null;

        const purchaseInputNanos = applyDiscountNanos(baseInputNanos, discountPercent);
        const purchaseOutputNanos = applyDiscountNanos(baseOutputNanos, discountPercent);
        const purchaseCachedNanos = baseCachedNanos ? applyDiscountNanos(baseCachedNanos, discountPercent) : null;
        const purchaseCacheWriteNanos = baseCacheWriteNanos ? applyDiscountNanos(baseCacheWriteNanos, discountPercent) : null;
        const purchaseReasoningNanos = baseReasoningNanos ? applyDiscountNanos(baseReasoningNanos, discountPercent) : null;

        let unitTariff: Parameters<typeof activateProviderModel>[0]['unitTariff'] = null;
        if (creditsModeActive && unitDef && currentUnitRevision && !(row.retail && row.primary?.model.public_model_id)) {
          const promptAtoms = convertCurrencyNanosToCreditAtoms(sellInputNanos, creditsPerCurrency, unitDef.atomsPerUnit);
          const completionAtoms = convertCurrencyNanosToCreditAtoms(sellOutputNanos, creditsPerCurrency, unitDef.atomsPerUnit);
          if (promptAtoms && completionAtoms) {
            unitTariff = {
              definitionRevision: unitDef.revision,
              expectedRevision: currentUnitRevision,
              promptRateAtoms: promptAtoms,
              completionRateAtoms: completionAtoms,
              cachedPromptRateAtoms: sellCachedNanos
                ? convertCurrencyNanosToCreditAtoms(sellCachedNanos, creditsPerCurrency, unitDef.atomsPerUnit)
                : null,
              cacheWritePromptRateAtoms: sellCacheWriteNanos
                ? convertCurrencyNanosToCreditAtoms(sellCacheWriteNanos, creditsPerCurrency, unitDef.atomsPerUnit)
                : null,
              reasoningCompletionRateAtoms: sellReasoningNanos
                ? convertCurrencyNanosToCreditAtoms(sellReasoningNanos, creditsPerCurrency, unitDef.atomsPerUnit)
                : null,
            };
          }
        }

        try {
          const result = await activateProviderModel({
            token,
            providerId,
            commercialEnabled: true,
            platformCurrency: currency,
            info: row,
            connections,
            unitTariff,
            publicationReason: catalog
              ? `Operator-confirmed batch publish (ref snapshot ${catalog.snapshotDate})`
              : 'Operator-confirmed batch price publish',
            pricing: {
              standardInputNanos: sellInputNanos,
              standardOutputNanos: sellOutputNanos,
              standardCachedInputNanos: sellCachedNanos,
              standardCacheWriteNanos: sellCacheWriteNanos,
              standardReasoningOutputNanos: sellReasoningNanos,
              discountPercent,
              purchaseInputNanos,
              purchaseOutputNanos,
              purchaseCachedInputNanos: purchaseCachedNanos,
              purchaseCacheWriteNanos,
              purchaseReasoningOutputNanos: purchaseReasoningNanos,
              updateCustomerPrice: true,
            },
          });
          published += 1;
          if (unitTariff) {
            creditsPublished += 1;
            if (result.nextUnitRevision) {
              currentUnitRevision = result.nextUnitRevision;
            }
          }
        } catch (reason) {
          failures.push(`${draft.alias}: ${reason instanceof Error ? reason.message : 'failed'}`);
        }
      }

      if (failures.length > 0) {
        setError(`${published}/${selectedPublishable.length} published. ${failures[0]}`);
      } else {
        onPublished({ published, creditsPublished });
      }
    } finally {
      setPublishing(false);
      setProgressText('');
    }
  }

  if (!open) return null;

  const selectedMarkupLabel = MARKUP_PRESETS.find(item => item.value === markupPreset);
  const body = (
    <div className="space-y-4">
      {catalog ? (
        <Alert>
          <IconSparkles size={16} aria-hidden="true" />
          <AlertTitle>
            {uiF('Operator-reviewed reference template · snapshot {0}', [catalog.snapshotDate])}
          </AlertTitle>
          <AlertDescription className="space-y-1 text-xs">
            <p>
              {uiT(
                'Check the reference prices against the official pricing page before publishing.',
                '发布前请对照官方定价页核对参考价。',
              )}
            </p>
            <p>
              <a
                href={catalog.sourceUrl}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1 font-medium underline underline-offset-2"
              >
                <span>{uiF('Open {0} pricing documentation', [catalog.providerLabel])}</span>
                <IconExternalLink size={13} aria-hidden="true" />
              </a>
            </p>
          </AlertDescription>
        </Alert>
      ) : (
        <Alert>
          <AlertDescription className="text-xs">
            {uiT(
              'Enter upstream standard prices per 1M tokens for the models you want to publish. Purchase offers and customer selling prices are published together.',
              '请填写各模型的上游标准价（每百万 tokens）。确认后将同步发布供应商采购价与客户标准售价。',
            )}
          </AlertDescription>
        </Alert>
      )}

      <div className="grid gap-3 sm:grid-cols-3">
        <div className="grid gap-2">
          <Label htmlFor="batch-official-discount">
            {uiT('Purchase discount (%)', '供应商采购折扣（%）')}
          </Label>
          <Input
            id="batch-official-discount"
            inputMode="decimal"
            disabled={publishing}
            value={discountInput}
            onChange={e => {
              setDiscountInput(e.target.value);
              setError('');
            }}
          />
        </div>
        <div className="grid gap-2">
          <Label htmlFor="batch-official-markup">
            {uiT('Selling price multiplier on upstream list price', '客户售价倍数（相对上游标准价）')}
          </Label>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                id="batch-official-markup"
                type="button"
                variant="outline"
                disabled={publishing}
                className="w-full justify-between font-normal"
              >
                <span className="truncate">
                  {selectedMarkupLabel ? uiT(selectedMarkupLabel.labelEn, selectedMarkupLabel.labelZh) : '1.0x'}
                </span>
                <IconChevronDown size={15} aria-hidden="true" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start" className="w-[var(--radix-dropdown-menu-trigger-width)]">
              <DropdownMenuRadioGroup value={markupPreset} onValueChange={v => setMarkupPreset(v as MarkupPreset)}>
                {MARKUP_PRESETS.map(preset => (
                  <DropdownMenuRadioItem key={preset.value} value={preset.value}>
                    {uiT(preset.labelEn, preset.labelZh)}
                  </DropdownMenuRadioItem>
                ))}
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
        {creditsModeActive && unitInfo?.definition ? (
          <div className="grid gap-2">
            <Label htmlFor="batch-official-credits-rate">
              {uiF('{0} per 1 {1}', [unitInfo.definition.name, currency || 'USD'])}
            </Label>
            <Input
              id="batch-official-credits-rate"
              inputMode="decimal"
              disabled={publishing}
              value={creditsPerCurrency}
              onChange={e => {
                setCreditsPerCurrency(e.target.value);
                setError('');
              }}
            />
          </div>
        ) : (
          <div className="flex items-end pb-1">
            <Label htmlFor="batch-official-only-unpriced" className="flex cursor-pointer items-center gap-2 text-xs text-muted-foreground">
              <Checkbox
                id="batch-official-only-unpriced"
                checked={onlyUnpriced}
                disabled={publishing}
                onCheckedChange={v => setOnlyUnpriced(v === true)}
              />
              <span>{uiT('Only unpriced / inactive models', '仅显示未定价或未启用模型')}</span>
            </Label>
          </div>
        )}
      </div>

      {creditsModeActive && unitInfo?.definition && (
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
          <span>
            {uiF(
              'Credits billing mode is active ({0}). Publishing will also create {0} consumption tariffs for each selected model.',
              [unitInfo.definition.name],
            )}
          </span>
          <Label htmlFor="batch-official-only-unpriced-credits" className="flex cursor-pointer items-center gap-2">
            <Checkbox
              id="batch-official-only-unpriced-credits"
              checked={onlyUnpriced}
              disabled={publishing}
              onCheckedChange={v => setOnlyUnpriced(v === true)}
            />
            <span>{uiT('Only unpriced / inactive models', '仅显示未定价或未启用模型')}</span>
          </Label>
        </div>
      )}

      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
        <span>
          {uiF('{0} selected · {1} matched reference template', [selectedPublishable.length, matchedReferenceCount])}
        </span>
        <div className="flex items-center gap-1.5">
          <Button type="button" size="xs" variant="ghost" disabled={publishing} onClick={selectAllMatched}>
            {uiT('Select priced', '全选已填价')}
          </Button>
          <Button type="button" size="xs" variant="ghost" disabled={publishing} onClick={clearSelection}>
            {uiT('Clear', '清空选择')}
          </Button>
        </div>
      </div>

      <div className="max-h-96 overflow-auto rounded-md border border-border">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead className="w-10">
                <span className="sr-only">{uiT('Select', '选择')}</span>
              </TableHead>
              <TableHead>{uiT('Model', '模型')}</TableHead>
              <TableHead className="w-28">{uiF('Input / 1M ({0})', [currency || '—'])}</TableHead>
              <TableHead className="w-28">{uiF('Output / 1M ({0})', [currency || '—'])}</TableHead>
              <TableHead className="w-28">{uiT('Cached / 1M', '缓存读 / 1M')}</TableHead>
              <TableHead className="whitespace-nowrap text-right">
                {creditsModeActive && unitInfo?.definition
                  ? uiF('Customer ({0})', [unitInfo.definition.name])
                  : uiT('Customer sell / 1M', '客户售价 / 1M')}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {visibleDrafts.length === 0 ? (
              <TableRow>
                <TableCell colSpan={6} className="py-8 text-center text-sm text-muted-foreground">
                  {uiT('No models match this filter.', '没有符合筛选条件的模型。')}
                </TableCell>
              </TableRow>
            ) : (
              visibleDrafts.map(draft => {
                const inputNanos = parsePer1MAmountToNanos(draft.input);
                const outputNanos = parsePer1MAmountToNanos(draft.output);
                const row = rowByAlias.get(draft.alias);
                const keepPrice = row?.retail && row.primary?.model.public_model_id;
                const sellIn = inputNanos ? applyDiscountNanos(inputNanos, markupPercent) : null;
                const sellOut = outputNanos ? applyDiscountNanos(outputNanos, markupPercent) : null;
                const creditIn =
                  creditsModeActive && unitInfo?.definition && sellIn
                    ? convertCurrencyNanosToCreditAtoms(sellIn, creditsPerCurrency, unitInfo.definition.atomsPerUnit)
                    : null;
                const creditOut =
                  creditsModeActive && unitInfo?.definition && sellOut
                    ? convertCurrencyNanosToCreditAtoms(sellOut, creditsPerCurrency, unitInfo.definition.atomsPerUnit)
                    : null;

                return (
                  <TableRow key={draft.alias}>
                    <TableCell>
                      <Checkbox
                        aria-label={uiF('Select {0}', [draft.upstreamModel])}
                        checked={draft.selected}
                        disabled={publishing}
                        onCheckedChange={checked => updateDraft(draft.alias, { selected: checked === true })}
                      />
                    </TableCell>
                    <TableCell className="min-w-44 whitespace-normal">
                      <div className="font-medium break-all">{draft.upstreamModel}</div>
                      <div className="mt-0.5 flex flex-wrap items-center gap-1.5 text-[11px] text-muted-foreground">
                        {draft.reference && !draft.currencyMismatch && (
                          <Badge variant="secondary" className="h-4 px-1.5 text-[10px] font-normal">
                            {uiT('Reference', '参考模板')}
                          </Badge>
                        )}
                        {draft.currencyMismatch && draft.reference && (
                          <span>
                            {uiF('Listed in {0}: {1}/{2}', [
                              draft.reference.currency,
                              draft.reference.input,
                              draft.reference.output,
                            ])}
                          </span>
                        )}
                        {draft.cacheWriteInput && (
                          <span>{uiF('Cache write: {0}', [draft.cacheWriteInput])}</span>
                        )}
                      </div>
                    </TableCell>
                    <TableCell>
                      <Input
                        aria-label={uiF('Input price for {0}', [draft.upstreamModel])}
                        inputMode="decimal"
                        disabled={publishing}
                        placeholder="0.00"
                        value={draft.input}
                        onChange={e =>
                          updateDraft(draft.alias, {
                            input: e.target.value,
                            selected: Boolean(e.target.value.trim() && draft.output.trim()),
                          })
                        }
                      />
                    </TableCell>
                    <TableCell>
                      <Input
                        aria-label={uiF('Output price for {0}', [draft.upstreamModel])}
                        inputMode="decimal"
                        disabled={publishing}
                        placeholder="0.00"
                        value={draft.output}
                        onChange={e =>
                          updateDraft(draft.alias, {
                            output: e.target.value,
                            selected: Boolean(draft.input.trim() && e.target.value.trim()),
                          })
                        }
                      />
                    </TableCell>
                    <TableCell>
                      <Input
                        aria-label={uiF('Cached input price for {0}', [draft.upstreamModel])}
                        inputMode="decimal"
                        disabled={publishing}
                        placeholder="—"
                        value={draft.cachedInput}
                        onChange={e => updateDraft(draft.alias, { cachedInput: e.target.value })}
                      />
                    </TableCell>
                    <TableCell className="whitespace-nowrap text-right text-xs tabular-nums text-muted-foreground">
                      {keepPrice ? uiT('Keep shared price', '保留统一售价') : creditsModeActive && unitInfo?.definition ? (
                        creditIn && creditOut ? (
                          <span>
                            {formatExactUnitAtoms(creditIn, unitInfo.definition.name, unitInfo.definition.displayPrecision)} /{' '}
                            {formatExactUnitAtoms(creditOut, unitInfo.definition.name, unitInfo.definition.displayPrecision)}
                          </span>
                        ) : (
                          '—'
                        )
                      ) : sellIn && sellOut && currency ? (
                        <span>
                          {formatPer1MShort(sellIn, currency)} / {formatPer1MShort(sellOut, currency)}
                        </span>
                      ) : (
                        '—'
                      )}
                    </TableCell>
                  </TableRow>
                );
              })
            )}
          </TableBody>
        </Table>
      </div>

      {progressText && (
        <p role="status" className="text-xs text-muted-foreground">
          {progressText}
        </p>
      )}
      {error && (
        <Alert variant="destructive">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
    </div>
  );

  const footer = (
    <DialogFooter>
      <Button type="button" variant="outline" disabled={publishing} onClick={onClose}>
        {uiT('Cancel')}
      </Button>
      <Button
        type="button"
        disabled={publishing || selectedPublishable.length === 0 || !currency}
        onClick={() => void handlePublish()}
      >
        <IconCheck size={15} aria-hidden="true" />
        <span>
          {publishing
            ? uiT('Publishing…', '正在发布…')
            : uiF('Publish & activate ({0})', [selectedPublishable.length])}
        </span>
      </Button>
    </DialogFooter>
  );

  if (inline) {
    return (
      <div className="space-y-4">
        <div className="space-y-1">
          <h3 className="text-base font-semibold">{uiT('Review & batch publish model prices', '核对并批量发布模型价格')}</h3>
          <p className="text-sm text-muted-foreground">
            {uiT(
              'Review costs and prices. Existing shared selling prices are preserved.',
              '核对采购价与客户售价。已有统一售价的模型会保留原售价。',
            )}
          </p>
        </div>
        {body}
        {footer}
      </div>
    );
  }

  return (
    <Dialog open={open} onOpenChange={next => { if (!next && !publishing) onClose(); }}>
      <DialogContent
        className="sm:max-w-5xl"
        onCloseAutoFocus={event => {
          const target = openerRef?.current ?? internalOpenerRef.current;
          if (target?.isConnected) {
            event.preventDefault();
            target.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{uiT('Review & batch publish model prices', '核对并批量发布模型价格')}</DialogTitle>
          <DialogDescription>
            {uiT(
              'Review costs and prices. Existing shared selling prices are preserved.',
              '核对采购价与客户售价。已有统一售价的模型会保留原售价。',
            )}
          </DialogDescription>
        </DialogHeader>
        {body}
        {footer}
      </DialogContent>
    </Dialog>
  );
}
