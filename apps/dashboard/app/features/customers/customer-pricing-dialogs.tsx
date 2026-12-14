import { useMemo, useRef, useState, type FormEvent } from 'react';
import type { RetailSchedule } from '@niu-io/sdk/admin';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Label } from '@/components/ui/label';
import { Textarea } from '@/components/ui/textarea';
import { catalogTitle } from '@/lib/providers';
import { useLocale as useUILocale, type Locale } from '@/shell/ui-locale';
import {
  discountRetailSchedule,
  effectiveBaselineForWindow,
  formatCurrencyName,
  formatDirectionalParts,
  formatPromotionRateLabel,
  formatUtcEndMonthDay,
  formatUtcIntervalRange,
  formatUtcMonthLabel,
  formatUtcNearDate,
  formatZheOrPercent,
  getRowScheduledPromotions,
  inferCustomerDiscountPercent,
  initialEditAgreementText,
  isCurrentUtcCalendarMonthPromo,
  isNextUtcCalendarMonthPromo,
  parseCustomerPriceAgreement,
  schedulesEqual,
  type CustomerActivePromotion,
  type CustomerModelPriceRow,
} from './customer-pricing-model';

function DirectionalPriceRows({
  fromSchedule,
  toSchedule,
  currency,
  locale,
  t,
  markUnchangedDirection = false,
  headerPrefix,
}: {
  fromSchedule: RetailSchedule;
  toSchedule: RetailSchedule;
  currency: string;
  locale: Locale;
  t: (en: string, zh?: string) => string;
  markUnchangedDirection?: boolean;
  headerPrefix?: string;
}) {
  const fromParts = formatDirectionalParts(fromSchedule, currency);
  const toParts = formatDirectionalParts(toSchedule, currency);
  const unitHeader =
    fromSchedule.kind === 'text'
      ? headerPrefix
        ? `${headerPrefix} · ${t('Per 1M tokens', '每百万 Token')}`
        : `${t('Per 1M tokens', '每百万 Token')} · ${formatCurrencyName(currency, locale)}`
      : headerPrefix
        ? `${headerPrefix} · ${t('Per unit', '按次计费')}`
        : `${t('Per unit', '按次计费')} · ${formatCurrencyName(currency, locale)}`;
  const anyChanged = !schedulesEqual(fromSchedule, toSchedule);

  return (
    <div className="space-y-1.5 text-sm">
      <p className="text-xs text-muted-foreground">{unitHeader}</p>
      {'input' in fromParts && 'input' in toParts ? (
        <dl className="divide-y divide-border">
          <div className="flex items-baseline justify-between gap-4 py-2">
            <dt className="text-muted-foreground">{t('Input', '输入')}</dt>
            <dd className="text-right font-medium tabular-nums text-foreground">
              {fromParts.input !== toParts.input
                ? `${fromParts.input} → ${toParts.input}`
                : anyChanged && markUnchangedDirection
                  ? `${toParts.input}${t(' (unchanged)', '（不变）')}`
                  : toParts.input}
            </dd>
          </div>
          <div className="flex items-baseline justify-between gap-4 py-2">
            <dt className="text-muted-foreground">{t('Output', '输出')}</dt>
            <dd className="text-right font-medium tabular-nums text-foreground">
              {fromParts.output !== toParts.output
                ? `${fromParts.output} → ${toParts.output}`
                : anyChanged && markUnchangedDirection
                  ? `${toParts.output}${t(' (unchanged)', '（不变）')}`
                  : toParts.output}
            </dd>
          </div>
        </dl>
      ) : 'unit' in fromParts && 'unit' in toParts ? (
        <dl className="divide-y divide-border">
          <div className="flex items-baseline justify-between gap-4 py-2">
            <dt className="text-muted-foreground">{t('Unit price', '单价')}</dt>
            <dd className="text-right font-medium tabular-nums text-foreground">
              {fromParts.unit !== toParts.unit ? `${fromParts.unit} → ${toParts.unit}` : toParts.unit}
            </dd>
          </div>
        </dl>
      ) : null}
    </div>
  );
}

/**
 * AU1 330–333 + AY1 358–363: Single-model customer price agreement dialog.
 * - Zero preselected discount and zero 5-year default.
 * - Excludes negated rates ("不要八折，本月九折" -> 90%).
 * - Preserves directional exclusions ("本月八折仅限输入，输出按原价" -> Input 80%, Output unchanged).
 * - Safely blocks unsupported count/volume caps, conditionals, and no-op cancellations with Close only.
 * - Supports relative durations ("九折 90 天") and future scheduled periods ("下月八折").
 */
export function CustomerModelPriceDialog({
  customerName,
  row,
  busy,
  error,
  returnFocusTo,
  onClose,
  onSave,
  onRestoreStandard,
}: {
  customerName: string;
  row: CustomerModelPriceRow;
  busy: boolean;
  error: string;
  returnFocusTo: HTMLElement | null;
  onClose: () => void;
  onSave: (payload: {
    schedule: RetailSchedule;
    effectiveFrom?: number | null;
    effectiveUntil?: number | null;
    validSeconds?: number | null;
    expectedVersion?: number;
    replaceAgreementId?: string;
    reason: string;
  }) => Promise<void>;
  onRestoreStandard?: (row: CustomerModelPriceRow) => Promise<void>;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const isZh = locale === 'zh-CN';
  const promo =
    row.active_promotion?.state === 'within_period' ? row.active_promotion : null;
  const scheduledPromos = getRowScheduledPromotions(row);
  const isEditing = Boolean(promo);
  const isEditingCurrentMonthWithScheduled = Boolean(
    promo && isCurrentUtcCalendarMonthPromo(promo) && scheduledPromos.length > 0,
  );
  const currentSchedule = promo?.schedule ?? row.standard_schedule;
  const inputRef = useRef<HTMLTextAreaElement | null>(null);

  const [agreementInput, setAgreementInput] = useState(() =>
    isEditing ? initialEditAgreementText(row, locale) : '',
  );
  const [submitAttempted, setSubmitAttempted] = useState(false);

  const parsed = useMemo(
    () =>
      parseCustomerPriceAgreement(agreementInput, {
        standardSchedule: row.standard_schedule,
        existingPromotion: promo,
      }),
    [agreementInput, row.standard_schedule, promo],
  );

  // BD1 .139 (380): When previewing a future temporary override (e.g. "下月八折") on top of a
  // continuing agreement (e.g. "长期九折"), use the real underlying schedule as the baseline
  // ($0.90 -> $0.80, NEVER $1.00 -> $0.80) and show what resumes afterward.
  const underlyingAgreement = useMemo(() => {
    if (parsed.status !== 'ready' || !parsed.isFutureStart || parsed.effectiveFrom === null) {
      return null;
    }
    return effectiveBaselineForWindow(row, parsed.effectiveFrom, parsed.effectiveUntil);
  }, [parsed, row]);

  const underlyingOverrideFootnote = useMemo(() => {
    if (parsed.status !== 'ready' || !underlyingAgreement || parsed.effectiveFrom === null) {
      return null;
    }
    const underUntil = Number(underlyingAgreement.effective_until);
    if (!Number.isFinite(underUntil) || underUntil <= parsed.effectiveUntil) {
      return null;
    }
    const underRate = formatPromotionRateLabel(row.standard_schedule, underlyingAgreement, locale);
    const resumeDate = formatUtcNearDate(parsed.effectiveUntil, locale);
    return uiF('This month stays at {0}. Automatically returns to {0} on {1}.', [
      underRate,
      resumeDate,
    ]);
  }, [parsed, underlyingAgreement, row.standard_schedule, locale, uiF]);

  const previewRangePrefix = useMemo(() => {
    if (
      parsed.status === 'ready' &&
      parsed.isFutureStart &&
      parsed.effectiveFrom !== null &&
      !parsed.isOngoing
    ) {
      return formatUtcIntervalRange(parsed.effectiveFrom, parsed.effectiveUntil, locale);
    }
    return undefined;
  }, [parsed, locale]);

  // BB1 .137 (371): Identify scheduled future promotions strictly outside the edited interval
  // so the dialog transparently confirms what stays untouched next.
  const preservedScheduled = useMemo(() => {
    if (parsed.status !== 'ready' || scheduledPromos.length === 0) return [];
    const editStart = parsed.effectiveFrom ?? Math.floor(Date.now() / 1000);
    const editUntil = parsed.effectiveUntil;
    return scheduledPromos.filter(up => {
      const upFrom = Number(up.effective_from);
      const upUntil = Number(up.effective_until);
      if (!Number.isFinite(upFrom) || !Number.isFinite(upUntil)) return false;
      return upFrom >= editUntil || upUntil <= editStart;
    });
  }, [parsed, scheduledPromos]);

  const preservedFootnote = useMemo(() => {
    if (parsed.status !== 'ready' || preservedScheduled.length === 0) return null;
    const nextUp = preservedScheduled[0];
    const nextFrom = Number(nextUp.effective_from);
    if (!Number.isFinite(nextFrom)) return null;
    const nextMonthLabel = formatUtcMonthLabel(nextFrom, locale);
    const nextRateLabel = formatPromotionRateLabel(row.standard_schedule, nextUp, locale);
    const newRateLabel =
      parsed.directionScope === 'input_only' && parsed.promptDiscountPercent !== null
        ? isZh
          ? `仅输入${formatZheOrPercent(parsed.promptDiscountPercent, 'zh-CN')}`
          : `input-only ${formatZheOrPercent(parsed.promptDiscountPercent, 'en')}`
        : parsed.directionScope === 'output_only' && parsed.completionDiscountPercent !== null
          ? isZh
            ? `仅输出${formatZheOrPercent(parsed.completionDiscountPercent, 'zh-CN')}`
            : `output-only ${formatZheOrPercent(parsed.completionDiscountPercent, 'en')}`
          : parsed.discountPercent !== null
            ? formatZheOrPercent(parsed.discountPercent, locale)
            : uiT('the new custom price', '新专属价');
    const endLabel = formatUtcEndMonthDay(parsed.effectiveUntil, locale);
    return uiF(
      'Applies at {0} from the next request until {1}. {2} stays at the agreed {3}.',
      [newRateLabel, endLabel, nextMonthLabel, nextRateLabel],
    );
  }, [parsed, preservedScheduled, locale, row.standard_schedule, isZh, uiT, uiF]);

  const isCloseOnlyState = parsed.status === 'no_op' || parsed.status === 'unsupported';
  const isRestoreState = parsed.status === 'restore_standard' && Boolean(promo && onRestoreStandard);
  const canSubmit =
    !busy &&
    (isRestoreState ||
      (parsed.status === 'ready' && Boolean(parsed.schedule) && !parsed.unchanged));

  async function handleSubmit(event: FormEvent) {
    event.preventDefault();
    setSubmitAttempted(true);
    if (busy || isCloseOnlyState) return;
    if (isRestoreState && onRestoreStandard) {
      await onRestoreStandard(row);
      return;
    }
    if (!canSubmit || parsed.status !== 'ready' || !parsed.schedule) return;
    const expectedVersion = /^\d+$/.test(row.version) ? Number(row.version) : undefined;
    const shouldReplaceUnderlying = Boolean(
      promo &&
        !parsed.isFutureStart &&
        parsed.isOngoing &&
        scheduledPromos.some(s => s.is_temporary_override),
    );
    await onSave({
      schedule: parsed.schedule,
      effectiveFrom: parsed.effectiveFrom,
      effectiveUntil: parsed.validSeconds !== null ? null : parsed.effectiveUntil,
      validSeconds: parsed.validSeconds,
      expectedVersion,
      ...(shouldReplaceUnderlying ? { replaceAgreementId: promo?.id ?? promo?.revision } : {}),
      reason: parsed.reason,
    });
  }

  const displayModel = catalogTitle(row.model_alias);
  const currentTitle = customerName || uiT('Customer', '客户');

  return (
    <Dialog open onOpenChange={next => { if (!next && !busy) onClose(); }}>
      <DialogContent
        className="sm:max-w-md"
        onOpenAutoFocus={event => {
          event.preventDefault();
          inputRef.current?.focus();
        }}
        onCloseAutoFocus={event => {
          if (returnFocusTo?.isConnected) {
            event.preventDefault();
            returnFocusTo.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>
            {isEditingCurrentMonthWithScheduled
              ? uiT('Edit current period price', '修改本月价格')
              : isEditing
                ? uiT('Edit custom price', '修改专属价')
                : uiT('Set custom price', '设置专属价')}
          </DialogTitle>
          <DialogDescription asChild>
            <div className="space-y-0.5 text-sm">
              <p className="font-medium text-foreground break-words">{currentTitle}</p>
              <p className="text-xs text-muted-foreground break-words">
                {displayModel}
                {displayModel !== row.model_alias && <span className="sr-only"> {row.model_alias}</span>}
              </p>
            </div>
          </DialogDescription>
        </DialogHeader>

        <form onSubmit={event => void handleSubmit(event)} className="space-y-4">
          <div className="space-y-2">
            <Label htmlFor="cust-agreement-input">
              {uiT('Agreed price and duration', '约定价格与期限')}
            </Label>
            <Textarea
              ref={inputRef}
              id="cust-agreement-input"
              rows={2}
              autoComplete="off"
              value={agreementInput}
              disabled={busy}
              placeholder={uiT('e.g. 20% off this month', '例如，本月八折')}
              onChange={event => {
                setAgreementInput(event.target.value);
                setSubmitAttempted(false);
              }}
            />
          </div>

          {parsed.status === 'ready' && parsed.schedule ? (
            <div className="space-y-3">
              {!underlyingOverrideFootnote && (
                <p className="text-sm font-medium text-foreground">
                  {isZh ? parsed.summaryHeadlineZh : parsed.summaryHeadlineEn}
                </p>
              )}
              <DirectionalPriceRows
                fromSchedule={
                  parsed.isFutureStart
                    ? underlyingAgreement?.schedule ?? row.standard_schedule
                    : currentSchedule
                }
                toSchedule={parsed.schedule}
                currency={row.currency}
                locale={locale}
                t={uiT}
                markUnchangedDirection
                headerPrefix={underlyingOverrideFootnote ? previewRangePrefix : undefined}
              />
              <p className="text-xs leading-relaxed text-muted-foreground">
                {underlyingOverrideFootnote ??
                  preservedFootnote ??
                  (isZh ? parsed.footnoteZh : parsed.footnoteEn)}
              </p>
            </div>
          ) : parsed.status === 'restore_standard' ? (
            <div className="space-y-3">
              <DirectionalPriceRows
                fromSchedule={currentSchedule}
                toSchedule={row.standard_schedule}
                currency={row.currency}
                locale={locale}
                t={uiT}
              />
              <p className="text-xs leading-relaxed text-muted-foreground">
                {isZh ? parsed.messageZh : parsed.messageEn}
              </p>
            </div>
          ) : parsed.status === 'no_op' || parsed.status === 'unsupported' ? (
            <div className="space-y-3">
              <p role="status" className="text-sm text-foreground">
                {isZh ? parsed.messageZh : parsed.messageEn}
              </p>
              <DirectionalPriceRows
                fromSchedule={currentSchedule}
                toSchedule={currentSchedule}
                currency={row.currency}
                locale={locale}
                t={uiT}
              />
            </div>
          ) : parsed.status === 'error' ? (
            <div className="space-y-3">
              <p
                role={submitAttempted ? 'alert' : 'status'}
                className={`text-xs leading-relaxed ${
                  parsed.code === 'missing_duration' && !submitAttempted
                    ? 'text-muted-foreground'
                    : 'text-destructive'
                }`}
              >
                {isZh ? parsed.messageZh : parsed.messageEn}
              </p>
              <DirectionalPriceRows
                fromSchedule={currentSchedule}
                toSchedule={currentSchedule}
                currency={row.currency}
                locale={locale}
                t={uiT}
              />
            </div>
          ) : (
            <DirectionalPriceRows
              fromSchedule={currentSchedule}
              toSchedule={currentSchedule}
              currency={row.currency}
              locale={locale}
              t={uiT}
            />
          )}

          {error && (
            <Alert variant="destructive">
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}

          <DialogFooter>
            {isCloseOnlyState ? (
              <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
                {uiT('Close', '关闭')}
              </Button>
            ) : (
              <>
                <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
                  {uiT('Cancel', '取消')}
                </Button>
                <Button type="submit" disabled={!canSubmit}>
                  {busy
                    ? uiT('Saving…', '保存中…')
                    : isRestoreState
                      ? uiT('Confirm restore standard price', '确认恢复标准价')
                      : underlyingOverrideFootnote &&
                          parsed.status === 'ready' &&
                          parsed.effectiveFrom !== null
                        ? uiF('Confirm for {0}', [formatUtcMonthLabel(parsed.effectiveFrom, locale)])
                        : isEditingCurrentMonthWithScheduled &&
                            parsed.status === 'ready' &&
                            !parsed.isFutureStart
                          ? uiT('Confirm current period edit', '确认修改本月价格')
                          : parsed.status === 'ready'
                            ? isZh
                              ? parsed.confirmLabelZh
                              : parsed.confirmLabelEn
                            : isEditing
                              ? uiT('Confirm edit', '确认修改')
                              : uiT('Confirm price', '确认设价')}
                </Button>
              </>
            )}
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

/**
 * AU1 334 (.124): Dedicated single-confirmation dialog before restoring standard pricing.
 */
export function CustomerRestoreStandardDialog({
  customerName,
  targets,
  busy,
  error,
  returnFocusTo,
  onClose,
  onConfirm,
}: {
  customerName: string;
  targets: CustomerModelPriceRow[];
  busy: boolean;
  error: string;
  returnFocusTo: HTMLElement | null;
  onClose: () => void;
  onConfirm: (rows: CustomerModelPriceRow[]) => Promise<void>;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const single = targets.length === 1 ? targets[0] : null;
  const currentTitle = customerName || uiT('Customer', '客户');

  return (
    <Dialog open onOpenChange={next => { if (!next && !busy) onClose(); }}>
      <DialogContent
        className="sm:max-w-md"
        onCloseAutoFocus={event => {
          if (returnFocusTo?.isConnected) {
            event.preventDefault();
            returnFocusTo.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{uiT('Restore standard price', '恢复标准价')}</DialogTitle>
          <DialogDescription asChild>
            <div className="space-y-0.5 text-sm">
              <p className="font-medium text-foreground break-words">{currentTitle}</p>
              <p className="text-xs text-muted-foreground break-words">
                {single
                  ? catalogTitle(single.model_alias)
                  : uiF('{0} selected models', [targets.length])}
              </p>
            </div>
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4">
          {single ? (
            <DirectionalPriceRows
              fromSchedule={single.active_promotion?.schedule ?? single.standard_schedule}
              toSchedule={single.standard_schedule}
              currency={single.currency}
              locale={locale}
              t={uiT}
            />
          ) : (
            <ul className="divide-y divide-border text-sm">
              {targets.map(row => {
                const fromParts = formatDirectionalParts(
                  row.active_promotion?.schedule ?? row.standard_schedule,
                  row.currency,
                );
                const toParts = formatDirectionalParts(row.standard_schedule, row.currency);
                return (
                  <li key={row.price_id} className="space-y-0.5 py-2">
                    <p className="font-medium text-foreground break-words">
                      {catalogTitle(row.model_alias)}
                    </p>
                    {'input' in fromParts && 'input' in toParts ? (
                      <p className="text-xs text-muted-foreground tabular-nums">
                        {uiT('Input', '输入')} {fromParts.input} → {toParts.input} · {uiT('Output', '输出')}{' '}
                        {fromParts.output} → {toParts.output}
                      </p>
                    ) : 'unit' in fromParts && 'unit' in toParts ? (
                      <p className="text-xs text-muted-foreground tabular-nums">
                        {fromParts.unit} → {toParts.unit}
                      </p>
                    ) : null}
                  </li>
                );
              })}
            </ul>
          )}

          <p className="text-xs leading-relaxed text-muted-foreground">
            {targets.some(row => getRowScheduledPromotions(row).length > 0)
              ? uiT(
                  'Standard pricing applies from the next request. Scheduled future promotions and already settled charges remain unchanged.',
                  '下一次调用起按标准价计费，已排期的后续优惠与已产生的费用不变。',
                )
              : uiT(
                  'Standard pricing applies from the next request. Already settled charges remain unchanged.',
                  '下一次调用起按标准价计费，已产生的费用不变。',
                )}
          </p>

          {error && (
            <Alert variant="destructive">
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}

          <DialogFooter>
            <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
              {uiT('Cancel', '取消')}
            </Button>
            <Button
              type="button"
              disabled={busy || targets.length === 0}
              onClick={() => void onConfirm(targets)}
            >
              {busy
                ? uiT('Restoring…', '恢复中…')
                : uiT('Confirm restore standard price', '确认恢复标准价')}
            </Button>
          </DialogFooter>
        </div>
      </DialogContent>
    </Dialog>
  );
}

/**
 * BA1 .136 (367): Dedicated confirmation dialog for cancelling an UNSTARTED scheduled promotion.
 * Never treats the future price as active today and never claims the next request's price increases.
 */
export function CustomerCancelUpcomingDialog({
  customerName,
  row,
  upcoming,
  busy,
  error,
  returnFocusTo,
  onClose,
  onConfirm,
}: {
  customerName: string;
  row: CustomerModelPriceRow;
  upcoming: CustomerActivePromotion;
  busy: boolean;
  error: string;
  returnFocusTo: HTMLElement | null;
  onClose: () => void;
  onConfirm: (row: CustomerModelPriceRow, upcoming: CustomerActivePromotion) => Promise<void>;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const isZh = locale === 'zh-CN';
  const currentTitle = customerName || uiT('Customer', '客户');
  const displayModel = catalogTitle(row.model_alias);
  const fromSec = Number(upcoming.effective_from);
  const untilSec = Number(upcoming.effective_until);
  const isNextMonth = isNextUtcCalendarMonthPromo(upcoming);
  const monthLabel = Number.isFinite(fromSec) ? formatUtcMonthLabel(fromSec, locale) : '';
  const rangeText =
    Number.isFinite(fromSec) && Number.isFinite(untilSec)
      ? formatUtcIntervalRange(fromSec, untilSec, locale)
      : '';
  const rateLabel = formatPromotionRateLabel(row.standard_schedule, upcoming, locale);
  const cancelledSummary = rangeText
    ? isZh
      ? `${rangeText}${rateLabel}`
      : `${rateLabel} (${rangeText})`
    : rateLabel;

  // BD1 .139 (382): When removing a temporary override layered on top of a continuing agreement
  // (e.g. ongoing 90%), show the exact restored underlying rates ($0.80 -> $0.90), NEVER standard price!
  const fallbackSchedule = upcoming.fallback_schedule ?? row.standard_schedule;
  const hasUnderlyingFallback = Boolean(
    upcoming.is_temporary_override ||
      (upcoming.fallback_schedule && !schedulesEqual(upcoming.fallback_schedule, row.standard_schedule)),
  );
  const fallbackRateLabel = hasUnderlyingFallback
    ? formatPromotionRateLabel(
        row.standard_schedule,
        { ...upcoming, schedule: fallbackSchedule },
        locale,
      )
    : '';

  // BB1 .137 (373): State the exact remaining current-period rate (e.g. "七折，不变") and the
  // exact date when standard pricing resumes for the cancelled future period!
  const currentPromo =
    row.active_promotion?.state === 'within_period' ? row.active_promotion : null;
  const currentPriceRowLabel =
    currentPromo && isCurrentUtcCalendarMonthPromo(currentPromo)
      ? uiT('Current month price', '本月价格')
      : uiT('Current price', '当前价格');
  const currentPriceLabel = currentPromo
    ? uiF('{0}, unchanged', [formatPromotionRateLabel(row.standard_schedule, currentPromo, locale)])
    : uiT('Standard price, unchanged', '标准价，不变');
  const stdParts = formatDirectionalParts(row.standard_schedule, row.currency);
  const startLabel = Number.isFinite(fromSec) ? formatUtcNearDate(fromSec, locale) : '';
  const stdFootnote = startLabel
    ? 'input' in stdParts
      ? uiF('Standard pricing applies from {0}: {1} input, {2} output per 1M tokens.', [
          startLabel,
          stdParts.input,
          stdParts.output,
        ])
      : uiF('Standard pricing applies from {0}: {1} per unit.', [startLabel, stdParts.unit])
    : 'input' in stdParts
      ? uiF(
          'Standard pricing continues for that period: {0} input, {1} output per 1M tokens.',
          [stdParts.input, stdParts.output],
        )
      : uiF('Standard pricing continues for that period: {0} per unit.', [stdParts.unit]);

  return (
    <Dialog open onOpenChange={next => { if (!next && !busy) onClose(); }}>
      <DialogContent
        className="sm:max-w-md"
        onCloseAutoFocus={event => {
          if (returnFocusTo?.isConnected) {
            event.preventDefault();
            returnFocusTo.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>
            {hasUnderlyingFallback && monthLabel
              ? uiF('Cancel {0} promotion', [monthLabel])
              : isNextMonth
                ? uiT('Cancel next month promotion', '取消下月优惠')
                : uiT('Cancel scheduled promotion', '取消排期优惠')}
          </DialogTitle>
          <DialogDescription asChild>
            <div className="space-y-0.5 text-sm">
              <p className="font-medium text-foreground break-words">{currentTitle}</p>
              <p className="text-xs text-muted-foreground break-words">{displayModel}</p>
            </div>
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4">
          {hasUnderlyingFallback ? (
            <>
              <p className="text-sm text-foreground">
                {uiF('After cancelling, {0} will be billed at the ongoing {1} rate.', [
                  monthLabel || rangeText,
                  fallbackRateLabel,
                ])}
              </p>
              <DirectionalPriceRows
                fromSchedule={upcoming.schedule}
                toSchedule={fallbackSchedule}
                currency={row.currency}
                locale={locale}
                t={uiT}
                headerPrefix={rangeText || undefined}
              />
            </>
          ) : (
            <>
              <dl className="divide-y divide-border text-sm">
                <div className="flex items-baseline justify-between gap-4 py-2.5">
                  <dt className="text-muted-foreground">{uiT('Scheduled promotion', '取消的优惠')}</dt>
                  <dd className="text-right font-medium text-foreground">{cancelledSummary}</dd>
                </div>
                <div className="flex items-baseline justify-between gap-4 py-2.5">
                  <dt className="text-muted-foreground">{currentPriceRowLabel}</dt>
                  <dd className="text-right font-medium text-foreground">{currentPriceLabel}</dd>
                </div>
              </dl>

              <p className="text-xs leading-relaxed text-muted-foreground tabular-nums">{stdFootnote}</p>
            </>
          )}

          {error && (
            <Alert variant="destructive">
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}

          <DialogFooter>
            <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
              {uiT('Keep promotion', '保留优惠')}
            </Button>
            <Button
              type="button"
              disabled={busy}
              onClick={() => void onConfirm(row, upcoming)}
            >
              {busy ? uiT('Cancelling…', '取消中…') : uiT('Confirm cancellation', '确认取消优惠')}
            </Button>
          </DialogFooter>
        </div>
      </DialogContent>
    </Dialog>
  );
}

/**
 * AU1 335–336 + AY1 358–363: Batch customer pricing dialog for an explicitly frozen set of checked models.
 */
export function CustomerBatchPriceDialog({
  customerName,
  targets,
  busy,
  error,
  returnFocusTo,
  onClose,
  onApply,
}: {
  customerName: string;
  targets: CustomerModelPriceRow[];
  busy: boolean;
  error: string;
  returnFocusTo: HTMLElement | null;
  onClose: () => void;
  onApply: (payload: {
    targets: CustomerModelPriceRow[];
    discountPercent: number;
    effectiveFrom?: number | null;
    effectiveUntil?: number | null;
    validSeconds?: number | null;
    reason: string;
  }) => Promise<void>;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const isZh = locale === 'zh-CN';
  const inputRef = useRef<HTMLTextAreaElement | null>(null);
  const [agreementInput, setAgreementInput] = useState('');
  const [submitAttempted, setSubmitAttempted] = useState(false);

  const parsed = useMemo(
    () =>
      parseCustomerPriceAgreement(agreementInput, {
        isBatch: true,
      }),
    [agreementInput],
  );

  const isCloseOnlyState = parsed.status === 'no_op' || parsed.status === 'unsupported';
  const canSubmit =
    !busy &&
    !isCloseOnlyState &&
    targets.length > 0 &&
    parsed.status === 'ready' &&
    parsed.discountPercent !== null;

  async function handleSubmit(event: FormEvent) {
    event.preventDefault();
    setSubmitAttempted(true);
    if (!canSubmit || parsed.status !== 'ready' || parsed.discountPercent === null) return;
    await onApply({
      targets,
      discountPercent: parsed.discountPercent,
      effectiveFrom: parsed.effectiveFrom,
      effectiveUntil: parsed.validSeconds !== null ? null : parsed.effectiveUntil,
      validSeconds: parsed.validSeconds,
      reason: parsed.reason,
    });
  }

  const currentTitle = customerName || uiT('Customer', '客户');

  return (
    <Dialog open onOpenChange={next => { if (!next && !busy) onClose(); }}>
      <DialogContent
        className="sm:max-w-md"
        onOpenAutoFocus={event => {
          event.preventDefault();
          inputRef.current?.focus();
        }}
        onCloseAutoFocus={event => {
          if (returnFocusTo?.isConnected) {
            event.preventDefault();
            returnFocusTo.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{uiT('Batch pricing', '批量设价')}</DialogTitle>
          <DialogDescription asChild>
            <div className="space-y-0.5 text-sm">
              <p className="font-medium text-foreground break-words">{currentTitle}</p>
              <p className="text-xs text-muted-foreground">
                {uiF('{0} models selected · other models unchanged', [targets.length])}
              </p>
            </div>
          </DialogDescription>
        </DialogHeader>

        <form onSubmit={event => void handleSubmit(event)} className="space-y-4">
          <div className="space-y-2">
            <Label htmlFor="cust-batch-agreement">
              {uiT('Agreed price and duration', '约定价格与期限')}
            </Label>
            <Textarea
              ref={inputRef}
              id="cust-batch-agreement"
              rows={2}
              autoComplete="off"
              value={agreementInput}
              disabled={busy}
              placeholder={uiT('e.g. 20% off this month', '例如，本月八折')}
              onChange={event => {
                setAgreementInput(event.target.value);
                setSubmitAttempted(false);
              }}
            />
          </div>

          {parsed.status === 'ready' && (
            <p className="text-sm font-medium text-foreground">
              {isZh ? parsed.summaryHeadlineZh : parsed.summaryHeadlineEn}
            </p>
          )}

          <ul className="max-h-56 divide-y divide-border overflow-y-auto text-sm">
            {targets.map(row => {
              const currentSchedule = row.active_promotion?.schedule ?? row.standard_schedule;
              const currentPct = row.active_promotion
                ? inferCustomerDiscountPercent(row.standard_schedule, row.active_promotion.schedule)
                : null;
              const previewSchedule =
                parsed.status === 'ready' && parsed.discountPercent !== null
                  ? discountRetailSchedule(row.standard_schedule, parsed.discountPercent)
                  : null;
              const fromParts = formatDirectionalParts(
                parsed.status === 'ready' && parsed.isFutureStart ? row.standard_schedule : currentSchedule,
                row.currency,
              );
              const toParts = previewSchedule
                ? formatDirectionalParts(previewSchedule, row.currency)
                : null;

              return (
                <li key={row.price_id} className="space-y-0.5 py-2.5">
                  <div className="flex items-baseline justify-between gap-3">
                    <span className="font-medium text-foreground break-words">
                      {catalogTitle(row.model_alias)}
                    </span>
                    <span className="shrink-0 font-medium text-foreground">
                      {parsed.status === 'ready' && parsed.discountPercent !== null
                        ? formatZheOrPercent(parsed.discountPercent, locale)
                        : currentPct !== null
                          ? formatZheOrPercent(currentPct, locale)
                          : uiT('Standard price', '标准价')}
                    </span>
                  </div>
                  {toParts && 'input' in fromParts && 'input' in toParts ? (
                    <p className="text-xs text-muted-foreground tabular-nums">
                      {uiT('Input', '输入')} {fromParts.input} → {toParts.input} · {uiT('Output', '输出')}{' '}
                      {fromParts.output} → {toParts.output}
                    </p>
                  ) : toParts && 'unit' in fromParts && 'unit' in toParts ? (
                    <p className="text-xs text-muted-foreground tabular-nums">
                      {fromParts.unit} → {toParts.unit}
                    </p>
                  ) : null}
                </li>
              );
            })}
          </ul>

          {parsed.status === 'ready' ? (
            <p className="text-xs leading-relaxed text-muted-foreground">
              {isZh ? parsed.footnoteZh : parsed.footnoteEn}
            </p>
          ) : parsed.status === 'no_op' || parsed.status === 'unsupported' ? (
            <p role="status" className="text-sm text-foreground">
              {isZh ? parsed.messageZh : parsed.messageEn}
            </p>
          ) : parsed.status === 'error' ? (
            <p
              role={submitAttempted ? 'alert' : 'status'}
              className={`text-xs leading-relaxed ${
                parsed.code === 'missing_duration' && !submitAttempted
                  ? 'text-muted-foreground'
                  : 'text-destructive'
              }`}
            >
              {isZh ? parsed.messageZh : parsed.messageEn}
            </p>
          ) : null}

          {error && (
            <Alert variant="destructive">
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}

          <DialogFooter>
            {isCloseOnlyState ? (
              <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
                {uiT('Close', '关闭')}
              </Button>
            ) : (
              <>
                <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
                  {uiT('Cancel', '取消')}
                </Button>
                <Button type="submit" disabled={!canSubmit}>
                  {busy
                    ? uiT('Saving…', '保存中…')
                    : uiF('Apply to {0} models', [targets.length])}
                </Button>
              </>
            )}
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
