import { useLocale as useUILocale } from '@/shell/ui-locale';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useEffect, useMemo, useRef, useState } from 'react';
import { IconAlertTriangle, IconChevronDown } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { ProviderRequestError, request, writeMayHaveCommitted } from '@/features/providers/api';
import { amountFromNanos, amountToNanos, formatStatementMoney, money } from '@/lib/money';
import { lookupProviderDefaultTextSchedule, registeredTextModelChoices } from './api';
import type { PricingHealth } from './pricing-health';
import {
  blockRepeatedButtonActivation,
  computeTextScheduleChanges,
  computeUsageImpactComparison,
  countActiveExtraTextTerms,
  formatCurrencyPerMillion,
  preventImplicitPriceFormSubmit,
} from './price-impact';
import {
  findBelowCostDimensions,
  floorSellingScheduleToPurchase,
  maxPurchaseScheduleFromHealth,
  type ComparableTextSchedule,
} from './schedule-floor';
import type { RetailPriceRecord, RetailPublicationResult, RetailStandardPublication } from '@niu-io/sdk/admin';

import { ContextTierFields, TextRateBand } from './text-rate-band';
import { tokenBand, ratesFrom, checkedRates, checkedTiers, type Rates, type Tier, type TextSchedule } from './text-terms';

/**
 * BS1 (.159 P0, 440–441): Single-level standard text price dialog.
 * - Prefills active rates at full server precision; folds extra charge types with an
 *   active summary so hidden rates/tiers/fees are preserved verbatim.
 * - Never submits implicitly on Enter inside inputs or during IME composition; only
 *   deliberate activation of the Publish button can publish.
 * - Disables publication for unchanged, invalid, pending, or conflicting drafts.
 * - Shows in-dialog diff of changed rates only + exact BigInt before/after comparison
 *   against a compatible recent standard-rate usage snapshot (omitted if unavailable).
 */
export function TextStandardEditor({
  token,
  previous,
  initialModel = '',
  open = true,
  onCloseAutoFocus,
  onClose,
  onSaved,
}: {
  token: string;
  previous: (RetailPriceRecord & { pricing_health?: PricingHealth }) | null;
  initialModel?: string;
  open?: boolean;
  onCloseAutoFocus?: (event: Event) => void;
  onClose: (pending: boolean, conflict?: boolean) => void;
  onSaved: () => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const original = previous?.schedule.kind === 'text' ? previous.schedule : undefined;
  const [model, setModel] = useState(previous?.model_alias ?? initialModel);
  const { currency: platformCurrency } = usePlatformCurrency();
  const currency = previous?.currency ?? platformCurrency;
  const [models, setModels] = useState<string[]>([]);
  const [modelsError, setModelsError] = useState('');
  const [query, setQuery] = useState('');
  const [rates, setRates] = useState<Rates>(() => ratesFrom(original));
  const [tiers, setTiers] = useState<Tier[]>(() =>
    (original?.context_tiers ?? []).map(tier => ({
      minimum_input_tokens: tier.minimum_input_tokens,
      rates: ratesFrom(tier),
    })),
  );
  const [fee, setFee] = useState(amountFromNanos(original?.request_fee_nanos ?? '0'));
  const [minimum, setMinimum] = useState(amountFromNanos(original?.minimum_charge_nanos ?? '0'));
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [conflict, setConflict] = useState(false);
  const [zeroConfirmed, setZeroConfirmed] = useState(false);
  const [purchaseFloor, setPurchaseFloor] = useState<ComparableTextSchedule | null>(() =>
    maxPurchaseScheduleFromHealth(previous?.pricing_health),
  );
  const [attempt, setAttempt] = useState<RetailStandardPublication | null>(null);
  const key = useRef(crypto.randomUUID());
  const publishingRef = useRef(false);

  const isZeroRateText = (value: string) => {
    const trimmed = value.trim();
    if (!trimmed) return false;
    try {
      return amountToNanos(trimmed, true) === '0';
    } catch {
      return false;
    }
  };
  const hasZeroBaseRate = isZeroRateText(rates.prompt_rate) || isZeroRateText(rates.completion_rate);
  useEffect(() => {
    setZeroConfirmed(false);
  }, [rates.prompt_rate, rates.completion_rate]);

  useEffect(() => {
    if (previous) return;
    const controller = new AbortController();
    void registeredTextModelChoices(token, controller.signal)
      .then(choices => {
        if (!controller.signal.aborted) setModels(choices.map(choice => choice.model_alias));
      })
      .catch(failure => {
        if (!controller.signal.aborted) {
          setModelsError(failure instanceof Error ? failure.message : 'Registered models unavailable.');
        }
      });
    return () => controller.abort();
  }, [token, previous]);

  useEffect(() => {
    if (previous || !model || !/^[A-Z]{3}$/.test(currency)) return;
    const controller = new AbortController();
    void lookupProviderDefaultTextSchedule(token, model, currency, controller.signal).then(schedule => {
      if (controller.signal.aborted || !schedule) return;
      if (schedule.purchase_floor) setPurchaseFloor(schedule.purchase_floor);
      setRates(current => {
        if (current.prompt_rate.trim() || current.completion_rate.trim()) return current;
        return ratesFrom(schedule);
      });
      setTiers(current => {
        if (current.length > 0 || !schedule.context_tiers.length) return current;
        return schedule.context_tiers.map(tier => ({
          minimum_input_tokens: tier.minimum_input_tokens,
          rates: ratesFrom(tier),
        }));
      });
    });
    return () => controller.abort();
  }, [token, previous, model, currency]);

  const [dirty, setDirty] = useState(false);
  const [confirmDiscard, setConfirmDiscard] = useState(false);

  const draftScheduleResult = useMemo<{ schedule: TextSchedule | null; invalid: boolean }>(() => {
    try {
      const checked = checkedRates(rates);
      const context_tiers = checkedTiers(tiers);
      const schedule: TextSchedule = {
        kind: 'text',
        ...checked,
        request_fee_nanos: amountToNanos(fee, true),
        minimum_charge_nanos: amountToNanos(minimum, true),
        context_tiers,
      };
      return { schedule, invalid: false };
    } catch {
      return { schedule: null, invalid: true };
    }
  }, [rates, tiers, fee, minimum]);

  const scheduleChanges = useMemo(() => {
    if (!original || !draftScheduleResult.schedule) return [];
    return computeTextScheduleChanges(original, draftScheduleResult.schedule, currency, locale);
  }, [original, draftScheduleResult.schedule, currency, locale]);

  const hasActualChanges = original ? scheduleChanges.length > 0 : dirty;

  const usageComparison = useMemo(() => {
    if (!original || !draftScheduleResult.schedule || scheduleChanges.length === 0) return null;
    return computeUsageImpactComparison(
      original,
      draftScheduleResult.schedule,
      previous?.latest_charge,
    );
  }, [original, draftScheduleResult.schedule, scheduleChanges.length, previous?.latest_charge]);

  const activeExtraCount = useMemo(() => {
    if (draftScheduleResult.schedule) {
      return countActiveExtraTextTerms(draftScheduleResult.schedule);
    }
    return original ? countActiveExtraTextTerms(original) : 0;
  }, [draftScheduleResult.schedule, original]);

  function requestClose() {
    if (busy) return;
    if (hasActualChanges && !attempt && !conflict) setConfirmDiscard(true);
    else onClose(!!attempt && !conflict, conflict);
  }

  const locked = busy || !!attempt || conflict;
  const draftBelowCost = (() => {
    if (!purchaseFloor || !draftScheduleResult.schedule) return [];
    return findBelowCostDimensions(draftScheduleResult.schedule, purchaseFloor);
  })();

  function matchPurchaseFloor() {
    if (!purchaseFloor) return;
    try {
      const checked = checkedRates(rates);
      const draftTiers = checkedTiers(tiers);
      const floored = floorSellingScheduleToPurchase(
        { ...checked, context_tiers: draftTiers },
        purchaseFloor,
      );
      setRates(ratesFrom(floored));
      setTiers(
        floored.context_tiers.map(tier => ({
          minimum_input_tokens: tier.minimum_input_tokens,
          rates: ratesFrom(tier),
        })),
      );
      setDirty(true);
    } catch {
      setRates(ratesFrom(purchaseFloor));
      setTiers(
        (purchaseFloor.context_tiers ?? []).map(tier => ({
          minimum_input_tokens: tier.minimum_input_tokens,
          rates: ratesFrom(tier),
        })),
      );
      setDirty(true);
    }
  }

  async function publish() {
    if (busy || conflict || confirmDiscard) return;
    if (publishingRef.current) return;
    if (original && scheduleChanges.length === 0 && !attempt) return;
    let input = attempt;
    if (!input) {
      try {
        const note = reason.trim();
        if (
          !model ||
          !/^[A-Z]{3}$/.test(currency) ||
          [...note].length > 500 ||
          /[\u0000-\u001f\u007f-\u009f]/.test(note)
        ) {
          throw new Error(
            'Choose a model, uppercase three-letter currency and an optional single-line note of up to 500 characters.',
          );
        }
        const context_tiers = checkedTiers(tiers);
        input = {
          model_alias: model,
          currency,
          schedule: {
            kind: 'text',
            ...checkedRates(rates),
            request_fee_nanos: amountToNanos(fee, true),
            minimum_charge_nanos: amountToNanos(minimum, true),
            context_tiers,
          },
          expected_version: previous?.version ?? '0',
          idempotency_key: key.current,
          reason: note,
        };
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : 'Invalid selling terms.');
        return;
      }
    }
    publishingRef.current = true;
    setAttempt(input);
    setBusy(true);
    setError('');
    try {
      const result = await request<{ data: RetailPublicationResult }>(
        token,
        '/api/v1/admin/pricing/standard-prices',
        'POST',
        input,
      );
      if (
        !result.data?.price_id ||
        !result.data.revision ||
        typeof result.data.version !== 'string' ||
        !/^\d+$/.test(result.data.version) ||
        BigInt(result.data.version) !== BigInt(input.expected_version) + 1n
      ) {
        throw new Error('Publication response could not be confirmed.');
      }
      onSaved();
    } catch (failure) {
      const uncertain =
        writeMayHaveCommitted(failure) ||
        !(failure instanceof Error) ||
        failure.message === 'Publication response could not be confirmed.';
      if (!uncertain) {
        if (failure instanceof ProviderRequestError && failure.status === 409) {
          setConflict(true);
        } else {
          setAttempt(null);
          key.current = crypto.randomUUID();
        }
      }
      setError(
        (failure instanceof Error ? failure.message : 'Publication outcome unavailable.') +
          (uncertain
            ? ' Retry this submission to confirm the original outcome before starting another publication.'
            : failure instanceof ProviderRequestError && failure.status === 409
              ? ' Close and refresh current prices before editing again.'
              : ' Correct the fields and submit again. Your draft has been preserved.'),
      );
    } finally {
      publishingRef.current = false;
      setBusy(false);
    }
  }

  const publishDisabled =
    busy ||
    conflict ||
    !model ||
    (!attempt && draftScheduleResult.invalid) ||
    (Boolean(original) && !attempt && scheduleChanges.length === 0) ||
    (hasZeroBaseRate && !zeroConfirmed);

  const isRevision = Boolean(previous);

  return (
    <Dialog open={open} onOpenChange={value => { if (!value) requestClose(); }}>
      <DialogContent
        onCloseAutoFocus={onCloseAutoFocus}
        className={`w-[calc(100vw-2rem)] ${isRevision ? 'sm:max-w-md' : 'sm:max-w-2xl'}`}
      >
        <DialogHeader>
          <DialogTitle>
            {isRevision
              ? uiT('Adjust price', '调整价格')
              : uiT('Publish text standard price')}
          </DialogTitle>
          <DialogDescription className="sr-only">
            {isRevision
              ? `${model} · ${formatCurrencyPerMillion(currency, locale)}`
              : uiT('Publish a standard selling price for new requests.', '发布面向新请求的标准售价。')}
          </DialogDescription>
        </DialogHeader>

        {/* BS1 (.159 P0): Never implicitly submit on Enter inside form fields or IME! */}
        <form
          className="space-y-4"
          onSubmit={event => event.preventDefault()}
          onKeyDown={preventImplicitPriceFormSubmit}
          onChange={() => {
            setDirty(true);
            setError('');
          }}
        >
          {isRevision ? (
            <div className="space-y-0.5">
              <p className="text-[15px] font-semibold text-foreground break-words">{model}</p>
              <p className="text-xs text-muted-foreground">
                {formatCurrencyPerMillion(currency, locale)}
              </p>
            </div>
          ) : (
            <>
              <div className="space-y-2">
                <Label>{uiT('Model')}</Label>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button
                      type="button"
                      variant="outline"
                      disabled={locked || !!modelsError}
                      aria-label={uiT('Standard price model')}
                    >
                      {model || uiT('Choose registered model')}
                      <IconChevronDown size={16} />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent
                    align="start"
                    className="max-h-80 max-w-[calc(100vw-2rem)] overflow-y-auto"
                  >
                    <Input
                      aria-label={uiT('Filter registered models')}
                      placeholder={uiT('Filter models')}
                      value={query}
                      onChange={event => setQuery(event.target.value)}
                      onKeyDown={event => {
                        if (event.key.length === 1 || event.key === 'Backspace' || event.key === 'Delete') {
                          event.stopPropagation();
                        }
                      }}
                    />
                    <DropdownMenuRadioGroup
                      value={model}
                      onValueChange={value => {
                        setDirty(true);
                        setModel(value);
                      }}
                    >
                      {models
                        .filter(name => name.toLowerCase().includes(query.trim().toLowerCase()))
                        .map(name => (
                          <DropdownMenuRadioItem key={name} value={name}>
                            {name}
                          </DropdownMenuRadioItem>
                        ))}
                    </DropdownMenuRadioGroup>
                    {!models.length && (
                      <p className="p-2 text-sm">{uiT('No registered shared models loaded.')}</p>
                    )}
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
              {modelsError && (
                <Alert variant="destructive">
                  <AlertDescription>{uiT(modelsError)}</AlertDescription>
                </Alert>
              )}
              <p className="text-xs text-muted-foreground">
                {currency
                  ? formatCurrencyPerMillion(currency, locale)
                  : `${uiT('Currency:')} ${uiT('configure in Admin')}`}
              </p>
            </>
          )}

          {isRevision ? (
            <>
              <div className="grid grid-cols-2 gap-3">
                <div className="grid gap-2">
                  <Label htmlFor="standard-prompt_rate">{uiT('Input', '输入')}</Label>
                  <Input
                    id="standard-prompt_rate"
                    inputMode="decimal"
                    value={rates.prompt_rate}
                    disabled={locked}
                    onChange={event =>
                      setRates(current => ({ ...current, prompt_rate: event.target.value }))
                    }
                  />
                </div>
                <div className="grid gap-2">
                  <Label htmlFor="standard-completion_rate">{uiT('Output', '输出')}</Label>
                  <Input
                    id="standard-completion_rate"
                    inputMode="decimal"
                    value={rates.completion_rate}
                    disabled={locked}
                    onChange={event =>
                      setRates(current => ({ ...current, completion_rate: event.target.value }))
                    }
                  />
                </div>
              </div>

              {/* BS1 440: Keep extra charge types folded with an active count summary; preserve hidden rates */}
              <details className="group rounded-lg">
                <summary className="flex cursor-pointer items-center gap-1.5 text-sm font-medium text-foreground select-none">
                  <IconChevronDown
                    size={15}
                    className="text-muted-foreground transition-transform group-open:rotate-180"
                    aria-hidden="true"
                  />
                  <span>{uiT('Other billing terms', '其他计费项')}</span>
                  {activeExtraCount > 0 && (
                    <span className="text-xs font-normal text-muted-foreground">
                      {uiF('· {0} active', [activeExtraCount])}
                    </span>
                  )}
                </summary>
                <div className="mt-3 space-y-4 rounded-xl border border-border/70 bg-muted/20 p-3.5">
                  <div className="grid gap-3 sm:grid-cols-3">
                    <div className="grid gap-2">
                      <Label htmlFor="standard-cached_prompt_rate">
                        {uiT('Cache read', '缓存读取')}
                      </Label>
                      <Input
                        id="standard-cached_prompt_rate"
                        inputMode="decimal"
                        value={rates.cached_prompt_rate}
                        placeholder={rates.prompt_rate}
                        disabled={locked}
                        onChange={event =>
                          setRates(current => ({
                            ...current,
                            cached_prompt_rate: event.target.value,
                          }))
                        }
                      />
                    </div>
                    <div className="grid gap-2">
                      <Label htmlFor="standard-cache_write_prompt_rate">
                        {uiT('Cache write', '缓存写入')}
                      </Label>
                      <Input
                        id="standard-cache_write_prompt_rate"
                        inputMode="decimal"
                        value={rates.cache_write_prompt_rate}
                        placeholder={rates.prompt_rate}
                        disabled={locked}
                        onChange={event =>
                          setRates(current => ({
                            ...current,
                            cache_write_prompt_rate: event.target.value,
                          }))
                        }
                      />
                    </div>
                    <div className="grid gap-2">
                      <Label htmlFor="standard-reasoning_completion_rate">
                        {uiT('Reasoning', '推理输出')}
                      </Label>
                      <Input
                        id="standard-reasoning_completion_rate"
                        inputMode="decimal"
                        value={rates.reasoning_completion_rate}
                        placeholder={rates.completion_rate}
                        disabled={locked}
                        onChange={event =>
                          setRates(current => ({
                            ...current,
                            reasoning_completion_rate: event.target.value,
                          }))
                        }
                      />
                    </div>
                  </div>
                  <div className="grid gap-3 sm:grid-cols-2">
                    <div className="grid gap-2">
                      <Label htmlFor="standard-fee">{uiT('Request fee')}</Label>
                      <Input
                        id="standard-fee"
                        value={fee}
                        disabled={locked}
                        inputMode="decimal"
                        onChange={event => setFee(event.target.value)}
                      />
                    </div>
                    <div className="grid gap-2">
                      <Label htmlFor="standard-minimum">{uiT('Minimum charge')}</Label>
                      <Input
                        id="standard-minimum"
                        value={minimum}
                        disabled={locked}
                        inputMode="decimal"
                        onChange={event => setMinimum(event.target.value)}
                      />
                    </div>
                  </div>
                  <ContextTierFields
                    tiers={tiers}
                    setTiers={setTiers}
                    previous={original?.context_tiers}
                    locked={locked}
                    onDirty={() => setDirty(true)}
                  />
                  <div className="grid gap-2">
                    <Label htmlFor="standard-reason">{uiT('Note (optional)')}</Label>
                    <Input
                      id="standard-reason"
                      value={reason}
                      maxLength={500}
                      disabled={locked}
                      onChange={event => setReason(event.target.value)}
                    />
                  </div>
                </div>
              </details>
            </>
          ) : (
            <>
              <h3 className="font-medium">
                {uiT('Base rates', '基础单价')}
                {tiers.length > 0 && ' · ' + tokenBand('0', tiers[0].minimum_input_tokens) + ' ' + uiT('Tokens')}
              </h3>
              <TextRateBand
                id="standard"
                rates={rates}
                disabled={locked}
                onChange={(field, value) => setRates(current => ({ ...current, [field]: value }))}
              />
              <ContextTierFields
                tiers={tiers}
                setTiers={setTiers}
                locked={locked}
                onDirty={() => setDirty(true)}
              />
              <div className="grid gap-4 sm:grid-cols-2">
                <div className="space-y-2">
                  <Label htmlFor="standard-fee">{uiT('Request fee')}</Label>
                  <Input
                    id="standard-fee"
                    value={fee}
                    disabled={locked}
                    inputMode="decimal"
                    onChange={event => setFee(event.target.value)}
                  />
                </div>
                <div className="space-y-2">
                  <Label htmlFor="standard-minimum">{uiT('Minimum charge')}</Label>
                  <Input
                    id="standard-minimum"
                    value={minimum}
                    disabled={locked}
                    inputMode="decimal"
                    onChange={event => setMinimum(event.target.value)}
                  />
                </div>
              </div>
              <div className="space-y-2">
                <Label htmlFor="standard-reason">{uiT('Note (optional)')}</Label>
                <Input
                  id="standard-reason"
                  value={reason}
                  maxLength={500}
                  disabled={locked}
                  onChange={event => setReason(event.target.value)}
                />
              </div>
            </>
          )}

          {/* BS1 441: In-dialog live diff of changes + exact usage comparison (only when valid & compatible) */}
          {isRevision && scheduleChanges.length > 0 && (
            <div
              data-testid="price-change-impact"
              className="space-y-1.5 rounded-xl border border-border/80 bg-card px-4 py-3 text-sm"
            >
              <div className="space-y-0.5">
                {scheduleChanges.map(change => (
                  <p key={change.key} className="font-semibold text-foreground tabular-nums">
                    {change.summary}
                  </p>
                ))}
              </div>
              {usageComparison && (
                <p className="text-xs leading-relaxed text-muted-foreground tabular-nums">
                  {uiF(
                    'Last call used {0} input and {1} output tokens. The same usage changes from {2} to {3}.',
                    [
                      BigInt(usageComparison.promptTokens).toLocaleString(locale),
                      BigInt(usageComparison.completionTokens).toLocaleString(locale),
                      formatStatementMoney(usageComparison.oldAmountNanos, currency),
                      formatStatementMoney(usageComparison.newAmountNanos, currency),
                    ],
                  )}
                </p>
              )}
            </div>
          )}

          {draftBelowCost.length > 0 && (
            <Alert variant="destructive" data-testid="text-editor-below-cost-alert">
              <IconAlertTriangle size={16} aria-hidden="true" />
              <AlertDescription className="space-y-2.5">
                <p className="font-medium">
                  {uiT(
                    'One or more rates are below active Provider purchase cost',
                    '部分费率低于当前供应商生效采购成本',
                  )}
                </p>
                <ul className="space-y-0.5 text-xs tabular-nums">
                  {draftBelowCost.slice(0, 4).map(issue => (
                    <li key={`${issue.dimension}:${issue.minimum_input_tokens}`}>
                      {uiT(issue.dimension)}
                      {issue.minimum_input_tokens !== '0'
                        ? ` (≥ ${BigInt(issue.minimum_input_tokens).toLocaleString()})`
                        : ''}
                      {': '}
                      {money(issue.current, currency)} &lt; {money(issue.target, currency)}
                    </li>
                  ))}
                </ul>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="bg-background/90 text-foreground hover:bg-background"
                  disabled={locked}
                  onClick={matchPurchaseFloor}
                >
                  {uiT('Match purchase cost', '对齐至不低于采购价')}
                </Button>
              </AlertDescription>
            </Alert>
          )}

          {hasZeroBaseRate && (
            <Alert variant="destructive">
              <IconAlertTriangle size={16} aria-hidden="true" />
              <AlertDescription className="space-y-3">
                <div className="flex items-start gap-2">
                  <Checkbox
                    id="standard-confirm-zero"
                    checked={zeroConfirmed}
                    disabled={locked}
                    onCheckedChange={checked => setZeroConfirmed(checked === true)}
                  />
                  <Label htmlFor="standard-confirm-zero" className="text-sm font-medium text-foreground">
                    {uiT('Confirm zero-priced base rates', '确认将上述零价基础费率按免费发布')}
                  </Label>
                </div>
              </AlertDescription>
            </Alert>
          )}

          <p className="text-xs leading-relaxed text-muted-foreground">
            {uiT(
              'New standard price takes effect immediately and applies to new requests only.',
              '新标准价发布后立即生效，仅影响新请求。',
            )}
          </p>

          {error && (
            <Alert variant="destructive">
              <AlertDescription>{uiT(error)}</AlertDescription>
            </Alert>
          )}

          {confirmDiscard ? <DialogFooter key="discard" className="flex-col-reverse gap-2 sm:flex-row sm:justify-end">
              <Button type="button" variant="outline" onClick={() => onClose(false)}>
                {uiT('Discard changes', '放弃修改')}
              </Button>
              <Button type="button" autoFocus onClick={() => setConfirmDiscard(false)}>
                {uiT('Keep editing', '继续编辑')}
              </Button>
            </DialogFooter> : (
            <DialogFooter key="publish" className="flex-col-reverse gap-2 sm:flex-row sm:justify-end">
              <Button
                type="button"
                variant="outline"
                disabled={busy}
                className="w-full sm:w-auto"
                onClick={requestClose}
              >
                {isRevision ? uiT('Cancel', '取消') : uiT('Close')}
              </Button>
              <Button
                type="button"
                disabled={publishDisabled}
                className="w-full sm:w-auto"
                onKeyDown={blockRepeatedButtonActivation}
                onClick={() => void publish()}
              >
                {busy
                  ? uiT('Publishing…')
                  : attempt
                    ? uiT('Retry exact publication')
                    : isRevision
                      ? uiT('Publish new price', '发布新价格')
                      : uiT('Publish standard price')}
              </Button>
            </DialogFooter>
          )}
        </form>
      </DialogContent>
    </Dialog>
  );
}
