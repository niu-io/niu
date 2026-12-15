import { useLocale as useUILocale } from '@/shell/ui-locale';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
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
import {
  fetchCurrentStandardPriceRecord,
  lookupProviderDefaultTextSchedule,
  registeredTextModelChoices,
} from './api';
import type { PricingHealth } from './pricing-health';
import { reconcileTextPriceConflict } from './price-conflict';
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

const RECONCILE_RETRY_DELAYS_MS = [2000, 4000, 8000, 15000, 30000] as const;
const UNCERTAIN_RETRY_DELAYS_MS = [2500, 5000, 10000, 15000, 30000] as const;

/**
 * BS1 (.159 P0, 440–441) + BU1 (.162, 446–447): Single-level standard text price dialog.
 * - Prefills active rates at full server precision; folds extra charge types with an
 *   active summary so hidden rates/tiers/fees are preserved verbatim.
 * - Never submits implicitly on Enter inside inputs or during IME composition; only
 *   deliberate activation of the Publish button can publish.
 * - On HTTP 409 version conflict, automatically reconciles against the current server
 *   version in place: hides stale estimates while fetching, revalidates identity/scope,
 *   keeps draft edits, adopts untouched server fields (including hidden pricing),
 *   recomputes diff & usage comparison against live rates, or shows the clean
 *   already-effective state (`Done`, zero writes).
 * - On ambiguous timeouts/5xx, preserves the exact original publication identity and
 *   automatically retries before permitting any new mutation.
 */
export function TextStandardEditor({
  token,
  previous,
  initialModel = '',
  open = true,
  onCloseAutoFocus,
  onClose,
  onSaved,
  onBaselineRefreshed,
}: {
  token: string;
  previous: (RetailPriceRecord & { pricing_health?: PricingHealth }) | null;
  initialModel?: string;
  open?: boolean;
  onCloseAutoFocus?: (event: Event) => void;
  onClose: (pending: boolean, conflict?: boolean) => void;
  onSaved: () => void;
  onBaselineRefreshed?: () => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const [baseline, setBaseline] = useState<(RetailPriceRecord & { pricing_health?: PricingHealth }) | null>(previous);
  const original = baseline?.schedule.kind === 'text' ? baseline.schedule : undefined;
  const [model, setModel] = useState(previous?.model_alias ?? initialModel);
  const { currency: platformCurrency } = usePlatformCurrency();
  const currency = baseline?.currency ?? platformCurrency;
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
  const [reconciling, setReconciling] = useState(false);
  const [reconcileRetrying, setReconcileRetrying] = useState(false);
  const [conflictNotice, setConflictNotice] = useState('');
  const [tierConflictNotice, setTierConflictNotice] = useState('');
  const [conflictMatchedEffective, setConflictMatchedEffective] = useState(false);
  const [uncertainRetryPending, setUncertainRetryPending] = useState(false);
  const [baselineWasRefreshed, setBaselineWasRefreshed] = useState(false);
  const [zeroConfirmed, setZeroConfirmed] = useState(false);
  const [purchaseFloor, setPurchaseFloor] = useState<ComparableTextSchedule | null>(() =>
    maxPurchaseScheduleFromHealth(previous?.pricing_health),
  );
  const [attempt, setAttempt] = useState<RetailStandardPublication | null>(null);
  const key = useRef(crypto.randomUUID());
  const publishingRef = useRef(false);
  const mountedRef = useRef(true);
  const reconcileAbortRef = useRef<AbortController | null>(null);
  const reconcileTimerRef = useRef<number | null>(null);
  const reconcileAttemptRef = useRef(0);
  const uncertainTimerRef = useRef<number | null>(null);
  const uncertainAttemptRef = useRef(0);
  const lastEditedFieldRef = useRef<{ id: string; start: number | null; end: number | null } | null>(null);

  const latestDraftRef = useRef({
    baseline,
    model,
    currency,
    rates,
    fee,
    minimum,
    tiers,
    locale,
  });
  latestDraftRef.current = {
    baseline,
    model,
    currency,
    rates,
    fee,
    minimum,
    tiers,
    locale,
  };

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      reconcileAbortRef.current?.abort();
      if (reconcileTimerRef.current !== null) {
        window.clearTimeout(reconcileTimerRef.current);
      }
      if (uncertainTimerRef.current !== null) {
        window.clearTimeout(uncertainTimerRef.current);
      }
    };
  }, []);

  const recordEditedField = useCallback((el: HTMLInputElement | null) => {
    if (!el || !el.id) return;
    lastEditedFieldRef.current = {
      id: el.id,
      start: el.selectionStart,
      end: el.selectionEnd,
    };
  }, []);

  const restoreEditedFieldFocus = useCallback(() => {
    const saved = lastEditedFieldRef.current;
    const fallbackId = 'standard-prompt_rate';
    window.requestAnimationFrame(() => {
      if (!mountedRef.current) return;
      const targetId = saved?.id || fallbackId;
      const el = document.getElementById(targetId) as HTMLInputElement | null;
      if (!el || el.disabled) return;
      el.focus({ preventScroll: true });
      if (saved && saved.id === targetId && saved.start != null && saved.end != null) {
        try {
          const maxLen = el.value.length;
          el.setSelectionRange(Math.min(saved.start, maxLen), Math.min(saved.end, maxLen));
        } catch {
          /* ignore non-selectable input types */
        }
      }
    });
  }, []);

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
    if (baseline) return;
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
  }, [token, baseline]);

  useEffect(() => {
    if (baseline || !model || !/^[A-Z]{3}$/.test(currency)) return;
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
  }, [token, baseline, model, currency]);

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
      baseline?.latest_charge,
      currency,
    );
  }, [original, draftScheduleResult.schedule, scheduleChanges.length, baseline?.latest_charge, currency]);

  const activeExtraCount = useMemo(() => {
    if (draftScheduleResult.schedule) {
      return countActiveExtraTextTerms(draftScheduleResult.schedule);
    }
    return original ? countActiveExtraTextTerms(original) : 0;
  }, [draftScheduleResult.schedule, original]);

  const showAlreadyEffective =
    conflictMatchedEffective &&
    scheduleChanges.length === 0 &&
    !reconciling &&
    !attempt &&
    !conflict;

  function requestClose() {
    if (busy) return;
    if (showAlreadyEffective) {
      onClose(false, true);
      return;
    }
    if (hasActualChanges && !attempt && !conflict && !reconciling) setConfirmDiscard(true);
    else onClose(!!attempt && !conflict, conflict || baselineWasRefreshed);
  }

  const locked = busy || !!attempt || conflict || reconciling;
  const draftBelowCost = (() => {
    if (!purchaseFloor || !draftScheduleResult.schedule) return [];
    return findBelowCostDimensions(draftScheduleResult.schedule, purchaseFloor);
  })();

  const clearReconcileTimer = useCallback(() => {
    if (reconcileTimerRef.current !== null) {
      window.clearTimeout(reconcileTimerRef.current);
      reconcileTimerRef.current = null;
    }
  }, []);

  const clearUncertainTimer = useCallback(() => {
    if (uncertainTimerRef.current !== null) {
      window.clearTimeout(uncertainTimerRef.current);
      uncertainTimerRef.current = null;
    }
  }, []);

  const runConflictReconciliation = useCallback(async () => {
    clearReconcileTimer();
    reconcileAbortRef.current?.abort();
    const controller = new AbortController();
    reconcileAbortRef.current = controller;
    setReconciling(true);
    setError('');
    try {
      const snap = latestDraftRef.current;
      const lookupTarget = snap.baseline
        ? { price_id: snap.baseline.price_id }
        : { model_alias: snap.model, currency: snap.currency, kind: 'text' as const };
      const latestRecord = await fetchCurrentStandardPriceRecord(token, lookupTarget, controller.signal);
      if (controller.signal.aborted || !mountedRef.current) return;

      const outcome = reconcileTextPriceConflict({
        previousBaseline: snap.baseline,
        latestRecord,
        expectedIdentity: { model_alias: snap.model, currency: snap.currency },
        draft: {
          rates: snap.rates,
          fee: snap.fee,
          minimum: snap.minimum,
          tiers: snap.tiers,
        },
        locale: snap.locale,
      });

      reconcileAttemptRef.current = 0;
      setReconcileRetrying(false);

      if (outcome.status === 'incompatible') {
        setReconciling(false);
        setConflict(true);
        setConflictNotice('');
        setTierConflictNotice('');
        setConflictMatchedEffective(false);
        setError(
          uiT(
            'The active price scope or billing basis changed and cannot be merged automatically. Your draft has been preserved.',
            '当前价格的适用范围或计价方式已变更，无法自动合并。已保留你的修改内容。',
          ),
        );
        return;
      }

      const nextBaseline: RetailPriceRecord & { pricing_health?: PricingHealth } = {
        ...outcome.latestRecord,
        pricing_health: snap.baseline?.pricing_health,
      };
      setBaseline(nextBaseline);
      setRates(outcome.rebasedRates);
      setFee(outcome.rebasedFee);
      setMinimum(outcome.rebasedMinimum);
      setTiers(outcome.rebasedTiers);
      setBaselineWasRefreshed(true);
      setConflict(false);
      setReconciling(false);
      onBaselineRefreshed?.();

      if (outcome.status === 'already_effective') {
        setConflictNotice('');
        setTierConflictNotice('');
        setConflictMatchedEffective(true);
        setDirty(false);
      } else {
        setConflictMatchedEffective(false);
        setConflictNotice(outcome.notice);
        setTierConflictNotice(
          outcome.incompatibleTiers
            ? uiT(
                'Context tiers also changed on the server and were not merged automatically. Review Other billing terms before publishing.',
                '上下文分档也在其他位置被修改，未自动合并。发布前请先检查其他计费项。',
              )
            : '',
        );
        setDirty(true);
      }
      restoreEditedFieldFocus();
    } catch (failure) {
      if (controller.signal.aborted || !mountedRef.current) return;
      if (failure instanceof ProviderRequestError && (failure.status === 401 || failure.status === 403)) {
        reconcileAttemptRef.current = 0;
        setReconciling(false);
        setReconcileRetrying(false);
        setConflict(true);
        setError(
          uiT(
            'Your administrator permission changed or your session expired. Sign in again to review current prices.',
            '你的管理权限已变更或登录已过期，请重新登录后再查看当前价格。',
          ),
        );
        return;
      }
      // Transient transport / server failure while reconciling: preserve draft, keep
      // stale estimate hidden, and auto-retry with bounded backoff + foreground hooks.
      setReconcileRetrying(true);
      const delay =
        RECONCILE_RETRY_DELAYS_MS[
          Math.min(reconcileAttemptRef.current, RECONCILE_RETRY_DELAYS_MS.length - 1)
        ];
      reconcileAttemptRef.current += 1;
      reconcileTimerRef.current = window.setTimeout(() => {
        if (mountedRef.current) {
          void runConflictReconciliation();
        }
      }, delay);
    }
  }, [clearReconcileTimer, onBaselineRefreshed, restoreEditedFieldFocus, token, uiT]);

  // Foreground / reconnect recovery for transient reconciliation failures (BU1 447).
  useEffect(() => {
    if (!reconcileRetrying || !open) return;
    const retryNow = () => {
      if (document.visibilityState === 'hidden') return;
      void runConflictReconciliation();
    };
    window.addEventListener('online', retryNow);
    window.addEventListener('focus', retryNow);
    document.addEventListener('visibilitychange', retryNow);
    return () => {
      window.removeEventListener('online', retryNow);
      window.removeEventListener('focus', retryNow);
      document.removeEventListener('visibilitychange', retryNow);
    };
  }, [open, reconcileRetrying, runConflictReconciliation]);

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

  const publishRef = useRef<() => Promise<void>>(async () => {});

  async function publish() {
    if (busy || conflict || confirmDiscard) return;
    if (reconciling) return;
    if (publishingRef.current) return;
    if (original && scheduleChanges.length === 0 && !attempt) return;
    clearUncertainTimer();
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
            uiT(
              'Choose a model, uppercase three-letter currency and an optional single-line note of up to 500 characters.',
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
          expected_version: baseline?.version ?? '0',
          idempotency_key: key.current,
          reason: note,
        };
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : uiT('Invalid selling terms.'));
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
      uncertainAttemptRef.current = 0;
      setUncertainRetryPending(false);
      onSaved();
    } catch (failure) {
      if (!mountedRef.current) return;
      const uncertain =
        writeMayHaveCommitted(failure) ||
        !(failure instanceof Error) ||
        failure.message === 'Publication response could not be confirmed.';
      if (uncertain) {
        // BU1 (447): Reconcile the original publication identity (same idempotency_key
        // and expected_version) automatically before permitting any new mutation.
        setUncertainRetryPending(true);
        setError('');
        const delay =
          UNCERTAIN_RETRY_DELAYS_MS[
            Math.min(uncertainAttemptRef.current, UNCERTAIN_RETRY_DELAYS_MS.length - 1)
          ];
        uncertainAttemptRef.current += 1;
        uncertainTimerRef.current = window.setTimeout(() => {
          if (mountedRef.current) {
            void publishRef.current();
          }
        }, delay);
      } else if (failure instanceof ProviderRequestError && failure.status === 409) {
        // BU1 (446): Confirmed version conflict — clear stale attempt, mint a new
        // idempotency key for any future explicit approval, and reconcile automatically.
        uncertainAttemptRef.current = 0;
        setUncertainRetryPending(false);
        setAttempt(null);
        key.current = crypto.randomUUID();
        reconcileAttemptRef.current = 0;
        setReconcileRetrying(false);
        setConflictNotice('');
        setTierConflictNotice('');
        setConflictMatchedEffective(false);
        void runConflictReconciliation();
      } else {
        uncertainAttemptRef.current = 0;
        setUncertainRetryPending(false);
        setAttempt(null);
        key.current = crypto.randomUUID();
        if (failure instanceof ProviderRequestError && (failure.status === 401 || failure.status === 403)) {
          setError(
            uiT(
              'Your administrator permission changed or your session expired. Sign in again to publish prices.',
              '你的管理权限已变更或登录已过期，请重新登录后再发布价格。',
            ),
          );
        } else {
          setError(
            uiT(
              'Could not publish this price. Check the values and try again; your draft has been preserved.',
              '暂时无法发布本次价格调整。请核对填写内容后重试，已保留你的修改。',
            ),
          );
        }
      }
    } finally {
      publishingRef.current = false;
      if (mountedRef.current) setBusy(false);
    }
  }
  publishRef.current = publish;

  // Foreground / reconnect recovery for ambiguous timeouts (BU1 447).
  useEffect(() => {
    if (!uncertainRetryPending || !attempt || !open) return;
    const retryOriginal = () => {
      if (document.visibilityState === 'hidden') return;
      void publishRef.current();
    };
    window.addEventListener('online', retryOriginal);
    window.addEventListener('focus', retryOriginal);
    document.addEventListener('visibilitychange', retryOriginal);
    return () => {
      window.removeEventListener('online', retryOriginal);
      window.removeEventListener('focus', retryOriginal);
      document.removeEventListener('visibilitychange', retryOriginal);
    };
  }, [attempt, open, uncertainRetryPending]);

  const publishDisabled =
    busy ||
    conflict ||
    reconciling ||
    !model ||
    (!attempt && draftScheduleResult.invalid) ||
    (Boolean(original) && !attempt && scheduleChanges.length === 0) ||
    (hasZeroBaseRate && !zeroConfirmed);

  const isRevision = Boolean(baseline);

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
            if (conflictMatchedEffective) setConflictMatchedEffective(false);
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

          {/* BU1 (446): Reconciling status or plain conflict update notice — no red lock, no close-and-reload */}
          {reconciling && (
            <p
              role="status"
              data-testid="price-conflict-reconciling"
              className="text-sm text-muted-foreground"
            >
              {reconcileRetrying
                ? uiT(
                    'Current price changed, and the latest rate could not be loaded yet. Your draft is preserved while retrying automatically.',
                    '当前价格已变更，暂时无法读取最新价格。已保留你的修改，正在自动重试。',
                  )
                : uiT(
                    'Current price changed. Checking the latest active price…',
                    '当前价格已变更，正在核对最新生效价格…',
                  )}
            </p>
          )}

          {!reconciling && conflictNotice && !showAlreadyEffective && (
            <p
              role="status"
              data-testid="price-conflict-notice"
              className="text-sm leading-relaxed text-foreground"
            >
              {conflictNotice}
            </p>
          )}

          {!reconciling && tierConflictNotice && (
            <Alert data-testid="price-tier-conflict-alert">
              <IconAlertTriangle size={16} aria-hidden="true" />
              <AlertDescription>{tierConflictNotice}</AlertDescription>
            </Alert>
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
                    onFocus={event => recordEditedField(event.currentTarget)}
                    onSelect={event => recordEditedField(event.currentTarget)}
                    onChange={event => {
                      recordEditedField(event.currentTarget);
                      setRates(current => ({ ...current, prompt_rate: event.target.value }));
                    }}
                  />
                </div>
                <div className="grid gap-2">
                  <Label htmlFor="standard-completion_rate">{uiT('Output', '输出')}</Label>
                  <Input
                    id="standard-completion_rate"
                    inputMode="decimal"
                    value={rates.completion_rate}
                    disabled={locked}
                    onFocus={event => recordEditedField(event.currentTarget)}
                    onSelect={event => recordEditedField(event.currentTarget)}
                    onChange={event => {
                      recordEditedField(event.currentTarget);
                      setRates(current => ({ ...current, completion_rate: event.target.value }));
                    }}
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
                        onFocus={event => recordEditedField(event.currentTarget)}
                        onSelect={event => recordEditedField(event.currentTarget)}
                        onChange={event => {
                          recordEditedField(event.currentTarget);
                          setRates(current => ({
                            ...current,
                            cached_prompt_rate: event.target.value,
                          }));
                        }}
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
                        onFocus={event => recordEditedField(event.currentTarget)}
                        onSelect={event => recordEditedField(event.currentTarget)}
                        onChange={event => {
                          recordEditedField(event.currentTarget);
                          setRates(current => ({
                            ...current,
                            cache_write_prompt_rate: event.target.value,
                          }));
                        }}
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
                        onFocus={event => recordEditedField(event.currentTarget)}
                        onSelect={event => recordEditedField(event.currentTarget)}
                        onChange={event => {
                          recordEditedField(event.currentTarget);
                          setRates(current => ({
                            ...current,
                            reasoning_completion_rate: event.target.value,
                          }));
                        }}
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
                        onFocus={event => recordEditedField(event.currentTarget)}
                        onSelect={event => recordEditedField(event.currentTarget)}
                        onChange={event => {
                          recordEditedField(event.currentTarget);
                          setFee(event.target.value);
                        }}
                      />
                    </div>
                    <div className="grid gap-2">
                      <Label htmlFor="standard-minimum">{uiT('Minimum charge')}</Label>
                      <Input
                        id="standard-minimum"
                        value={minimum}
                        disabled={locked}
                        inputMode="decimal"
                        onFocus={event => recordEditedField(event.currentTarget)}
                        onSelect={event => recordEditedField(event.currentTarget)}
                        onChange={event => {
                          recordEditedField(event.currentTarget);
                          setMinimum(event.target.value);
                        }}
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
                      onFocus={event => recordEditedField(event.currentTarget)}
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

          {/* BS1 441 + BU1 446: Live diff & usage comparison — hidden while reconciling so obsolete estimates never appear */}
          {isRevision && !reconciling && scheduleChanges.length > 0 && (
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

          {!reconciling && draftBelowCost.length > 0 && (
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

          {!reconciling && hasZeroBaseRate && !showAlreadyEffective && (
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

          {/* BU1 (447): Already-effective state or normal effectiveness footnote */}
          {showAlreadyEffective ? (
            <p
              role="status"
              data-testid="price-already-effective"
              className="text-sm leading-relaxed text-muted-foreground"
            >
              {uiT(
                'The current price already matches your changes. No new publication is needed.',
                '当前价格已与你填写的一致，无需再次发布。',
              )}
            </p>
          ) : (
            <p className="text-xs leading-relaxed text-muted-foreground">
              {uiT(
                'New standard price takes effect immediately and applies to new requests only.',
                '新标准价发布后立即生效，仅影响新请求。',
              )}
            </p>
          )}

          {uncertainRetryPending && (
            <p
              role="status"
              data-testid="price-uncertain-retrying"
              className="text-sm leading-relaxed text-muted-foreground"
            >
              {uiT(
                'Could not confirm whether this price change was published. Your draft is preserved while retrying the original request.',
                '暂时无法确认本次调价是否已生效，已保留你填写的内容，正在自动重试原请求。',
              )}
            </p>
          )}

          {error && (
            <Alert variant="destructive">
              <AlertDescription>{uiT(error)}</AlertDescription>
            </Alert>
          )}

          {confirmDiscard ? <DialogFooter key="discard" className="flex-col-reverse gap-2 sm:flex-row sm:justify-end">
              <Button type="button" variant="outline" onClick={() => onClose(false, baselineWasRefreshed)}>
                {uiT('Discard changes', '放弃修改')}
              </Button>
              <Button type="button" autoFocus onClick={() => setConfirmDiscard(false)}>
                {uiT('Keep editing', '继续编辑')}
              </Button>
            </DialogFooter> : showAlreadyEffective ? (
            <DialogFooter key="done" className="flex-col gap-2 sm:flex-row sm:justify-end">
              <Button
                type="button"
                className="w-full sm:w-auto"
                onClick={() => onClose(false, true)}
              >
                {uiT('Done', '完成')}
              </Button>
            </DialogFooter>
          ) : (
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
