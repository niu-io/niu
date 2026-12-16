import { PricingCurrencyNotice } from './PricingCurrencyNotice';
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
  needsInitialPrice,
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
  return rows.map((row) => {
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
      selected: false,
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

export function BatchOfficialPricingDialog(props: Parameters<typeof PriceReview>[0]) {
  return <PriceReview key={props.currency} {...props} />;
}

function PriceReview({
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
    typeof document !== 'undefined' && document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null,
  );
  const candidateRows = useMemo(
    () =>
      rows.filter((row) => {
        const isMedia =
          row.offer?.rate_kind === 'media' ||
          row.routes.some((r) => Boolean(r.model.capabilities?.video_schema));
        if (isMedia) return false;
        return row.routes.some((r) => hasEnabledPoolKey(r.connection, connections));
      }),
    [rows, connections],
  );
  const rowByAlias = useMemo(() => {
    const map = new Map<string, ResolvedModelRow>();
    for (const row of candidateRows) map.set(row.alias, row);
    return map;
  }, [candidateRows]);

  const [drafts, setDrafts] = useState<DraftRow[]>(() =>
    buildInitialDrafts(candidateRows, catalog, currency),
  );
  const [markupPreset, setMarkupPreset] = useState<MarkupPreset>('100');
  const [discountInput, setDiscountInput] = useState(() => String(defaultDiscountPercent || 100));
  const unpriced = useMemo(
    () => new Set(candidateRows.filter((row) => needsInitialPrice(row, connections)).map((row) => row.alias)),
    [candidateRows, connections],
  );
  const [onlyUnpriced, setOnlyUnpriced] = useState(() => unpriced.size > 0);
  const [unitInfo, setUnitInfo] = useState<UnitBillingPlatformInfo | null>(null);
  const [creditsPerCurrency, setCreditsPerCurrency] = useState('100');
  const [publishing, setPublishing] = useState(false);
  const [progressText, setProgressText] = useState('');
  const [error, setError] = useState('');

  useEffect(() => {
    if (!open || !token) return;
    const controller = new AbortController();
    void fetchUnitBillingPlatformInfo(token, controller.signal).then((info) => {
      if (!controller.signal.aborted) setUnitInfo(info);
    });
    return () => controller.abort();
  }, [open, token]);

  const creditsModeActive = Boolean(unitInfo?.billingMode === 'credits' && unitInfo.definition);
  const markupPercent = Number(markupPreset);
  const discountPercent = parseDiscountPercent(discountInput);

  const [query, setQuery] = useState('');
  const [customize, setCustomize] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [review, setReview] = useState(false);
  const [completed, setCompleted] = useState<Set<string>>(() => new Set());
  const selected = drafts.filter((d) => d.selected && !completed.has(d.alias));
  const visibleDrafts = review
    ? selected
    : drafts.filter(
        (d) =>
          (!onlyUnpriced || unpriced.has(d.alias)) &&
          [d.alias, d.upstreamModel].some((name) => name.toLowerCase().includes(query.trim().toLowerCase())),
      );
  function valid(d: DraftRow) {
    return (
      rowByAlias.has(d.alias) &&
      parsePer1MAmountToNanos(d.input) !== null &&
      parsePer1MAmountToNanos(d.output) !== null &&
      [d.cachedInput, d.cacheWriteInput, d.reasoningOutput].every(
        (v) => !v.trim() || parsePer1MAmountToNanos(v) !== null,
      )
    );
  }
  const selectedPublishable = selected.filter(valid);
  const missing = selected.length - selectedPublishable.length;

  function updateDraft(alias: string, patch: Partial<DraftRow>) {
    setDrafts((prev) => prev.map((item) => (item.alias === alias ? { ...item, ...patch } : item)));
    setError('');
  }

  function selectAllMatched() {
    const visibleSet = new Set(visibleDrafts.map((d) => d.alias));
    setDrafts((prev) =>
      prev.map((item) => {
        if (!visibleSet.has(item.alias)) return item;
        return valid(item) && !completed.has(item.alias) ? { ...item, selected: true } : item;
      }),
    );
  }

  function clearSelection() {
    setReview(false);
    setDrafts((prev) => prev.map((item) => ({ ...item, selected: false })));
  }

  async function handlePublish() {
    if (publishing || !review || missing || selectedPublishable.length === 0) return;
    if (!currency) {
      setError(uiT('Configure the platform currency in Settings first.', '请先在平台设置中配置计费币种。'));
      return;
    }
    if (
      discountPercent !== null &&
      discountPercent > markupPercent &&
      selected.some((item) => !rowByAlias.get(item.alias)?.retail)
    ) {
      setError(
        uiT('New selling price is below cost. Adjust the multiplier.', '新售价低于成本，请调整售价倍数。'),
      );
      return;
    }
    if (discountPercent === null) {
      setError(
        uiT(
          'Enter a valid purchase discount percentage (0.1 to 1000).',
          '请填写有效的采购折扣百分比（0.1 至 1000）。',
        ),
      );
      return;
    }
    if (creditsModeActive && unitInfo?.definition) {
      const sample = convertCurrencyNanosToCreditAtoms(
        '1000000000',
        creditsPerCurrency,
        unitInfo.definition.atomsPerUnit,
      );
      if (!sample) {
        setError(
          uiT(
            'Enter a valid positive Credits per currency conversion rate.',
            '请填写有效的正数额度换算倍率。',
          ),
        );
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
        setProgressText(
          uiF('Publishing {0}/{1}: {2}…', [idx + 1, selectedPublishable.length, draft.upstreamModel]),
        );

        const baseInputNanos = parsePer1MAmountToNanos(draft.input);
        const baseOutputNanos = parsePer1MAmountToNanos(draft.output);
        const baseCachedNanos = draft.cachedInput.trim() ? parsePer1MAmountToNanos(draft.cachedInput) : null;
        const baseCacheWriteNanos = draft.cacheWriteInput.trim()
          ? parsePer1MAmountToNanos(draft.cacheWriteInput)
          : null;
        const baseReasoningNanos = draft.reasoningOutput.trim()
          ? parsePer1MAmountToNanos(draft.reasoningOutput)
          : null;
        if (!baseInputNanos || !baseOutputNanos) continue;

        const sellInputNanos = applyDiscountNanos(baseInputNanos, markupPercent);
        const sellOutputNanos = applyDiscountNanos(baseOutputNanos, markupPercent);
        const sellCachedNanos = baseCachedNanos ? applyDiscountNanos(baseCachedNanos, markupPercent) : null;
        const sellCacheWriteNanos = baseCacheWriteNanos
          ? applyDiscountNanos(baseCacheWriteNanos, markupPercent)
          : null;
        const sellReasoningNanos = baseReasoningNanos
          ? applyDiscountNanos(baseReasoningNanos, markupPercent)
          : null;

        const purchaseInputNanos = applyDiscountNanos(baseInputNanos, discountPercent);
        const purchaseOutputNanos = applyDiscountNanos(baseOutputNanos, discountPercent);
        const purchaseCachedNanos = baseCachedNanos
          ? applyDiscountNanos(baseCachedNanos, discountPercent)
          : null;
        const purchaseCacheWriteNanos = baseCacheWriteNanos
          ? applyDiscountNanos(baseCacheWriteNanos, discountPercent)
          : null;
        const purchaseReasoningNanos = baseReasoningNanos
          ? applyDiscountNanos(baseReasoningNanos, discountPercent)
          : null;

        let unitTariff: Parameters<typeof activateProviderModel>[0]['unitTariff'] = null;
        if (creditsModeActive && unitDef && currentUnitRevision && !(row.retail && row.isSharedIdentity)) {
          const promptAtoms = convertCurrencyNanosToCreditAtoms(
            sellInputNanos,
            creditsPerCurrency,
            unitDef.atomsPerUnit,
          );
          const completionAtoms = convertCurrencyNanosToCreditAtoms(
            sellOutputNanos,
            creditsPerCurrency,
            unitDef.atomsPerUnit,
          );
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
                ? convertCurrencyNanosToCreditAtoms(
                    sellCacheWriteNanos,
                    creditsPerCurrency,
                    unitDef.atomsPerUnit,
                  )
                : null,
              reasoningCompletionRateAtoms: sellReasoningNanos
                ? convertCurrencyNanosToCreditAtoms(
                    sellReasoningNanos,
                    creditsPerCurrency,
                    unitDef.atomsPerUnit,
                  )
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
            unitTariff: row.retail ? undefined : unitTariff,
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
              updateCustomerPrice: false,
            },
          });
          published += 1;
          setCompleted((previous) => new Set([...previous, draft.alias]));
          if (unitTariff && !row.retail) {
            creditsPublished += 1;
            if (result.nextUnitRevision) {
              currentUnitRevision = result.nextUnitRevision;
            }
          }
        } catch {
          failures.push(row.publicId);
        }
      }

      if (failures.length > 0) {
        setError(
          uiT(
            `${published} published. Check remaining prices and routes before retrying.`,
            `已发布 ${published} 个。请核对剩余模型的价格和渠道，再重试。`,
          ),
        );
      } else {
        onPublished({ published, creditsPublished });
      }
    } finally {
      setPublishing(false);
      setProgressText('');
    }
  }

  if (!open) return null;

  const meterLabels: Record<string, string> = {
    input: uiT('Input', '输入'),
    output: uiT('Output', '输出'),
    cachedInput: uiT('Cache read', '缓存读取'),
    cacheWriteInput: uiT('Cache write', '缓存写入'),
    reasoningOutput: uiT('Reasoning', '推理输出'),
  };
  const selectedMarkupLabel = MARKUP_PRESETS.find((item) => item.value === markupPreset);
  const body = !currency ? (
    <PricingCurrencyNotice />
  ) : (
    <div className="space-y-4">
      {!review && catalog ? (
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
        !review && (
          <Alert>
            <AlertDescription className="text-xs">
              {uiT(
                'Select models to review. If no quote is available, use the provider’s input and output prices per million tokens.',
                '先选要开通的模型。缺少报价时，按供应商报价填写每百万 Token 的输入和输出价。',
              )}
            </AlertDescription>
          </Alert>
        )
      )}

      <div className="flex flex-wrap items-center justify-between gap-1 text-sm">
        <span>
          {uiT(
            `Pay ${discountInput}% of list · new price ${Number(markupPreset) / 100}×`,
            `按原价的 ${discountInput}% 采购 · 新售价为原价的 ${Number(markupPreset) / 100} 倍`,
          )}
        </span>
        {!creditsModeActive && (
          <Button
            variant="outline"
            size="sm"
            onClick={() => setCustomize((v) => !v)}
            aria-expanded={customize}
          >
            {uiT('Discount and markup', '调整折扣和售价')}
          </Button>
        )}
      </div>
      {(customize || creditsModeActive) && (
        <div className="grid gap-3 sm:grid-cols-2">
          <div className="grid gap-2">
            <Label htmlFor="batch-official-discount">
              {uiT('Pay % of list (80 = 20% off)', '按原价的百分之几采购（八折填 80）')}
            </Label>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button variant="outline" disabled={publishing} className="justify-between">
                  {uiT('Apply a discount', '快捷折扣')} <IconChevronDown size={15} aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                <DropdownMenuRadioGroup
                  value={discountInput}
                  onValueChange={(v) => {
                    setDiscountInput(v);
                    setError('');
                  }}
                >
                  <DropdownMenuRadioItem value="100">{uiT('List price', '原价')}</DropdownMenuRadioItem>
                  <DropdownMenuRadioItem value="90">{uiT('10% off', '九折')}</DropdownMenuRadioItem>
                  <DropdownMenuRadioItem value="80">{uiT('20% off', '八折')}</DropdownMenuRadioItem>
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
            <Input
              id="batch-official-discount"
              inputMode="decimal"
              disabled={publishing}
              value={discountInput}
              onChange={(e) => {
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
                    {selectedMarkupLabel
                      ? uiT(selectedMarkupLabel.labelEn, selectedMarkupLabel.labelZh)
                      : '1.0x'}
                  </span>
                  <IconChevronDown size={15} aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start" className="w-[var(--radix-dropdown-menu-trigger-width)]">
                <DropdownMenuRadioGroup
                  value={markupPreset}
                  onValueChange={(v) => setMarkupPreset(v as MarkupPreset)}
                >
                  {MARKUP_PRESETS.map((preset) => (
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
                onChange={(e) => {
                  setCreditsPerCurrency(e.target.value);
                  setError('');
                }}
              />
            </div>
          ) : null}
        </div>
      )}
      {!review && !creditsModeActive && (
        <Label className="text-xs">
          <Checkbox checked={onlyUnpriced} onCheckedChange={(v) => setOnlyUnpriced(v === true)} />
          {uiT('Only models awaiting initial pricing', '仅显示待首次定价的模型')}
        </Label>
      )}
      {creditsModeActive && unitInfo?.definition && (
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
          <span>
            {uiF(
              'Credits billing mode is active ({0}). Publishing will also create {0} consumption tariffs for each selected model.',
              [unitInfo.definition.name],
            )}
          </span>
          <Label
            htmlFor="batch-official-only-unpriced-credits"
            className="flex cursor-pointer items-center gap-2"
          >
            <Checkbox
              id="batch-official-only-unpriced-credits"
              checked={onlyUnpriced}
              disabled={publishing}
              onCheckedChange={(v) => setOnlyUnpriced(v === true)}
            />
            <span>{uiT('Only models awaiting initial pricing', '仅显示待首次定价的模型')}</span>
          </Label>
        </div>
      )}

      {!review && (
        <Input
          type="search"
          aria-label={uiT('Search models', '搜索模型')}
          placeholder={uiT('Search models', '搜索模型')}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      )}
      <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
        <span role="status">
          {uiT(
            `${selected.length} selected · ${missing} need prices · ${selectedPublishable.length} priced`,
            `已选 ${selected.length} 个 · 待核价 ${missing} 个 · 已填价 ${selectedPublishable.length} 个`,
          )}
        </span>
        <div className="flex flex-wrap gap-2">
          {!review && (
            <Button size="xs" variant="ghost" onClick={selectAllMatched}>
              {uiT('Select visible priced models', '选择当前已填价模型')}
            </Button>
          )}
          <Button
            size="xs"
            variant="ghost"
            disabled={publishing || !selected.length}
            onClick={clearSelection}
          >
            {uiT('Clear', '清空选择')}
          </Button>
          {selected.length > 0 && (
            <Button size="xs" variant="outline" disabled={publishing} onClick={() => setReview(!review)}>
              {review ? uiT('Back to list', '返回列表') : uiT('Show selected', '查看已选')}
            </Button>
          )}
        </div>
      </div>
      <div className="max-h-[44dvh] min-w-0 divide-y overflow-y-auto rounded-lg border">
        {!visibleDrafts.length && (
          <p className="p-4 text-sm">{uiT('No matching models', '没有匹配的模型')}</p>
        )}
        {visibleDrafts.map((draft) => {
          const inputNanos = parsePer1MAmountToNanos(draft.input);
          const outputNanos = parsePer1MAmountToNanos(draft.output);
          const row = rowByAlias.get(draft.alias);
          const details = editing === draft.alias;
          const needsRates = !valid(draft);
          const manual = (!draft.reference && !row?.stdInputNanos) || draft.currencyMismatch;
          const keepPrice = Boolean(row?.retail);
          const sellIn = inputNanos ? applyDiscountNanos(inputNanos, markupPercent) : null;
          const sellOut = outputNanos ? applyDiscountNanos(outputNanos, markupPercent) : null;
          const creditIn =
            creditsModeActive && unitInfo?.definition && sellIn
              ? convertCurrencyNanosToCreditAtoms(
                  sellIn,
                  creditsPerCurrency,
                  unitInfo.definition.atomsPerUnit,
                )
              : null;
          const creditOut =
            creditsModeActive && unitInfo?.definition && sellOut
              ? convertCurrencyNanosToCreditAtoms(
                  sellOut,
                  creditsPerCurrency,
                  unitInfo.definition.atomsPerUnit,
                )
              : null;

          return (
            <article key={draft.alias} className="space-y-3 p-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <Label className="min-w-0 flex-1 cursor-pointer">
                  <Checkbox
                    checked={draft.selected && !completed.has(draft.alias)}
                    disabled={publishing || completed.has(draft.alias)}
                    onCheckedChange={(v) => updateDraft(draft.alias, { selected: v === true })}
                  />
                  <span className="break-all">{draft.upstreamModel}</span>
                </Label>
                <Badge variant="secondary">
                  {completed.has(draft.alias)
                    ? uiT('Published', '已发布')
                    : valid(draft)
                      ? uiT('Priced', '已填价')
                      : uiT('Check rates', '待核价')}
                </Badge>
              </div>
              {(details || draft.selected || review) &&
                row?.stdContextTiers?.map((tier) => (
                  <p className="text-xs text-muted-foreground" key={String(tier.minimum_input_tokens)}>
                    {uiT('From input tokens', '输入 Token 起点')} {String(tier.minimum_input_tokens)} ·{' '}
                    {uiT('Tier input / output', '分档输入 / 输出')}{' '}
                    {amountFromNanos(String(tier.prompt_rate))} /{' '}
                    {amountFromNanos(String(tier.completion_rate))} {currency}
                  </p>
                ))}
              {draft.reference && (
                <p className="text-xs text-muted-foreground">
                  {uiT('Reference input / output', '参考输入 / 输出')} · {draft.reference.currency}{' '}
                  {draft.reference.input} / {draft.reference.output}
                  {draft.currencyMismatch &&
                    uiT(' · Currency differs. Enter contract rates.', ' · 币种不同，请按合同填写。')}
                </p>
              )}
              {review && !details && !manual && (
                <div className="flex flex-wrap gap-x-3 text-xs empty:hidden">
                  {(['cachedInput', 'cacheWriteInput', 'reasoningOutput'] as const).map((field) =>
                    draft[field].trim() ? (
                      <span key={field}>
                        {meterLabels[field]} {draft[field]} {currency}
                      </span>
                    ) : null,
                  )}
                </div>
              )}
              {(details || (draft.selected && (needsRates || manual))) && (
                <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                  {(['input', 'output', 'cachedInput', 'cacheWriteInput', 'reasoningOutput'] as const)
                    .filter(
                      (field) => details || field === 'input' || field === 'output' || draft[field].trim(),
                    )
                    .map((field) => (
                      <Label key={field} className="grid min-w-0 gap-1 text-xs">
                        {meterLabels[field]}
                        <Input
                          aria-label={`${meterLabels[field]} · ${draft.upstreamModel}`}
                          inputMode="decimal"
                          disabled={publishing || completed.has(draft.alias)}
                          placeholder={
                            field === 'input' || field === 'output'
                              ? uiT('Required', '必填')
                              : uiT('Optional', '选填')
                          }
                          value={draft[field]}
                          onChange={(e) => {
                            updateDraft(draft.alias, { [field]: e.target.value });
                          }}
                        />
                      </Label>
                    ))}
                </div>
              )}
              {(draft.selected || !needsRates || details) && (
                <div className="flex flex-wrap gap-x-3 gap-y-1 text-sm tabular-nums">
                  <span>
                    {currency} / {uiT('1M tokens · input / output', '百万 Token · 输入 / 输出')}
                  </span>
                  {inputNanos && outputNanos && discountPercent !== null && (
                    <span>
                      {uiT('Cost', '采购成本')}{' '}
                      {formatPer1MShort(applyDiscountNanos(inputNanos, discountPercent), currency)} /{' '}
                      {formatPer1MShort(applyDiscountNanos(outputNanos, discountPercent), currency)}
                    </span>
                  )}
                  <span>{uiT('Customer price', '客户售价')}</span>
                  {keepPrice ? (
                    uiT('Keep current selling price', '保留现有售价')
                  ) : creditsModeActive && unitInfo?.definition ? (
                    creditIn && creditOut ? (
                      <span>
                        {formatExactUnitAtoms(
                          creditIn,
                          unitInfo.definition.name,
                          unitInfo.definition.displayPrecision,
                        )}{' '}
                        /{' '}
                        {formatExactUnitAtoms(
                          creditOut,
                          unitInfo.definition.name,
                          unitInfo.definition.displayPrecision,
                        )}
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
                </div>
              )}
              {!completed.has(draft.alias) && (draft.selected || details) && (
                <Button
                  size="sm"
                  variant="link"
                  className="px-0"
                  disabled={publishing}
                  aria-expanded={details}
                  onClick={() => setEditing(details ? null : draft.alias)}
                >
                  {details
                    ? uiT('Collapse rates', '收起明细')
                    : uiT('Edit rates, cache and reasoning', '修改单价、缓存和推理计费')}
                </Button>
              )}
            </article>
          );
        })}
      </div>
      {missing > 0 && (
        <p className="text-sm" role="status">
          {uiT(
            'Complete the selected rates or deselect those models.',
            '请补齐所选模型的输入、输出单价，检查其他已填单价，或取消选择暂不发布的模型。',
          )}
        </p>
      )}

      {review && !unitInfo && (
        <p role="alert" className="text-sm">
          {uiT(
            'Billing mode not confirmed. Recheck settings before publishing.',
            '尚未确认结算方式，暂不能发布。请核对计费设置后重试。',
          )}
        </p>
      )}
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
    <DialogFooter className="sticky bottom-0 bg-popover py-2">
      <Button type="button" variant="outline" disabled={publishing} onClick={onClose}>
        {uiT('Cancel')}
      </Button>
      <Button
        type="button"
        disabled={publishing || selected.length === 0 || (review && (missing > 0 || !currency || !unitInfo))}
        onClick={() => (review ? void handlePublish() : setReview(true))}
      >
        <IconCheck size={15} aria-hidden="true" />
        <span>
          {publishing
            ? uiT('Publishing…', '正在发布…')
            : !review
              ? uiT('Review selection', '核对所选模型')
              : uiF('Publish & activate ({0})', [selectedPublishable.length])}
        </span>
      </Button>
    </DialogFooter>
  );

  if (inline) {
    return (
      <div className="space-y-4">
        <div className="space-y-1">
          <h3 className="text-base font-semibold">
            {uiT('Confirm costs and selling prices', '确认成本与售价')}
          </h3>
          <p className="text-sm text-muted-foreground">
            {uiT(
              'Review costs and prices. Existing selling prices stay unchanged.',
              '核对采购价与客户售价。已有售价保持不变。',
            )}
          </p>
        </div>
        {body}
        {footer}
      </div>
    );
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !publishing) onClose();
      }}
    >
      <DialogContent
        className="sm:max-w-3xl"
        onCloseAutoFocus={(event) => {
          const target = openerRef?.current ?? internalOpenerRef.current;
          if (target?.isConnected) {
            event.preventDefault();
            target.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{uiT('Confirm costs and selling prices', '确认成本与售价')}</DialogTitle>
          <DialogDescription>
            {uiT(
              'Review costs and prices. Existing selling prices stay unchanged.',
              '核对采购价与客户售价。已有售价保持不变。',
            )}
          </DialogDescription>
        </DialogHeader>
        {body}
        {footer}
      </DialogContent>
    </Dialog>
  );
}
