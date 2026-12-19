import { readLocale as readUILocale, translateUI } from '@/shell/ui-locale';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { IconChevronDown } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { ProviderRequestError, request, writeMayHaveCommitted } from '@/features/providers/api';
import { amountFromNanos, amountToNanos, money } from '@/lib/money';
import { compactMediaAmount, mediaQuantityInput, mediaAmountUnits, mediaRoundingLabels } from '@/lib/media-price';
import { retailCustomers, type RetailCustomer } from './api';
import type { PricingHealth } from './pricing-health';
import { findBelowCostDimensions, maxPurchaseScheduleFromHealth } from './schedule-floor';
import { categories, checkedRates, ratesFrom, type Rates } from './text-terms';
import { blockInputEnterSubmit } from './text-diff';
import type { RetailPriceRecord, RetailPromotionPage, RetailPromotionPublication, RetailPublicationResult, RetailSchedule } from '@niu-io/sdk/admin';

function discountedRates(draft: Rates, original: Parameters<typeof ratesFrom>[0]) {
  const rates = checkedRates(draft);
  for (const [key] of categories) {
    const before = original?.[key] ?? null, after = rates[key];
    if (before === null ? after !== null : after === null || BigInt(after) > BigInt(before)) throw new Error(translateUI('Result rates must preserve every original category and cannot exceed its original price.'));
  }
  return rates;
}
function epoch(value: string): string {
  const seconds = Math.floor(Date.parse(value) / 1000);
  if (!Number.isSafeInteger(seconds) || seconds < 0 || seconds > 253402300799) throw new Error(translateUI('Choose a valid start and end time.'));
  return String(seconds);
}
/** Explicit results relative to one immutable undiscounted standard revision. */
export function PromotionEditor({ token, baseline, pricingHealth, onClose, onSaved }: { token: string; baseline: RetailPriceRecord; pricingHealth?: PricingHealth; onClose: () => void; onSaved: () => void }) {
  const { t: uiT, format: uiF } = useUILocale();
  const text = baseline.schedule.kind === 'text' ? baseline.schedule : null, media = baseline.schedule.kind === 'media' ? baseline.schedule : null;
  const [rates, setRates] = useState(() => ratesFrom(text ?? undefined));
  const [tiers, setTiers] = useState(() => (text?.context_tiers ?? []).map(tier => ratesFrom(tier)));
  const [fee, setFee] = useState(amountFromNanos(text?.request_fee_nanos ?? '0')), [minimum, setMinimum] = useState(amountFromNanos(text?.minimum_charge_nanos ?? '0'));
  const [amount, setAmount] = useState(media ? compactMediaAmount(media.amount_units, media.decimal_places) : '');
  const [scope, setScope] = useState('global'), [customers, setCustomers] = useState<RetailCustomer[]>([]), [customersError, setCustomersError] = useState(''), [query, setQuery] = useState('');
  const [from, setFrom] = useState(''), [until, setUntil] = useState(''), [reason, setReason] = useState('');
  const [subsidyConfirmed, setSubsidyConfirmed] = useState(false);
  const [expectedVersion, setExpectedVersion] = useState(baseline.version);
  const [conflictNotice, setConflictNotice] = useState('');
  const [busy, setBusy] = useState(false), [conflict, setConflict] = useState(false), [error, setError] = useState('');
  const [attempt, setAttempt] = useState<RetailPromotionPublication | null>(null); const key = useRef(crypto.randomUUID());
  useEffect(() => {
    const controller = new AbortController(); void retailCustomers(token, controller.signal).then(rows => { if (!controller.signal.aborted) setCustomers(rows); }).catch(failure => { if (!controller.signal.aborted) setCustomersError(failure instanceof Error ? failure.message : uiT('Customers unavailable.')); });
    return () => controller.abort();
  }, [token]);
  const selected = customers.find(row => row.organization_id === scope), locked = busy || conflict || !!attempt;
  const duplicateName = (row: RetailCustomer) => customers.some(other => other.organization_id !== row.organization_id && other.organization_name.trim() === row.organization_name.trim());
  const ambiguous = (row: RetailCustomer) => customers.some(other => other.organization_id !== row.organization_id && other.organization_name === row.organization_name && other.created_at === row.created_at);

  const purchaseFloor = text ? maxPurchaseScheduleFromHealth(pricingHealth) : null;
  const draftBelowCost = (() => {
    if (!text || !purchaseFloor) return [];
    try {
      const baseChecked = checkedRates(rates);
      const tierChecked = text.context_tiers.map((tier, index) => ({
        minimum_input_tokens: tier.minimum_input_tokens,
        ...checkedRates(tiers[index]),
      }));
      return findBelowCostDimensions({ ...baseChecked, context_tiers: tierChecked }, purchaseFloor);
    } catch {
      return [];
    }
  })();
  const isGlobalBelowCost = scope === 'global' && draftBelowCost.length > 0;
  const belowCostBlocked = isGlobalBelowCost && !subsidyConfirmed;

  async function publish(event: FormEvent) {
    event.preventDefault(); if (busy || conflict) return;
    if (belowCostBlocked) {
      setError(uiT('This all-customer promotion falls below active purchase cost. Raise the rates or confirm bounded subsidy authorization below before publishing.'));
      return;
    }
    let input = attempt;
    if (!input) {
      try {
        const note = reason.trim(), effective_from = epoch(from), effective_until = epoch(until);
        if (BigInt(effective_until) <= BigInt(effective_from)) throw new Error(uiT('End must follow start.'));
        if (!note || [...note].length > 500 || /[\u0000-\u001f\u007f-\u009f]/.test(note)) throw new Error(uiT('Enter a single-line reason of up to 500 characters.'));
        if (scope !== 'global' && (!selected || ambiguous(selected))) throw new Error(uiT('Choose an unambiguous named customer.'));
        let schedule: RetailSchedule;
        if (text) {
          const request_fee_nanos = amountToNanos(fee, true), minimum_charge_nanos = amountToNanos(minimum, true);
          if (BigInt(request_fee_nanos) > BigInt(text.request_fee_nanos) || BigInt(minimum_charge_nanos) > BigInt(text.minimum_charge_nanos)) throw new Error(uiT('Result fees and minimum cannot exceed the original standard.'));
          schedule = { kind: 'text', ...discountedRates(rates, text), request_fee_nanos, minimum_charge_nanos, context_tiers: text.context_tiers.map((tier, index) => ({ minimum_input_tokens: tier.minimum_input_tokens, ...discountedRates(tiers[index], tier) })) };
        } else if (media) {
          const amount_units = mediaAmountUnits(amount, media.decimal_places);
          if (BigInt(amount_units) > BigInt(media.amount_units)) throw new Error(uiT('Result price cannot exceed the original standard.'));
          schedule = { ...media, amount_units };
        } else throw new Error(uiT('Original selling terms unavailable.'));
        input = { baseline_revision: baseline.revision, customer_organization_id: scope === 'global' ? null : scope, schedule, effective_from, effective_until, expected_version: expectedVersion, idempotency_key: key.current, reason: note };
      } catch (failure) { setError(failure instanceof Error ? failure.message : uiT('Invalid promotion.')); return; }
    }
    setAttempt(input); setBusy(true); setError('');
    try {
      const result = await request<{ data: RetailPublicationResult }>(token, '/api/v1/admin/pricing/standard-prices/' + encodeURIComponent(baseline.price_id) + '/promotions', 'POST', input);
      if (result.data?.price_id !== baseline.price_id || !result.data.revision || BigInt(result.data.version) !== BigInt(input.expected_version) + 1n) throw new Error(uiT('Publication response could not be confirmed.'));
      onSaved();
    } catch (failure) {
      const uncertain = writeMayHaveCommitted(failure);
      if (!uncertain && failure instanceof ProviderRequestError && failure.status === 409) {
        try {
          const latestPage = await request<RetailPromotionPage>(
            token,
            '/api/v1/admin/pricing/standard-prices/' + encodeURIComponent(baseline.price_id) + '/promotions?limit=1',
            'GET',
          );
          if (latestPage?.current_version) {
            setExpectedVersion(latestPage.current_version);
            setAttempt(null);
            key.current = crypto.randomUUID();
            setConflictNotice(
              uiF(
                'Pricing state updated to v{0} in another window. Your promotion draft has been preserved; review and click Publish to apply.',
                [latestPage.current_version],
              ),
            );
            setError('');
            return;
          }
        } catch {
          // Fall through to conflict message if latest state cannot be fetched.
        }
        setConflict(true);
      } else if (!uncertain) {
        setAttempt(null); key.current = crypto.randomUUID();
      }
      setError((failure instanceof Error ? uiT(failure.message) : uiT('Publication outcome unavailable.', '未能确认发布结果。')) + ' ' + (uncertain ? uiT('Keep this form open and retry its exact original submission.') : failure instanceof ProviderRequestError && failure.status === 409 ? uiT('Close and refresh prices/history before another edit.') : uiT('Correct the fields and submit again. Your draft has been preserved.')));
    } finally { setBusy(false); }
  }
  return <Dialog open onOpenChange={open => { if (!open && !busy && (!attempt || conflict)) onClose(); }}><DialogContent className="sm:max-w-3xl"><DialogHeader><DialogTitle>{uiT("Publish promotion")}</DialogTitle><DialogDescription>{baseline.model_alias} · {baseline.currency}{uiT(". Original standard published")}{" "}{new Date(baseline.published_at).toLocaleString(readUILocale())}</DialogDescription></DialogHeader><form className="space-y-4" onKeyDown={blockInputEnterSubmit} onSubmit={event => void publish(event)}>
    <div className="space-y-2"><Label>{uiT("Applies to")}</Label><DropdownMenu><DropdownMenuTrigger asChild><Button type="button" variant="outline" disabled={locked} aria-label={uiT("Promotion customer scope")}>{scope === 'global' ? uiT("All customers") : selected?.organization_name || uiT("Customer unavailable")}<IconChevronDown size={16} /></Button></DropdownMenuTrigger><DropdownMenuContent align="start" collisionPadding={8} className="max-h-80 max-w-[calc(100vw-2rem)] overflow-y-auto"><Input aria-label={uiT("Filter promotion customers")} placeholder={uiT("Filter customers")} value={query} onChange={event => setQuery(event.target.value)} onKeyDown={event => { if (event.key.length === 1 || event.key === 'Backspace' || event.key === 'Delete') event.stopPropagation(); }} /><DropdownMenuRadioGroup value={scope} onValueChange={value => { setScope(value); setSubsidyConfirmed(false); setError(''); }}><DropdownMenuRadioItem value="global">{uiT("All customers")}</DropdownMenuRadioItem>{customers.filter(row => row.organization_name.toLowerCase().includes(query.trim().toLowerCase())).map(row => <DropdownMenuRadioItem key={row.organization_id} value={row.organization_id} disabled={ambiguous(row)}><span>{row.organization_name}{duplicateName(row) && <span className="block text-xs text-muted-foreground">{uiT("Created")}{" "}{new Date(row.created_at).toLocaleDateString(readUILocale())}{ambiguous(row) ? uiT("· Rename to distinguish") : ''}</span>}</span></DropdownMenuRadioItem>)}</DropdownMenuRadioGroup></DropdownMenuContent></DropdownMenu></div>
    {customersError && <Alert variant="destructive"><AlertDescription>{customersError}{" "}{uiT("Customer-specific publication requires a confirmed target.")}</AlertDescription></Alert>}
    <div className="grid gap-4 sm:grid-cols-2"><div className="space-y-2"><Label htmlFor="promotion-from">{uiT("Starts")}</Label><Input id="promotion-from" type="datetime-local" step={1} value={from} disabled={locked} onChange={event => { setFrom(event.target.value); setError(''); }} /></div><div className="space-y-2"><Label htmlFor="promotion-until">{uiT("Ends")}</Label><Input id="promotion-until" type="datetime-local" step={1} value={until} disabled={locked} onChange={event => { setUntil(event.target.value); setError(''); }} /></div></div><p className="text-sm text-muted-foreground">{Intl.DateTimeFormat().resolvedOptions().timeZone}</p>
    {text && <><div className="grid gap-4 sm:grid-cols-2">{categories.filter(([field]) => text[field] != null).map(([field, label]) => <div key={field} className="space-y-2"><Label htmlFor={'promotion-' + field}>{uiT(label)}</Label><Input id={'promotion-' + field} inputMode="decimal" value={rates[field]} disabled={locked || text[field] === null} onChange={event => { setRates(current => ({ ...current, [field]: event.target.value })); setSubsidyConfirmed(false); setError(''); }} /><p className="text-xs text-muted-foreground">{uiT("Original:")}{" "}{text[field] === null ? uiT("Ordinary pricing, unchanged") : money(text[field], baseline.currency)}</p></div>)}</div><div className="grid gap-4 sm:grid-cols-2"><div className="space-y-2"><Label htmlFor="promotion-fee">{uiT("Result request fee")}</Label><Input id="promotion-fee" value={fee} disabled={locked} inputMode="decimal" onChange={event => { setFee(event.target.value); setError(''); }} /><p className="text-xs text-muted-foreground">{uiT("Original:")}{" "}{money(text.request_fee_nanos, baseline.currency)}</p></div><div className="space-y-2"><Label htmlFor="promotion-minimum">{uiT("Result minimum charge")}</Label><Input id="promotion-minimum" value={minimum} disabled={locked} inputMode="decimal" onChange={event => { setMinimum(event.target.value); setError(''); }} /><p className="text-xs text-muted-foreground">{uiT("Original:")}{" "}{money(text.minimum_charge_nanos, baseline.currency)}</p></div></div>{text.context_tiers.map((tier, index) => <section key={`tier-${tier.minimum_input_tokens}`} className="space-y-3 border-b pb-4"><p className="font-medium">{uiT("From")}{" "}{tier.minimum_input_tokens}{" "}{uiT("input tokens")}</p><div className="grid gap-4 sm:grid-cols-2">{categories.filter(([field]) => tier[field] != null).map(([field, label]) => <div key={field} className="space-y-2"><Label htmlFor={`promotion-tier-${index}-${field}`}>{uiT(label)}</Label><Input id={`promotion-tier-${index}-${field}`} value={tiers[index][field]} inputMode="decimal" disabled={locked || tier[field] == null} onChange={event => { setTiers(current => current.map((value, i) => i === index ? { ...value, [field]: event.target.value } : value)); setSubsidyConfirmed(false); setError(''); }} /><p className="text-xs text-muted-foreground">{uiT("Original:")}{" "}{tier[field] == null ? uiT("Ordinary pricing, unchanged") : money(tier[field], baseline.currency)}</p></div>)}</div></section>)}</>}
    {media && <><div className="space-y-2"><Label htmlFor="promotion-media-price">{uiT("Result media price in")}{" "}{baseline.currency}</Label><Input id="promotion-media-price" value={amount} disabled={locked} inputMode="decimal" onChange={event => { setAmount(event.target.value); setError(''); }} /><p className="text-sm text-muted-foreground">{uiT("Original:")}{" "}{baseline.currency} {compactMediaAmount(media.amount_units, media.decimal_places)}{" "}{uiT("per")}{" "}{mediaQuantityInput(media.per_quantity)} {uiT(media.meter)}.</p></div><p className="text-sm text-muted-foreground">{media.dimensions.channel} · {media.dimensions.resolution} · {media.dimensions.reference_video ? uiT("Reference video") : uiT("No reference video")}{" "}{media.minimum_quantity.numerator !== "0" && <>{uiT("· Minimum")}{" "}{mediaQuantityInput(media.minimum_quantity)} {uiT(media.meter)}{" "}</>}{uiT("· Rounding")}{" "}{uiT(mediaRoundingLabels[media.rounding])}</p></>}
    {draftBelowCost.length > 0 && (
      <Alert variant="destructive" data-testid="promotion-below-cost-warning">
        <AlertTitle>{uiT("Below active purchase cost")}</AlertTitle>
        <AlertDescription className="space-y-2">
          <p>
            {scope === 'global'
              ? uiT("This promotion applies to all customers and prices one or more dimensions below active Provider purchase cost. Confirm bounded subsidy authorization or raise the rates above cost.")
              : uiT("One or more promotional rates fall below active Provider purchase cost.")}
          </p>
          <ul className="list-disc space-y-1 pl-4 text-xs tabular-nums">
            {draftBelowCost.map(item => (
              <li key={`${item.dimension}-${item.minimum_input_tokens}-${item.current}-${item.target}`}>
                {uiF("{0}: promotional {1} vs purchase cost {2}", [
                  item.minimum_input_tokens !== '0'
                    ? `${uiT(item.dimension)} (≥ ${BigInt(item.minimum_input_tokens).toLocaleString()})`
                    : uiT(item.dimension),
                  money(item.current, baseline.currency),
                  money(item.target, baseline.currency),
                ])}
              </li>
            ))}
          </ul>
          {scope === 'global' && (
            <div className="flex items-start gap-2 pt-1">
              <Checkbox
                id="promotion-subsidy-confirm"
                checked={subsidyConfirmed}
                disabled={locked}
                onCheckedChange={checked => { setSubsidyConfirmed(checked === true); setError(''); }}
              />
              <Label htmlFor="promotion-subsidy-confirm" className="text-xs font-medium leading-snug">
                {uiT("I authorize this finite below-cost subsidy for all customers during the selected period.")}
              </Label>
            </div>
          )}
        </AlertDescription>
      </Alert>
    )}
    <div className="space-y-2"><Label htmlFor="promotion-reason">{uiT("Reason")}</Label><Input id="promotion-reason" maxLength={500} value={reason} disabled={locked} onChange={event => { setReason(event.target.value); setError(''); }} /></div>
    {conflictNotice && <Alert variant="destructive"><AlertDescription>{conflictNotice}</AlertDescription></Alert>}
    {error && <Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>}<div className="flex flex-wrap justify-end gap-2"><Button type="button" variant="outline" disabled={busy || (!!attempt && !conflict)} onClick={onClose}>{uiT("Close")}</Button><Button type="submit" disabled={busy || conflict || belowCostBlocked}>{busy ? uiT("Publishing…") : attempt ? uiT("Retry exact promotion") : uiT("Publish promotion")}</Button></div>
  </form></DialogContent></Dialog>;
}
