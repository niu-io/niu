import { useLocale as useUILocale } from '@/shell/ui-locale';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useCallback, useEffect, useRef, useState } from 'react';
import { IconChevronDown } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Checkbox } from '@/components/ui/checkbox';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { ProviderRequestError, request, writeMayHaveCommitted } from '@/features/providers/api';
import { compactMediaAmount, mediaAmountUnits, mediaQuantity, mediaQuantityInput, mediaPriceExample } from '@/lib/media-price';
import { fetchCurrentStandardPriceRecord, registeredRetailModelChoices, type RetailModelChoice } from './api';
import { reconcileMediaPriceConflict, type MediaSchedule } from './price-conflict';
import {
  blockRepeatedButtonActivation,
  preventImplicitPriceFormSubmit,
} from './price-impact';
import { money } from '@/lib/money';
import { Link } from 'react-router';
import type { RetailPriceRecord, RetailPublicationResult, RetailStandardPublication } from '@niu-io/sdk/admin';

const RECONCILE_RETRY_DELAYS_MS = [2000, 4000, 8000, 15000, 30000] as const;

/**
 * Explicit media dimensions and metering; price configuration is not qualification.
 * Extends BS1 (.159) + BU1 (.162): automatic in-place conflict reconciliation without
 * locking the dialog or discarding user edits.
 */
export function MediaStandardEditor({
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
  previous: RetailPriceRecord | null;
  initialModel?: string;
  open?: boolean;
  onCloseAutoFocus?: (event: Event) => void;
  onClose: (pending: boolean, conflict?: boolean) => void;
  onSaved: () => void;
  onBaselineRefreshed?: () => void;
}) {
  const { locale, t: uiT } = useUILocale();
  const [baseline, setBaseline] = useState<RetailPriceRecord | null>(previous);
  const original = baseline?.schedule.kind === 'media' ? baseline.schedule : undefined;
  const [model, setModel] = useState(previous?.model_alias ?? initialModel);
  const { currency: platformCurrency } = usePlatformCurrency();
  const currency = baseline?.currency ?? platformCurrency;
  const [modelsRevision, setModelsRevision] = useState(0);
  const [modelsLoaded, setModelsLoaded] = useState(false);
  const [models, setModels] = useState<RetailModelChoice[]>([]);
  const [modelsError, setModelsError] = useState('');
  const [query, setQuery] = useState('');
  const [channel, setChannel] = useState(original?.dimensions.channel ?? '');
  const [resolution, setResolution] = useState(original?.dimensions.resolution ?? '');
  const [reference, setReference] = useState(original?.dimensions.reference_video ?? false);
  const [meter, setMeter] = useState(original?.meter ?? '');
  const [price, setPrice] = useState(original ? compactMediaAmount(original.amount_units, original.decimal_places) : '');
  const [per, setPer] = useState(original ? mediaQuantityInput(original.per_quantity) : '1');
  const [minimum, setMinimum] = useState(original ? mediaQuantityInput(original.minimum_quantity) : '0');
  const rounding: MediaSchedule['rounding'] = original?.rounding ?? 'HalfEven';
  const fraction = /^\d+(?:\.(\d+))?$/.exec(price.trim())?.[1]?.replace(/0+$/, '') ?? '';
  const places = Math.min(9, Math.max(original?.decimal_places ?? 9, fraction.length));
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [conflict, setConflict] = useState(false);
  const [reconciling, setReconciling] = useState(false);
  const [reconcileRetrying, setReconcileRetrying] = useState(false);
  const [conflictNotice, setConflictNotice] = useState('');
  const [conflictMatchedEffective, setConflictMatchedEffective] = useState(false);
  const [baselineWasRefreshed, setBaselineWasRefreshed] = useState(false);
  const [attempt, setAttempt] = useState<RetailStandardPublication | null>(null);
  const key = useRef(crypto.randomUUID());
  const publishingRef = useRef(false);
  const mountedRef = useRef(true);
  const reconcileAbortRef = useRef<AbortController | null>(null);
  const reconcileTimerRef = useRef<number | null>(null);
  const reconcileAttemptRef = useRef(0);

  const latestDraftRef = useRef({
    baseline,
    model,
    currency,
    channel,
    resolution,
    reference,
    meter,
    rounding,
    price,
    per,
    minimum,
    locale,
  });
  latestDraftRef.current = {
    baseline,
    model,
    currency,
    channel,
    resolution,
    reference,
    meter,
    rounding,
    price,
    per,
    minimum,
    locale,
  };

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      reconcileAbortRef.current?.abort();
      if (reconcileTimerRef.current !== null) window.clearTimeout(reconcileTimerRef.current);
    };
  }, []);

  useEffect(() => {
    if (baseline) return;
    const controller = new AbortController();
    setModelsLoaded(false);
    setModelsError('');
    void registeredRetailModelChoices(token, controller.signal)
      .then(choices => {
        if (controller.signal.aborted) return;
        const mediaChoices = choices.filter(choice => choice.media);
        setModels(mediaChoices);
        if (initialModel) {
          const matched = mediaChoices.find(item => item.model_alias === initialModel)?.media;
          if (matched) {
            setChannel(current => current || matched.channel);
            setMeter(current => current || matched.meter);
            setResolution(current => current || (matched.resolutions.length === 1 ? matched.resolutions[0] : ''));
          }
        }
      })
      .catch(failure => {
        if (!controller.signal.aborted) {
          setModelsError(failure instanceof Error ? failure.message : 'Registered models unavailable.');
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setModelsLoaded(true);
      });
    return () => controller.abort();
  }, [token, baseline, modelsRevision, initialModel]);

  const selected = models.find(item => item.model_alias === model)?.media;
  const showFields = Boolean(baseline || selected);
  const unitLabel = meter === 'video_tokens' ? uiT('video tokens') : meter === 'seconds' ? uiT('seconds') : meter;
  const exampleQuantity = meter === 'seconds' ? '10' : '1000000';
  let example = '';
  try {
    if (meter && price) example = mediaPriceExample(price, places, per, minimum, exampleQuantity, rounding);
  } catch {
    /* Invalid draft fields have no price example. */
  }
  const locked = busy || !!attempt || conflict || reconciling;
  const identityLocked = locked || !!baseline;
  const mediaHasChanges = (() => {
    if (!original) return true;
    try {
      const nextUnits = mediaAmountUnits(price, places);
      const nextPer = mediaQuantity(per, false);
      const nextMin = mediaQuantity(minimum, true);
      const origScale = 10n ** BigInt(Math.max(0, places - original.decimal_places));
      const draftScale = 10n ** BigInt(Math.max(0, original.decimal_places - places));
      const sameAmount = BigInt(original.amount_units) * origScale === BigInt(nextUnits) * draftScale;
      const samePer =
        BigInt(original.per_quantity.numerator) * BigInt(nextPer.denominator) ===
        BigInt(nextPer.numerator) * BigInt(original.per_quantity.denominator);
      const sameMin =
        BigInt(original.minimum_quantity.numerator) * BigInt(nextMin.denominator) ===
        BigInt(nextMin.numerator) * BigInt(original.minimum_quantity.denominator);
      return !(sameAmount && samePer && sameMin);
    } catch {
      return false;
    }
  })();

  const showAlreadyEffective =
    conflictMatchedEffective && !mediaHasChanges && !reconciling && !attempt && !conflict;

  const runConflictReconciliation = useCallback(async () => {
    if (reconcileTimerRef.current !== null) {
      window.clearTimeout(reconcileTimerRef.current);
      reconcileTimerRef.current = null;
    }
    reconcileAbortRef.current?.abort();
    const controller = new AbortController();
    reconcileAbortRef.current = controller;
    setReconciling(true);
    setError('');
    try {
      const snap = latestDraftRef.current;
      const lookupTarget = snap.baseline
        ? { price_id: snap.baseline.price_id }
        : {
            model_alias: snap.model,
            currency: snap.currency,
            kind: 'media' as const,
            dimensions: {
              model: snap.model,
              channel: snap.channel.trim(),
              resolution: snap.resolution.trim(),
              reference_video: snap.reference,
            },
            meter: snap.meter.trim(),
          };
      const latestRecord = await fetchCurrentStandardPriceRecord(token, lookupTarget, controller.signal);
      if (controller.signal.aborted || !mountedRef.current) return;

      const outcome = reconcileMediaPriceConflict({
        previousBaseline: snap.baseline,
        latestRecord,
        expectedIdentity: {
          model_alias: snap.model,
          currency: snap.currency,
          dimensions: {
            model: snap.model,
            channel: snap.channel.trim(),
            resolution: snap.resolution.trim(),
            reference_video: snap.reference,
          },
          meter: snap.meter.trim(),
          rounding: snap.rounding,
        },
        draft: { price: snap.price, per: snap.per, minimum: snap.minimum },
        locale: snap.locale,
      });

      reconcileAttemptRef.current = 0;
      setReconcileRetrying(false);

      if (outcome.status === 'incompatible') {
        setReconciling(false);
        setConflict(true);
        setConflictNotice('');
        setConflictMatchedEffective(false);
        setError(
          uiT(
            'The active price scope or billing basis changed and cannot be merged automatically. Your draft has been preserved.',
            '当前价格的适用范围或计价方式已变更，无法自动合并。已保留你的修改内容。',
          ),
        );
        return;
      }

      setBaseline(outcome.latestRecord);
      setPrice(outcome.rebasedPrice);
      setPer(outcome.rebasedPer);
      setMinimum(outcome.rebasedMinimum);
      setBaselineWasRefreshed(true);
      setConflict(false);
      setReconciling(false);
      onBaselineRefreshed?.();

      if (outcome.status === 'already_effective') {
        setConflictNotice('');
        setConflictMatchedEffective(true);
        setDirty(false);
      } else {
        setConflictMatchedEffective(false);
        setConflictNotice(outcome.notice);
      }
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
      setReconcileRetrying(true);
      const delay =
        RECONCILE_RETRY_DELAYS_MS[
          Math.min(reconcileAttemptRef.current, RECONCILE_RETRY_DELAYS_MS.length - 1)
        ];
      reconcileAttemptRef.current += 1;
      reconcileTimerRef.current = window.setTimeout(() => {
        if (mountedRef.current) void runConflictReconciliation();
      }, delay);
    }
  }, [onBaselineRefreshed, token, uiT]);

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

  async function publish() {
    if (busy || conflict || confirmDiscard) return;
    if (reconciling) return;
    if (publishingRef.current) return;
    if (original && !mediaHasChanges && !attempt) return;
    let input = attempt;
    if (!input) {
      try {
        if (
          !baseline &&
          (!selected ||
            !selected.resolutions.includes(resolution) ||
            (reference && !selected.reference_video) ||
            channel !== selected.channel ||
            meter !== selected.meter)
        ) {
          throw new Error('Choose a supported media specification.');
        }
        const note = reason.trim();
        if (
          !model ||
          !/^[A-Z]{3}$/.test(currency) ||
          !channel.trim() ||
          !resolution.trim() ||
          !meter.trim() ||
          [...note].length > 500 ||
          /[\u0000-\u001f\u007f-\u009f]/.test(note)
        ) {
          throw new Error(
            'Complete the model, currency, exact media dimensions and meter; the optional note must be a single line.',
          );
        }
        const schedule: MediaSchedule = {
          kind: 'media',
          dimensions: {
            model,
            channel: channel.trim(),
            resolution: resolution.trim(),
            reference_video: reference,
          },
          meter: meter.trim(),
          decimal_places: places,
          amount_units: mediaAmountUnits(price, places),
          per_quantity: mediaQuantity(per, false),
          minimum_quantity: mediaQuantity(minimum, true),
          rounding,
        };
        input = {
          model_alias: model,
          currency,
          schedule,
          expected_version: baseline?.version ?? '0',
          idempotency_key: key.current,
          reason: note,
        };
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : 'Invalid media selling terms.');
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
      if (!mountedRef.current) return;
      const uncertain =
        writeMayHaveCommitted(failure) ||
        !(failure instanceof Error) ||
        failure.message === 'Publication response could not be confirmed.';
      if (!uncertain && failure instanceof ProviderRequestError && failure.status === 409) {
        setAttempt(null);
        key.current = crypto.randomUUID();
        reconcileAttemptRef.current = 0;
        setReconcileRetrying(false);
        setConflictNotice('');
        setConflictMatchedEffective(false);
        void runConflictReconciliation();
      } else {
        if (!uncertain) {
          setAttempt(null);
          key.current = crypto.randomUUID();
        }
        setError(
          failure instanceof Error
            ? failure.message
            : uiT('Publication outcome unavailable.'),
        );
      }
    } finally {
      publishingRef.current = false;
      if (mountedRef.current) setBusy(false);
    }
  }

  const [dirty, setDirty] = useState(false);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  function requestClose() {
    if (busy) return;
    if (showAlreadyEffective) {
      onClose(false, true);
      return;
    }
    if (dirty && !attempt && !conflict && !reconciling) setConfirmDiscard(true);
    else onClose(!!attempt && !conflict, conflict || baselineWasRefreshed);
  }

  return (
    <Dialog open={open} onOpenChange={value => { if (!value) requestClose(); }}>
      <DialogContent
        aria-describedby={undefined}
        onCloseAutoFocus={onCloseAutoFocus}
        className="w-[calc(100vw-2rem)] sm:max-w-3xl"
      >
        <DialogHeader>
          <DialogTitle>
            {baseline ? uiT('Revise media standard price') : uiT('Publish media standard price')}
          </DialogTitle>
        </DialogHeader>
        <form
          onChange={() => {
            setDirty(true);
            if (conflictMatchedEffective) setConflictMatchedEffective(false);
          }}
          className="space-y-4"
          onSubmit={event => event.preventDefault()}
          onKeyDown={preventImplicitPriceFormSubmit}
        >
          {reconciling && (
            <p role="status" className="text-sm text-muted-foreground">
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
            <p role="status" className="text-sm text-foreground">
              {conflictNotice}
            </p>
          )}
          {(baseline || !modelsLoaded || models.length > 0) && (
            <div className="space-y-2">
              <Label>{uiT('Model')}</Label>
              {baseline ? (
                <p className="break-words">{model}</p>
              ) : (
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button
                      type="button"
                      variant="outline"
                      disabled={locked || !modelsLoaded || !!modelsError}
                      aria-label={uiT('Media standard model')}
                    >
                      {model || (modelsLoaded ? uiT('Choose media model') : uiT('Loading media models…'))}
                      <IconChevronDown size={16} />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start" className="max-h-80 max-w-[calc(100vw-2rem)] overflow-y-auto">
                    <Input
                      aria-label={uiT('Filter registered media models')}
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
                        const choice = models.find(item => item.model_alias === value)?.media;
                        setModel(value);
                        setChannel(choice?.channel ?? '');
                        setMeter(choice?.meter ?? '');
                        setResolution(choice?.resolutions.length === 1 ? choice.resolutions[0] : '');
                        setReference(false);
                        setError('');
                      }}
                    >
                      {models
                        .filter(item => item.model_alias.toLowerCase().includes(query.trim().toLowerCase()))
                        .map(item => (
                          <DropdownMenuRadioItem key={item.model_alias} value={item.model_alias}>
                            {item.model_alias}
                          </DropdownMenuRadioItem>
                        ))}
                    </DropdownMenuRadioGroup>
                    {!models.length && (
                      <p className="p-2 text-sm">{uiT('No configured media models available.')}</p>
                    )}
                  </DropdownMenuContent>
                </DropdownMenu>
              )}
            </div>
          )}
          {modelsError && (
            <Alert variant="destructive">
              <AlertDescription>{uiT(modelsError)}</AlertDescription>
            </Alert>
          )}
          {!baseline && modelsLoaded && !models.length && !modelsError && (
            <Alert>
              <AlertDescription>
                {uiT('No configured media models available.')}{' '}
                <Link
                  className="underline"
                  to="/admin/providers"
                  aria-label={uiT('Configure a Provider model (opens in a new tab)')}
                  target="_blank"
                  rel="noopener noreferrer"
                >
                  {uiT('Configure model', '配置模型')}
                </Link>
              </AlertDescription>
            </Alert>
          )}
          {!baseline && (
            <Button
              type="button"
              variant="outline"
              disabled={!modelsLoaded || locked}
              onClick={() => setModelsRevision(value => value + 1)}
            >
              {uiT('Refresh model choices')}
            </Button>
          )}
          {showFields && (
            <>
              <div className="space-y-2">
                <Label>{uiT('Resolution')}</Label>
                {baseline ? (
                  <p>{resolution}</p>
                ) : (
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button
                        type="button"
                        variant="outline"
                        disabled={!selected || identityLocked}
                        aria-label={uiT('Media resolution')}
                      >
                        {resolution || uiT('Choose resolution')}
                        <IconChevronDown size={16} />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="start">
                      <DropdownMenuRadioGroup value={resolution} onValueChange={setResolution}>
                        {selected?.resolutions.map(value => (
                          <DropdownMenuRadioItem key={value} value={value}>
                            {value}
                          </DropdownMenuRadioItem>
                        ))}
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
                )}
              </div>

              {(baseline || selected?.reference_video) && (
                <div className="flex items-center gap-2">
                  <Checkbox
                    id="media-reference"
                    checked={reference}
                    disabled={identityLocked}
                    onCheckedChange={value => setReference(value === true)}
                  />
                  <Label htmlFor="media-reference">{uiT('With reference video')}</Label>
                </div>
              )}
              <div className="grid gap-4 sm:grid-cols-2">
                <div className="space-y-2">
                  <Label htmlFor="media-price">
                    {uiT('Selling price in')} {currency}
                  </Label>
                  <Input
                    id="media-price"
                    inputMode="decimal"
                    value={price}
                    disabled={locked}
                    onChange={event => {
                      setPrice(event.target.value);
                      setError('');
                    }}
                  />
                </div>
                <div className="space-y-2">
                  <Label htmlFor="media-per">
                    {uiT('Billing quantity', '计费数量')}
                    {unitLabel && ` (${unitLabel})`}
                  </Label>
                  <Input
                    id="media-per"
                    value={per}
                    disabled={locked}
                    onChange={event => {
                      setPer(event.target.value);
                      setError('');
                    }}
                  />
                </div>
                <div className="space-y-2">
                  <Label htmlFor="media-minimum">
                    {uiT('Minimum quantity')}
                    {unitLabel && ` (${unitLabel})`}
                  </Label>
                  <Input
                    id="media-minimum"
                    value={minimum}
                    disabled={locked}
                    onChange={event => {
                      setMinimum(event.target.value);
                      setError('');
                    }}
                  />
                </div>
              </div>
              {!reconciling && example && (
                <p className="text-sm" role="status">
                  {uiT('Example charge for')}{' '}
                  {meter === 'seconds' ? uiT('10 seconds') : `1,000,000 ${unitLabel}`}:{' '}
                  {money(
                    (BigInt(mediaAmountUnits(example, places)) * 10n ** BigInt(9 - places)).toString(),
                    currency,
                  )}
                  {uiT('. Includes the minimum quantity and rounding; excludes promotions.')}
                </p>
              )}
              {original && places > original.decimal_places && (
                <p className="text-sm text-muted-foreground">
                  {uiT(
                    'The extra decimal places increase the precision used when calculating charges. The existing rounding rule is retained.',
                  )}
                </p>
              )}
              <div className="space-y-2">
                <Label htmlFor="media-reason">{uiT('Note (optional)')}</Label>
                <Input
                  id="media-reason"
                  maxLength={500}
                  value={reason}
                  disabled={locked}
                  onChange={event => {
                    setReason(event.target.value);
                    setError('');
                  }}
                />
              </div>
            </>
          )}
          {showAlreadyEffective && (
            <p role="status" className="text-sm text-muted-foreground">
              {uiT(
                'The current price already matches your changes. No new publication is needed.',
                '当前价格已与你填写的一致，无需再次发布。',
              )}
            </p>
          )}
          {error && (
            <Alert variant="destructive">
              <AlertDescription>{uiT(error)}</AlertDescription>
            </Alert>
          )}
          {confirmDiscard ? <DialogFooter key="discard">
            <Button type="button" variant="outline" onClick={() => onClose(false, baselineWasRefreshed)}>
              {uiT('Discard changes', '放弃修改')}
            </Button>
            <Button type="button" autoFocus onClick={() => setConfirmDiscard(false)}>
              {uiT('Keep editing', '继续编辑')}
            </Button>
          </DialogFooter> : showAlreadyEffective ? (
            <DialogFooter key="done">
              <Button type="button" onClick={() => onClose(false, true)}>
                {uiT('Done', '完成')}
              </Button>
            </DialogFooter>
          ) : (
            <DialogFooter key="publish">
              <Button type="button" variant="outline" onClick={requestClose}>
                {uiT('Close')}
              </Button>
              {showFields && (
                <Button
                  type="button"
                  disabled={
                    busy ||
                    conflict ||
                    reconciling ||
                    !model ||
                    (!baseline && (!selected || !resolution)) ||
                    (Boolean(original) && !attempt && !mediaHasChanges)
                  }
                  onKeyDown={blockRepeatedButtonActivation}
                  onClick={() => void publish()}
                >
                  {busy
                    ? uiT('Publishing…')
                    : attempt
                      ? uiT('Retry exact publication')
                      : uiT('Publish media standard')}
                </Button>
              )}
            </DialogFooter>
          )}
        </form>
      </DialogContent>
    </Dialog>
  );
}
