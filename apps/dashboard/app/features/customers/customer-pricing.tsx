import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router';
import { IconCurrencyDollar, IconRefresh, IconSearch } from '@tabler/icons-react';
import type { RetailSchedule } from '@niu-io/sdk/admin';
import { TableSkeleton } from '@/components/PageSkeletons';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { ProviderRequestError } from '@/features/providers/api';
import { catalogTitle } from '@/lib/providers';
import { translateUI, useLocale as useUILocale } from '@/shell/ui-locale';
import {
  CustomerBatchPriceDialog,
  CustomerCancelUpcomingDialog,
  CustomerModelPriceDialog,
  CustomerRestoreStandardDialog,
} from './customer-pricing-dialogs';
import {
  discountRetailSchedule,
  formatCurrencyName,
  formatDirectionalParts,
  formatPromotionRateLabel,
  formatUtcEndMonthDay,
  formatUtcIntervalRange,
  formatUtcMonthDay,
  formatUtcMonthLabel,
  formatZheOrPercent,
  getRowScheduledPromotions,
  isCurrentUtcCalendarMonthPromo,
  isNextUtcCalendarMonthPromo,
  isOngoingEpoch,
  loadCustomerPricingSnapshot,
  resetCustomerModelDiscount,
  setCustomerPricingBatch,
  type CustomerActivePromotion,
  type CustomerModelPriceRow,
} from './customer-pricing-model';

export {
  discountRetailSchedule,
  inferCustomerDiscountPercent,
  parseCustomerDiscountInput,
  parseCustomerPriceAgreement,
} from './customer-pricing-model';

export function CustomerPricingPanel({
  token,
  organizationId,
  customerName: explicitCustomerName,
  showRefresh = true,
  onBusyChange,
  onChanged,
  onNavigateAway,
}: {
  token: string;
  organizationId: string;
  customerName?: string;
  showRefresh?: boolean;
  onBusyChange?: (busy: boolean) => void;
  onChanged?: () => void;
  onNavigateAway?: () => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const [rows, setRows] = useState<CustomerModelPriceRow[]>([]);
  const [loadedCustomerName, setLoadedCustomerName] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [filter, setFilter] = useState('');
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [busy, setBusyState] = useState(false);

  const [editingRow, setEditingRow] = useState<CustomerModelPriceRow | null>(null);
  const [restoreTargets, setRestoreTargets] = useState<CustomerModelPriceRow[] | null>(null);
  const [cancelUpcomingTarget, setCancelUpcomingTarget] = useState<{
    row: CustomerModelPriceRow;
    upcoming: CustomerActivePromotion;
  } | null>(null);
  const [batchTargetsSnapshot, setBatchTargetsSnapshot] = useState<CustomerModelPriceRow[] | null>(null);
  const [dialogError, setDialogError] = useState('');

  const abortRef = useRef<AbortController | null>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const customerName = explicitCustomerName?.trim() || loadedCustomerName;

  const setBusy = useCallback(
    (next: boolean) => {
      setBusyState(next);
      onBusyChange?.(next);
    },
    [onBusyChange],
  );

  const load = useCallback(async () => {
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    setLoading(true);
    setError('');
    try {
      const snapshot = await loadCustomerPricingSnapshot(token, organizationId, controller.signal);
      if (controller.signal.aborted) return;
      setRows(snapshot.items);
      if (snapshot.organization_name) {
        setLoadedCustomerName(snapshot.organization_name);
      }
      setSelectedIds(prev => {
        const next = new Set<string>();
        for (const row of snapshot.items) {
          if (prev.has(row.price_id)) next.add(row.price_id);
        }
        return next;
      });
    } catch (failure) {
      if (!controller.signal.aborted) {
        setError(failure instanceof Error ? failure.message : translateUI('Could not load customer pricing.'));
      }
    } finally {
      if (!controller.signal.aborted) setLoading(false);
    }
  }, [organizationId, token]);

  useEffect(() => {
    void load();
    return () => abortRef.current?.abort();
  }, [load]);

  const hasMultipleModels = rows.length > 1;
  const visibleRows = useMemo(() => {
    if (!hasMultipleModels) return rows;
    const query = filter.trim().toLowerCase();
    if (!query) return rows;
    return rows.filter(
      row =>
        row.model_alias.toLowerCase().includes(query) ||
        catalogTitle(row.model_alias).toLowerCase().includes(query),
    );
  }, [filter, hasMultipleModels, rows]);

  // AU1 335–336: Batch pricing acts ONLY on explicitly selected models — NEVER silently defaults to all models.
  const selectedRows = useMemo(
    () => rows.filter(row => selectedIds.has(row.price_id)),
    [rows, selectedIds],
  );
  const selectedDiscountedRows = useMemo(
    () =>
      selectedRows.filter(
        row => row.active_promotion !== null && row.active_promotion.state === 'within_period',
      ),
    [selectedRows],
  );

  const uniformUnitSubtitle = useMemo(() => {
    if (rows.length === 0) return null;
    const currencies = new Set(rows.map(r => r.currency.toUpperCase()));
    const kinds = new Set(rows.map(r => r.standard_schedule.kind));
    if (currencies.size !== 1 || kinds.size !== 1) return null;
    const currency = Array.from(currencies)[0];
    const kind = Array.from(kinds)[0];
    const unitLabel = kind === 'text' ? uiT('Per 1M tokens', '每百万 Token') : uiT('Per unit', '按次计费');
    return `${uiT('Custom pricing', '专属价格')} · ${unitLabel} · ${formatCurrencyName(currency, locale)}`;
  }, [rows, locale, uiT]);

  function toggleOne(priceId: string, checked: boolean) {
    setSelectedIds(prev => {
      const next = new Set(prev);
      if (checked) next.add(priceId);
      else next.delete(priceId);
      return next;
    });
  }

  async function applyBatch({
    targets,
    discountPercent,
    effectiveFrom,
    effectiveUntil,
    validSeconds,
    reason,
  }: {
    targets: CustomerModelPriceRow[];
    discountPercent: number;
    effectiveFrom?: number | null;
    effectiveUntil?: number | null;
    validSeconds?: number | null;
    reason: string;
  }) {
    if (!targets.length || busy) return;
    setBusy(true);
    setDialogError('');
    setError('');
    setNotice('');
    try {
      await setCustomerPricingBatch(
        token,
        organizationId,
        targets.map(row => ({
          price_id: row.price_id,
          schedule: discountRetailSchedule(row.standard_schedule, discountPercent),
          ...(typeof effectiveFrom === 'number' ? { effective_from: effectiveFrom } : {}),
          ...(typeof effectiveUntil === 'number' ? { effective_until: effectiveUntil } : {}),
          ...(typeof validSeconds === 'number' ? { valid_seconds: validSeconds } : {}),
          expected_version: /^\d+$/.test(row.version) ? Number(row.version) : undefined,
          reason,
        })),
      );
      setBatchTargetsSnapshot(null);
      setSelectedIds(new Set());
      setNotice(
        uiF('Applied {0} to {1} models.', [
          formatZheOrPercent(discountPercent, locale),
          targets.length,
        ]),
      );
      await load();
      onChanged?.();
    } catch (failure) {
      if (failure instanceof ProviderRequestError && failure.status === 409) {
        setDialogError(
          uiT(
            'Pricing changed before your edit was saved. Latest prices have been refreshed; review and try again.',
            '保存前价格已发生变化。已刷新最新价格，请核对后再操作。',
          ),
        );
        await load();
      } else {
        setDialogError(failure instanceof Error ? failure.message : uiT('Could not save customer pricing.'));
      }
    } finally {
      setBusy(false);
    }
  }

  async function saveSingleRow(
    row: CustomerModelPriceRow,
    {
      schedule,
      effectiveFrom,
      effectiveUntil,
      validSeconds,
      expectedVersion,
      replaceAgreementId,
      reason,
    }: {
      schedule: RetailSchedule;
      effectiveFrom?: number | null;
      effectiveUntil?: number | null;
      validSeconds?: number | null;
      expectedVersion?: number;
      replaceAgreementId?: string;
      reason: string;
    },
  ) {
    if (busy) return;
    setBusy(true);
    setDialogError('');
    setError('');
    setNotice('');
    try {
      await setCustomerPricingBatch(token, organizationId, [
        {
          price_id: row.price_id,
          schedule,
          ...(typeof effectiveFrom === 'number' ? { effective_from: effectiveFrom } : {}),
          ...(typeof effectiveUntil === 'number' ? { effective_until: effectiveUntil } : {}),
          ...(typeof validSeconds === 'number' ? { valid_seconds: validSeconds } : {}),
          expected_version: expectedVersion,
          ...(replaceAgreementId ? { replace_agreement_id: replaceAgreementId } : {}),
          reason,
        },
      ]);
      setEditingRow(null);
      setNotice(uiF('Saved customer pricing for {0}.', [catalogTitle(row.model_alias)]));
      await load();
      onChanged?.();
    } catch (failure) {
      if (failure instanceof ProviderRequestError && failure.status === 409) {
        setDialogError(
          uiT(
            'Pricing changed before your edit was saved. Latest prices have been refreshed; review and try again.',
            '保存前价格已发生变化。已刷新最新价格，请核对后再操作。',
          ),
        );
        await load();
      } else {
        setDialogError(failure instanceof Error ? failure.message : uiT('Could not save customer pricing.'));
      }
    } finally {
      setBusy(false);
    }
  }

  async function confirmRestoreStandard(targets: CustomerModelPriceRow[]) {
    if (!targets.length || busy) return;
    setBusy(true);
    setDialogError('');
    setError('');
    setNotice('');
    try {
      if (targets.length === 1) {
        const single = targets[0];
        const expectedVersion = /^\d+$/.test(single.version) ? Number(single.version) : undefined;
        await resetCustomerModelDiscount(token, organizationId, single.price_id, expectedVersion);
        setNotice(uiF('Restored {0} to standard pricing.', [catalogTitle(single.model_alias)]));
      } else {
        await setCustomerPricingBatch(
          token,
          organizationId,
          targets.map(row => ({
            price_id: row.price_id,
            schedule: null,
            expected_version: /^\d+$/.test(row.version) ? Number(row.version) : undefined,
            reason: 'Reset to platform standard price',
          })),
        );
        setNotice(uiF('Restored {0} models to standard pricing.', [targets.length]));
      }
      setRestoreTargets(null);
      setSelectedIds(new Set());
      await load();
      onChanged?.();
    } catch (failure) {
      if (failure instanceof ProviderRequestError && failure.status === 409) {
        setDialogError(
          uiT(
            'Pricing changed before your confirmation was processed. Latest prices have been refreshed.',
            '确认前价格已发生变化，已刷新最新状态。',
          ),
        );
        await load();
      } else {
        setDialogError(failure instanceof Error ? failure.message : uiT('Could not reset customer pricing.'));
      }
    } finally {
      setBusy(false);
    }
  }

  async function confirmCancelUpcoming(
    row: CustomerModelPriceRow,
    upcoming: CustomerActivePromotion,
  ) {
    if (busy) return;
    setBusy(true);
    setDialogError('');
    setError('');
    setNotice('');
    try {
      const expectedVersion = /^\d+$/.test(row.version) ? Number(row.version) : undefined;
      await resetCustomerModelDiscount(token, organizationId, row.price_id, expectedVersion, {
        promotionId: upcoming.revision,
        requireScheduled: true,
      });
      setCancelUpcomingTarget(null);
      setNotice(uiF('Cancelled upcoming promotion for {0}.', [catalogTitle(row.model_alias)]));
      await load();
      onChanged?.();
    } catch (failure) {
      if (failure instanceof ProviderRequestError && failure.status === 409) {
        setDialogError(
          uiT(
            'This scheduled promotion has already started or changed. Latest pricing has been refreshed.',
            '该排期优惠已开始生效或发生变更，已刷新最新价格状态。',
          ),
        );
        await load();
      } else {
        setDialogError(failure instanceof Error ? failure.message : uiT('Could not cancel upcoming promotion.'));
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-4">
      {notice && (
        <p role="status" className="text-sm text-foreground">
          {notice}
        </p>
      )}
      {error && (
        <Alert variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
            <span>{error}</span>
            <Button type="button" variant="outline" size="sm" disabled={busy || loading} onClick={() => void load()}>
              {uiT('Retry')}
            </Button>
          </AlertDescription>
        </Alert>
      )}

      {loading && !rows.length ? (
        <TableSkeleton columns={3} rows={3} label={uiT('Loading customer pricing…')} />
      ) : !rows.length ? (
        <Empty className="min-h-40">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <IconCurrencyDollar size={20} aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle>{uiT('No standard prices yet')}</EmptyTitle>
            <EmptyDescription>
              {uiT(
                'Enable models in Providers or publish standard prices first before setting customer-specific discounts.',
                '请先在模型供应商中启用模型或在标准售价中发布价格，再为客户设置专属价格。',
              )}
            </EmptyDescription>
          </EmptyHeader>
          <div className="flex flex-wrap gap-2">
            <Button asChild variant="outline" size="sm" onClick={onNavigateAway}>
              <Link to="/admin/providers">{uiT('Open Providers', '前往模型供应商')}</Link>
            </Button>
            <Button asChild variant="outline" size="sm" onClick={onNavigateAway}>
              <Link to="/admin/pricing">{uiT('Open Standard pricing', '前往标准售价')}</Link>
            </Button>
          </div>
        </Empty>
      ) : (
        <div className="space-y-3">
          {/* Header & actions: for 1 eligible model, OMIT batch pricing, search, and checkboxes (AU1 329–330). */}
          <div className="flex flex-wrap items-center justify-between gap-2">
            {uniformUnitSubtitle ? (
              <p className="text-xs text-muted-foreground">{uniformUnitSubtitle}</p>
            ) : (
              <span />
            )}

            <div className="flex flex-wrap items-center gap-2">
              {hasMultipleModels && (
                <>
                  <Button
                    type="button"
                    size="sm"
                    variant={selectedRows.length > 0 ? 'default' : 'outline'}
                    disabled={busy || selectedRows.length === 0}
                    onClick={event => {
                      openerRef.current = event.currentTarget;
                      setDialogError('');
                      setBatchTargetsSnapshot([...selectedRows]);
                    }}
                  >
                    {selectedRows.length > 0
                      ? uiF('Batch pricing ({0})', [selectedRows.length])
                      : uiT('Batch pricing', '批量设价')}
                  </Button>
                  {selectedDiscountedRows.length > 0 && (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={busy}
                      onClick={event => {
                        openerRef.current = event.currentTarget;
                        setDialogError('');
                        setRestoreTargets([...selectedDiscountedRows]);
                      }}
                    >
                      {uiT('Restore standard price', '恢复标准价')}
                    </Button>
                  )}
                </>
              )}
              {showRefresh && (
                <Button type="button" variant="outline" size="sm" disabled={loading || busy} onClick={() => void load()}>
                  <IconRefresh size={14} aria-hidden="true" />
                  <span>{uiT('Refresh')}</span>
                </Button>
              )}
            </div>
          </div>

          {hasMultipleModels && rows.length > 4 && (
            <div className="relative w-full min-w-0 sm:max-w-xs">
              <IconSearch
                size={15}
                className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-muted-foreground"
                aria-hidden="true"
              />
              <Input
                type="search"
                className="pl-9"
                aria-label={uiT('Filter models')}
                placeholder={uiT('Filter by model…')}
                value={filter}
                onChange={event => setFilter(event.target.value)}
              />
            </div>
          )}

          {/* Clean model pricing list matching AU1 329, 332, 335, BA1 366–368 & BB1 370, 372 */}
          <ul
            aria-label={uiT('Customer model pricing')}
            className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border"
          >
            {visibleRows.map(row => {
              // BA1 .136 & BB1 .137 (366–373): Strictly separate CURRENT effective pricing from
              // ALL non-overlapping UPCOMING scheduled periods. Never repeat the model name on
              // each period row and keep input/output rate pairs intact on narrow screens.
              const currentPromo =
                row.active_promotion?.state === 'within_period' ? row.active_promotion : null;
              const scheduledPromos = getRowScheduledPromotions(row);
              const hasBothCurrentAndScheduled = Boolean(currentPromo && scheduledPromos.length > 0);
              const displayModel = catalogTitle(row.model_alias);
              const currentRateLabel = currentPromo
                ? formatPromotionRateLabel(row.standard_schedule, currentPromo, locale)
                : uiT('Current standard price', '当前标准价');
              const currentParts = formatDirectionalParts(
                currentPromo?.schedule ?? row.standard_schedule,
                row.currency,
              );

              const untilEpoch =
                currentPromo && /^\d+$/.test(currentPromo.effective_until)
                  ? Number(currentPromo.effective_until)
                  : null;
              const ongoing = isOngoingEpoch(untilEpoch);
              const expiryTitle =
                currentPromo && untilEpoch !== null
                  ? ongoing
                    ? uiT('Ongoing', '长期有效')
                    : uiF('Ends {0}', [formatUtcEndMonthDay(untilEpoch, locale)])
                  : '';
              const expirySub =
                currentPromo && untilEpoch !== null
                  ? ongoing
                    ? ''
                    : uiT('Returns to standard pricing after expiry', '到期后按标准价计费')
                  : '';
              const currentPeriodHeading = currentPromo
                ? ongoing
                  ? locale === 'zh-CN'
                    ? `长期${currentRateLabel}`
                    : `${currentRateLabel} · ${uiT('Ongoing', '长期有效')}`
                  : isCurrentUtcCalendarMonthPromo(currentPromo)
                    ? locale === 'zh-CN'
                      ? `本月${currentRateLabel}`
                      : `${currentRateLabel} · ${uiT('This month', '本月')}`
                    : currentRateLabel
                : uiT('Current standard price', '当前标准价');

              const renderRatePair = (parts: { input: string; output: string } | { unit: string }) =>
                'input' in parts ? (
                  <span className="inline-flex flex-wrap items-baseline gap-x-1.5 tabular-nums">
                    <span className="whitespace-nowrap">
                      {uiT('Input', '输入')} {parts.input}
                    </span>
                    <span aria-hidden="true">·</span>
                    <span className="whitespace-nowrap">
                      {uiT('Output', '输出')} {parts.output}
                    </span>
                  </span>
                ) : (
                  <span className="whitespace-nowrap tabular-nums">{parts.unit}</span>
                );

              const renderScheduledRow = (upcoming: CustomerActivePromotion) => {
                const upcomingFrom = /^\d+$/.test(upcoming.effective_from)
                  ? Number(upcoming.effective_from)
                  : null;
                const upcomingUntil = /^\d+$/.test(upcoming.effective_until)
                  ? Number(upcoming.effective_until)
                  : null;
                const upcomingRateLabel = formatPromotionRateLabel(
                  row.standard_schedule,
                  upcoming,
                  locale,
                );
                const upcomingParts = formatDirectionalParts(upcoming.schedule, row.currency);
                const upcomingRange =
                  upcomingFrom !== null && upcomingUntil !== null
                    ? isOngoingEpoch(upcomingUntil)
                      ? uiF('Starts {0}', [formatUtcMonthDay(upcomingFrom, locale)])
                      : formatUtcIntervalRange(upcomingFrom, upcomingUntil, locale)
                    : '';
                const isNextMonth = isNextUtcCalendarMonthPromo(upcoming);
                const upcomingMonthLabel =
                  upcomingFrom !== null ? formatUtcMonthLabel(upcomingFrom, locale) : '';
                const isTempOverride = Boolean(upcoming.is_temporary_override);
                const upcomingHeading =
                  isTempOverride && upcomingMonthLabel
                    ? uiF('{0} only · {1}', [upcomingMonthLabel, upcomingRateLabel])
                    : upcoming.reason?.trim() ||
                      (isNextMonth
                        ? locale === 'zh-CN'
                          ? `下月${upcomingRateLabel}`
                          : `${upcomingRateLabel} · ${uiT('Next month', '下月')}`
                        : uiF('Upcoming {0}', [upcomingRateLabel]));

                return (
                  <div
                    key={upcoming.revision}
                    className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 bg-muted/20"
                  >
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <p className="text-sm font-medium text-foreground break-words">
                        {upcomingHeading}
                      </p>
                      <div className="flex flex-wrap items-baseline gap-x-1.5 gap-y-0.5 text-xs text-muted-foreground tabular-nums">
                        {upcomingRange && (
                          <>
                            <span className="whitespace-nowrap">{upcomingRange}</span>
                            <span aria-hidden="true">·</span>
                          </>
                        )}
                        {renderRatePair(upcomingParts)}
                      </div>
                    </div>
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={busy}
                      onClick={event => {
                        openerRef.current = event.currentTarget;
                        setDialogError('');
                        setCancelUpcomingTarget({ row, upcoming });
                      }}
                    >
                      {isTempOverride && upcomingMonthLabel
                        ? uiF('Cancel {0} promotion', [upcomingMonthLabel])
                        : isNextMonth
                          ? uiT('Cancel next month promotion', '取消下月优惠')
                          : uiT('Cancel scheduled promotion', '取消排期优惠')}
                    </Button>
                  </div>
                );
              };

              if (hasBothCurrentAndScheduled && currentPromo) {
                return (
                  <li key={row.price_id} className="divide-y divide-border/70">
                    {/* BB1 370 & 372: Model named once cleanly above its distinct period rows */}
                    <div className="flex items-center gap-3 px-4 py-2.5 bg-muted/10">
                      {hasMultipleModels && (
                        <Checkbox
                          aria-label={uiF('Select {0}', [displayModel])}
                          checked={selectedIds.has(row.price_id)}
                          disabled={busy}
                          onCheckedChange={checked => toggleOne(row.price_id, checked === true)}
                        />
                      )}
                      <p className="min-w-0 flex-1 text-sm font-medium text-foreground break-words">
                        {displayModel}
                        {displayModel !== row.model_alias && (
                          <span className="sr-only"> {row.model_alias}</span>
                        )}
                      </p>
                    </div>

                    {/* Current active period row */}
                    <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <p className="text-sm font-medium text-foreground break-words">
                          {currentPeriodHeading}
                        </p>
                        <div className="flex flex-wrap items-baseline gap-x-1.5 gap-y-0.5 text-xs text-muted-foreground tabular-nums">
                          {expiryTitle && !ongoing && (
                            <>
                              <span className="whitespace-nowrap">{expiryTitle}</span>
                              <span aria-hidden="true">·</span>
                            </>
                          )}
                          {renderRatePair(currentParts)}
                          {!uniformUnitSubtitle && (
                            <>
                              <span aria-hidden="true">·</span>
                              <span className="whitespace-nowrap">
                                {formatCurrencyName(row.currency, locale)}
                              </span>
                            </>
                          )}
                        </div>
                      </div>
                      <div className="flex flex-wrap items-center gap-2 shrink-0">
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          disabled={busy}
                          onClick={event => {
                            openerRef.current = event.currentTarget;
                            setDialogError('');
                            setEditingRow(row);
                          }}
                        >
                          {uiT('Edit', '修改')}
                        </Button>
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          disabled={busy}
                          onClick={event => {
                            openerRef.current = event.currentTarget;
                            setDialogError('');
                            setRestoreTargets([row]);
                          }}
                        >
                          {uiT('Restore standard price', '恢复标准价')}
                        </Button>
                      </div>
                    </div>

                    {/* Distinct scheduled future period rows */}
                    {scheduledPromos.map(renderScheduledRow)}
                  </li>
                );
              }

              return (
                <li key={row.price_id} className="divide-y divide-border/70">
                  <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
                    <div className="flex min-w-0 flex-1 items-start gap-3">
                      {hasMultipleModels && (
                        <Checkbox
                          className="mt-1"
                          aria-label={uiF('Select {0}', [displayModel])}
                          checked={selectedIds.has(row.price_id)}
                          disabled={busy}
                          onCheckedChange={checked => toggleOne(row.price_id, checked === true)}
                        />
                      )}
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <p className="text-sm font-medium text-foreground break-words">
                          {displayModel}
                          {displayModel !== row.model_alias && (
                            <span className="sr-only"> {row.model_alias}</span>
                          )}
                        </p>
                        <div className="flex flex-wrap items-baseline gap-x-1.5 gap-y-0.5 text-xs text-muted-foreground tabular-nums">
                          <span className="whitespace-nowrap">{currentRateLabel}</span>
                          <span aria-hidden="true">·</span>
                          {renderRatePair(currentParts)}
                          {!uniformUnitSubtitle && (
                            <>
                              <span aria-hidden="true">·</span>
                              <span className="whitespace-nowrap">
                                {formatCurrencyName(row.currency, locale)}
                              </span>
                            </>
                          )}
                        </div>
                      </div>
                    </div>
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={busy}
                      onClick={event => {
                        openerRef.current = event.currentTarget;
                        setDialogError('');
                        setEditingRow(row);
                      }}
                    >
                      {currentPromo ? uiT('Edit', '修改') : uiT('Set custom price', '设置专属价')}
                    </Button>
                  </div>

                  {/* AU1 332: Active custom price expiry & Restore standard price row */}
                  {currentPromo && (
                    <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 bg-muted/20">
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <p className="text-sm font-medium text-foreground">{expiryTitle}</p>
                        {expirySub && <p className="text-xs text-muted-foreground">{expirySub}</p>}
                      </div>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={busy}
                        onClick={event => {
                          openerRef.current = event.currentTarget;
                          setDialogError('');
                          setRestoreTargets([row]);
                        }}
                      >
                        {uiT('Restore standard price', '恢复标准价')}
                      </Button>
                    </div>
                  )}

                  {/* BA1 .136 (366–368): Dedicated row(s) for unstarted future promotion(s) */}
                  {scheduledPromos.map(renderScheduledRow)}
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {editingRow && (
        <CustomerModelPriceDialog
          key={`${editingRow.price_id}:${editingRow.version}`}
          customerName={customerName}
          row={editingRow}
          busy={busy}
          error={dialogError}
          returnFocusTo={openerRef.current}
          onClose={() => setEditingRow(null)}
          onSave={payload => saveSingleRow(editingRow, payload)}
          onRestoreStandard={async target => {
            await confirmRestoreStandard([target]);
            setEditingRow(null);
          }}
        />
      )}

      {restoreTargets && restoreTargets.length > 0 && (
        <CustomerRestoreStandardDialog
          key={restoreTargets.map(r => `${r.price_id}:${r.version}`).join(',')}
          customerName={customerName}
          targets={restoreTargets}
          busy={busy}
          error={dialogError}
          returnFocusTo={openerRef.current}
          onClose={() => setRestoreTargets(null)}
          onConfirm={confirmRestoreStandard}
        />
      )}

      {cancelUpcomingTarget && (
        <CustomerCancelUpcomingDialog
          key={`${cancelUpcomingTarget.row.price_id}:${cancelUpcomingTarget.upcoming.revision}`}
          customerName={customerName}
          row={cancelUpcomingTarget.row}
          upcoming={cancelUpcomingTarget.upcoming}
          busy={busy}
          error={dialogError}
          returnFocusTo={openerRef.current}
          onClose={() => setCancelUpcomingTarget(null)}
          onConfirm={confirmCancelUpcoming}
        />
      )}

      {batchTargetsSnapshot && batchTargetsSnapshot.length > 0 && (
        <CustomerBatchPriceDialog
          key={batchTargetsSnapshot.map(r => `${r.price_id}:${r.version}`).join(',')}
          customerName={customerName}
          targets={batchTargetsSnapshot}
          busy={busy}
          error={dialogError}
          returnFocusTo={openerRef.current}
          onClose={() => setBatchTargetsSnapshot(null)}
          onApply={applyBatch}
        />
      )}
    </div>
  );
}
