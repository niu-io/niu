import { useLocale as useUILocale } from '@/shell/ui-locale';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { IconAlertTriangle, IconCheck, IconChevronDown } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { ProviderRequestError, request, writeMayHaveCommitted } from '@/features/providers/api';
import { amountFromNanos, amountToNanos, money } from '@/lib/money';
import { fetchAllStandardTextPrices, lookupProviderDefaultTextSchedule, registeredTextModelChoices } from './api';
import type { PricingHealth } from './pricing-health';
import {
  findBelowCostDimensions,
  floorSellingScheduleToPurchase,
  maxPurchaseScheduleFromHealth,
  type ComparableTextSchedule,
} from './schedule-floor';
import {
  areTextSchedulesEquivalent,
  blockInputEnterSubmit,
  diffTextSchedules,
} from './text-diff';
import type { RetailPriceRecord, RetailPublicationResult, RetailStandardPublication } from '@niu-io/sdk/admin';

import { ContextTierFields, TextRateBand } from './text-rate-band';
import { tokenBand, ratesFrom, checkedRates, checkedTiers, type Rates, type TextSchedule, type Tier } from './text-terms';

type ConflictState =
  | null
  | { kind: 'checking' }
  | { kind: 'rebased'; latest: RetailPriceRecord }
  | { kind: 'equivalent'; latest: RetailPriceRecord }
  | { kind: 'refresh_failed'; message: string };

/** Full text selling terms; optional categories stay distinct from explicit zero. */
export function TextStandardEditor({ token, previous, initialModel = '', open = true, onCloseAutoFocus, onClose, onSaved }: { token: string; previous: (RetailPriceRecord & { pricing_health?: PricingHealth }) | null; initialModel?: string; open?: boolean; onCloseAutoFocus?: (event: Event) => void; onClose: (pending: boolean, conflict?: boolean) => void; onSaved: () => void }) {
  const { t: uiT, format: uiF } = useUILocale();
  const [activePrevious, setActivePrevious] = useState<(RetailPriceRecord & { pricing_health?: PricingHealth }) | null>(previous);
  const original = activePrevious?.schedule.kind === 'text' ? activePrevious.schedule : undefined;
  const [model, setModel] = useState(previous?.model_alias ?? initialModel);
  const { currency: platformCurrency } = usePlatformCurrency();
  const currency = activePrevious?.currency ?? previous?.currency ?? platformCurrency;
  const [models, setModels] = useState<string[]>([]), [modelsError, setModelsError] = useState(''), [query, setQuery] = useState('');
  const [rates, setRates] = useState<Rates>(() => ratesFrom(previous?.schedule.kind === 'text' ? previous.schedule : undefined));
  const [tiers, setTiers] = useState<Tier[]>(() => ((previous?.schedule.kind === 'text' ? previous.schedule.context_tiers : []) ?? []).map(tier => ({ minimum_input_tokens: tier.minimum_input_tokens, rates: ratesFrom(tier) })));
  const [fee, setFee] = useState(amountFromNanos(previous?.schedule.kind === 'text' ? previous.schedule.request_fee_nanos : '0'));
  const [minimum, setMinimum] = useState(amountFromNanos(previous?.schedule.kind === 'text' ? previous.schedule.minimum_charge_nanos : '0'));
  const [reason, setReason] = useState(''), [busy, setBusy] = useState(false), [error, setError] = useState('');
  const [conflictState, setConflictState] = useState<ConflictState>(null);
  const [zeroConfirmed, setZeroConfirmed] = useState(false);
  const [purchaseFloor, setPurchaseFloor] = useState<ComparableTextSchedule | null>(() =>
    maxPurchaseScheduleFromHealth(previous?.pricing_health),
  );
  const [attempt, setAttempt] = useState<RetailStandardPublication | null>(null);
  const key = useRef(crypto.randomUUID());
  const isZeroRateText = (value: string) => {
    const trimmed = value.trim();
    if (!trimmed) return false;
    try { return amountToNanos(trimmed, true) === '0'; } catch { return false; }
  };
  const hasZeroBaseRate = isZeroRateText(rates.prompt_rate) || isZeroRateText(rates.completion_rate);
  useEffect(() => { setZeroConfirmed(false); }, [rates.prompt_rate, rates.completion_rate]);
  useEffect(() => {
    if (previous) return;
    const controller = new AbortController();
    void registeredTextModelChoices(token, controller.signal)
      .then(choices => { if (!controller.signal.aborted) setModels(choices.map(choice => choice.model_alias)); })
      .catch(failure => { if (!controller.signal.aborted) setModelsError(failure instanceof Error ? failure.message : 'Registered models unavailable.'); });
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

  const draftSchedule: TextSchedule | null = useMemo(() => {
    try {
      return {
        kind: 'text',
        ...checkedRates(rates),
        request_fee_nanos: amountToNanos(fee, true),
        minimum_charge_nanos: amountToNanos(minimum, true),
        context_tiers: checkedTiers(tiers),
      };
    } catch {
      return null;
    }
  }, [rates, tiers, fee, minimum]);

  const scheduleChanges = useMemo(
    () => (draftSchedule ? diffTextSchedules(original, draftSchedule) : []),
    [original, draftSchedule],
  );

  const isEquivalentToActive = Boolean(
    conflictState?.kind === 'equivalent' &&
    draftSchedule &&
    original &&
    areTextSchedulesEquivalent(original, draftSchedule),
  );

  function requestClose() {
    if (busy || conflictState?.kind === 'checking') return;
    if (isEquivalentToActive) {
      onSaved();
      return;
    }
    const hadConflict = conflictState !== null;
    if (dirty && !attempt && !hadConflict) setConfirmDiscard(true);
    else onClose(!!attempt && !hadConflict, hadConflict);
  }

  const conflict = conflictState?.kind === 'checking' || conflictState?.kind === 'refresh_failed';
  const locked = busy || !!attempt || conflict;

  const draftBelowCost = (() => {
    if (!purchaseFloor || !draftSchedule) return [];
    return findBelowCostDimensions(draftSchedule, purchaseFloor);
  })();

  function matchPurchaseFloor() {
    if (!purchaseFloor) return;
    try {
      const checked = checkedRates(rates);
      const draftTiers = checkedTiers(tiers);
      const floored = floorSellingScheduleToPurchase({ ...checked, context_tiers: draftTiers }, purchaseFloor);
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

  async function refreshCurrentPriceAfterConflict(submittedSchedule: TextSchedule) {
    setConflictState({ kind: 'checking' });
    const controller = new AbortController();
    try {
      const allPrices = await fetchAllStandardTextPrices(token, controller.signal);
      const latest = allPrices.get(model);
      if (latest && latest.currency === currency && latest.schedule.kind === 'text') {
        setActivePrevious(latest);
        setAttempt(null);
        key.current = crypto.randomUUID();
        if (areTextSchedulesEquivalent(latest.schedule, submittedSchedule)) {
          setConflictState({ kind: 'equivalent', latest });
          setError('');
        } else {
          setConflictState({ kind: 'rebased', latest });
          setError('');
        }
        return;
      }
      setConflictState({
        kind: 'refresh_failed',
        message: uiT(
          'Could not confirm the latest active price for this model. Retry checking current price without losing your draft.',
          '未能核对到该模型的最新生效价格。你的草稿已保留，请重试核对最新价格。',
        ),
      });
    } catch {
      setConflictState({
        kind: 'refresh_failed',
        message: uiT(
          'Could not load the latest active price right now. Your draft has been kept; retry checking current price.',
          '暂时无法读取最新生效价格。你的草稿已保留，请重试核对最新价格。',
        ),
      });
    }
  }

  async function publish(event: FormEvent) {
    event.preventDefault();
    if (busy || conflict || confirmDiscard) return;
    if (isEquivalentToActive) return;
    let input = attempt;
    if (!input) {
      try {
        const note = reason.trim();
        if (!model || !/^[A-Z]{3}$/.test(currency) || [...note].length > 500 || /[\u0000-\u001f\u007f-\u009f]/.test(note)) {
          throw new Error(
            uiT(
              'Choose a model, uppercase three-letter currency and an optional single-line note of up to 500 characters.',
              '请选择模型、三位大写币种，备注需为不超过 500 字的单行文本。',
            ),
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
          expected_version: activePrevious?.version ?? '0',
          idempotency_key: key.current,
          reason: note,
        };
      } catch (failure) {
        setError(failure instanceof Error ? uiT(failure.message) : uiT('Invalid selling terms.', '售价条款无效。'));
        return;
      }
    }
    setAttempt(input);
    setBusy(true);
    setError('');
    try {
      const result = await request<{ data: RetailPublicationResult }>(token, '/api/v1/admin/pricing/standard-prices', 'POST', input);
      if (!result.data?.price_id || !result.data.revision || typeof result.data.version !== 'string' || !/^\d+$/.test(result.data.version) || BigInt(result.data.version) !== BigInt(input.expected_version) + 1n) {
        throw new Error('Publication response could not be confirmed.');
      }
      onSaved();
    } catch (failure) {
      const uncertain = writeMayHaveCommitted(failure) || !(failure instanceof Error) || failure.message === 'Publication response could not be confirmed.';
      if (!uncertain && failure instanceof ProviderRequestError && failure.status === 409 && input.schedule.kind === 'text') {
        await refreshCurrentPriceAfterConflict(input.schedule);
        return;
      }
      if (!uncertain) {
        setAttempt(null);
        key.current = crypto.randomUUID();
      }
      const baseMsg = failure instanceof Error ? uiT(failure.message) : uiT('Publication outcome unavailable.', '未能确认发布结果。');
      const guidance = uncertain
        ? uiT('Retry this submission to confirm the original outcome before starting another publication.', '请先重试本次提交以确认原结果，再发起新发布。')
        : uiT('Correct the fields and submit again. Your draft has been preserved.', '请核对修改后重新提交，你的草稿已保留。');
      setError(`${baseMsg} ${guidance}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog open={open} onOpenChange={value => { if (!value) requestClose(); }}>
      <DialogContent aria-describedby={undefined} onCloseAutoFocus={onCloseAutoFocus} className="w-[calc(100vw-2rem)] sm:max-w-3xl">
        <DialogHeader>
          <DialogTitle>{activePrevious ? uiT('Revise text standard price') : uiT('Publish text standard price')}</DialogTitle>
        </DialogHeader>
        <form
          onChange={() => {
            setDirty(true);
            if (conflictState?.kind === 'equivalent') setConflictState(null);
          }}
          onKeyDown={blockInputEnterSubmit}
          className="space-y-4"
          onSubmit={event => void publish(event)}
        >
          <div className="space-y-2">
            <Label>{uiT('Model')}</Label>
            {activePrevious ? (
              <p className="break-words">{model}</p>
            ) : (
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button type="button" variant="outline" disabled={locked || !!modelsError} aria-label={uiT('Standard price model')}>
                    {model || uiT('Choose registered model')}
                    <IconChevronDown size={16} />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start" className="max-h-80 max-w-[calc(100vw-2rem)] overflow-y-auto">
                  <Input
                    aria-label={uiT('Filter registered models')}
                    placeholder={uiT('Filter models')}
                    value={query}
                    onChange={event => setQuery(event.target.value)}
                    onKeyDown={event => {
                      if (event.key.length === 1 || event.key === 'Backspace' || event.key === 'Delete') event.stopPropagation();
                    }}
                  />
                  <DropdownMenuRadioGroup value={model} onValueChange={value => { setDirty(true); setModel(value); }}>
                    {models.filter(name => name.toLowerCase().includes(query.trim().toLowerCase())).map(name => (
                      <DropdownMenuRadioItem key={name} value={name}>{name}</DropdownMenuRadioItem>
                    ))}
                  </DropdownMenuRadioGroup>
                  {!models.length && <p className="p-2 text-sm">{uiT('No registered shared models loaded.')}</p>}
                </DropdownMenuContent>
              </DropdownMenu>
            )}
          </div>
          {modelsError && <Alert variant="destructive"><AlertDescription>{uiT(modelsError)}</AlertDescription></Alert>}
          <p className="text-sm text-muted-foreground">
            {uiT('Currency:')}{' '}{currency || uiT('configure in Admin')}
            {activePrevious && ` · v${activePrevious.version}`}
          </p>
          <h3 className="font-medium">
            {uiT('Base rates', '基础单价')}
            {tiers.length > 0 && ' · ' + tokenBand('0', tiers[0].minimum_input_tokens) + ' ' + uiT('Tokens')}
          </h3>
          <TextRateBand
            id="standard"
            rates={rates}
            previous={original ? ratesFrom(original) : undefined}
            disabled={locked}
            onChange={(field, value) => setRates(current => ({ ...current, [field]: value }))}
          />

          <ContextTierFields tiers={tiers} setTiers={setTiers} previous={original?.context_tiers} locked={locked} onDirty={() => setDirty(true)} />
          <div className="grid gap-4 sm:grid-cols-2">
            <div className="space-y-2">
              <Label htmlFor="standard-fee">{uiT('Request fee')}</Label>
              <Input id="standard-fee" value={fee} disabled={locked} inputMode="decimal" onChange={event => setFee(event.target.value)} />
            </div>
            <div className="space-y-2">
              <Label htmlFor="standard-minimum">{uiT('Minimum charge')}</Label>
              <Input id="standard-minimum" value={minimum} disabled={locked} inputMode="decimal" onChange={event => setMinimum(event.target.value)} />
            </div>
          </div>
          <div className="space-y-2">
            <Label htmlFor="standard-reason">{uiT('Note (optional)')}</Label>
            <Input id="standard-reason" value={reason} maxLength={500} disabled={locked} onChange={event => setReason(event.target.value)} />
          </div>

          {conflictState?.kind === 'checking' && (
            <Alert role="status">
              <AlertDescription>
                {uiT('Another price update was detected. Checking the latest active price while preserving your draft…', '检测到已有更新价格，正在核对最新生效价格并保留你的草稿…')}
              </AlertDescription>
            </Alert>
          )}

          {conflictState?.kind === 'equivalent' && isEquivalentToActive && (
            <Alert role="status" data-testid="text-editor-conflict-equivalent">
              <IconCheck size={16} aria-hidden="true" />
              <AlertDescription>
                {uiF(
                  'Active standard price v{0} already matches your draft. No additional publication is needed.',
                  [conflictState.latest.version],
                )}
              </AlertDescription>
            </Alert>
          )}

          {conflictState?.kind === 'rebased' && (
            <Alert variant="destructive" data-testid="text-editor-conflict-rebased">
              <IconAlertTriangle size={16} aria-hidden="true" />
              <AlertDescription>
                {uiF(
                  'Standard price was updated to v{0} in another window. Your draft has been preserved and compared against v{0} below. Review the changes and click Publish to apply v{1}.',
                  [conflictState.latest.version, (BigInt(conflictState.latest.version) + 1n).toString()],
                )}
              </AlertDescription>
            </Alert>
          )}

          {conflictState?.kind === 'refresh_failed' && (
            <Alert variant="destructive">
              <IconAlertTriangle size={16} aria-hidden="true" />
              <AlertDescription className="space-y-2">
                <p>{conflictState.message}</p>
                {draftSchedule && (
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    onClick={() => void refreshCurrentPriceAfterConflict(draftSchedule)}
                  >
                    {uiT('Retry checking current price', '重新核对最新价格')}
                  </Button>
                )}
              </AlertDescription>
            </Alert>
          )}

          {draftSchedule && currency && (
            <section
              aria-label={uiT('Publication summary', '发布影响摘要')}
              data-testid="text-editor-diff-summary"
              className="rounded-lg border border-border/70 bg-muted/35 p-3 text-xs space-y-1.5"
            >
              <p className="font-medium text-foreground">
                {activePrevious
                  ? uiF('Effective scope (v{0} → v{1})', [activePrevious.version, (BigInt(activePrevious.version) + 1n).toString()])
                  : uiT('Effective scope (v1)', '生效范围（v1）')}
              </p>
              <p className="text-muted-foreground">
                {uiT(
                  'Applies to new requests for customers without an active custom price or promotion. Existing request charges remain unchanged.',
                  '仅对新发起的、无专属价或促销覆盖的客户请求生效；历史请求与账单不受影响。',
                )}
              </p>
              {scheduleChanges.length > 0 ? (
                <ul className="space-y-0.5 pt-1 tabular-nums">
                  {scheduleChanges.slice(0, 8).map(change => (
                    <li key={change.id}>
                      {uiT(change.label)}
                      {change.bandLabel ? ` (${change.bandLabel})` : ''}:{' '}
                      <span className="text-muted-foreground">
                        {change.before === null ? uiT('Not set', '未设置') : money(change.before, currency)}
                      </span>
                      {' → '}
                      <strong className="text-foreground">
                        {change.after === null ? uiT('Not set', '未设置') : money(change.after, currency)}
                      </strong>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="text-muted-foreground">
                  {uiT('No rate changes compared to the current active version.', '与当前生效版本相比无费率变动。')}
                </p>
              )}
            </section>
          )}

          {draftBelowCost.length > 0 && (
            <Alert variant="destructive" data-testid="text-editor-below-cost-alert">
              <IconAlertTriangle size={16} aria-hidden="true" />
              <AlertDescription className="space-y-2.5">
                <p className="font-medium">
                  {uiT('One or more rates are below active Provider purchase cost', '部分费率低于当前供应商生效采购成本')}
                </p>
                <ul className="space-y-0.5 text-xs tabular-nums">
                  {draftBelowCost.slice(0, 4).map(issue => (
                    <li key={`${issue.dimension}:${issue.minimum_input_tokens}`}>
                      {uiT(issue.dimension)}
                      {issue.minimum_input_tokens !== '0' ? ` (≥ ${BigInt(issue.minimum_input_tokens).toLocaleString()})` : ''}:{' '}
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
                    {uiT('Confirm this $0.00 rate is intentional (free to customers)', '确认将上述 $0.00 零价基础费率按免费发布')}
                  </Label>
                </div>
              </AlertDescription>
            </Alert>
          )}

          {error && <Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>}

          {confirmDiscard ? <DialogFooter key="discard">
              <Button type="button" variant="outline" onClick={() => onClose(false)}>{uiT('Discard changes', '放弃修改')}</Button>
              <Button type="button" autoFocus onClick={() => setConfirmDiscard(false)}>{uiT('Keep editing', '继续编辑')}</Button>
            </DialogFooter> : <DialogFooter key="publish">
              <Button type="button" variant="outline" onClick={requestClose}>
                {isEquivalentToActive ? uiT('Done', '完成') : uiT('Close')}
              </Button>
              {!isEquivalentToActive && (
                <Button
                  type="submit"
                  disabled={busy || conflictState?.kind === 'checking' || conflictState?.kind === 'refresh_failed' || !model || (hasZeroBaseRate && !zeroConfirmed)}
                >
                  {busy
                    ? uiT('Publishing…')
                    : attempt
                      ? uiT('Retry exact publication')
                      : uiT('Publish standard price')}
                </Button>
              )}
            </DialogFooter>}
        </form>
      </DialogContent>
    </Dialog>
  );
}
