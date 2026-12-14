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
  CustomerModelPriceDialog,
  CustomerRestoreStandardDialog,
} from './customer-pricing-dialogs';
import {
  discountRetailSchedule,
  formatCurrencyName,
  formatDirectionalParts,
  formatUtcMonthDay,
  formatZheOrPercent,
  inferCustomerDiscountPercent,
  isOngoingEpoch,
  loadCustomerPricingSnapshot,
  resetCustomerModelDiscount,
  setCustomerPricingBatch,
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
    () => selectedRows.filter(row => row.active_promotion !== null),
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
      reason,
    }: {
      schedule: RetailSchedule;
      effectiveFrom?: number | null;
      effectiveUntil?: number | null;
      validSeconds?: number | null;
      expectedVersion?: number;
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
                      // Freeze explicit selected snapshot so filter/pagination never expands targets.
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

          {/* Clean model pricing list matching AU1 329, 332, 335 */}
          <ul
            aria-label={uiT('Customer model pricing')}
            className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border"
          >
            {visibleRows.map(row => {
              const promo = row.active_promotion;
              const displayModel = catalogTitle(row.model_alias);
              const inferredPercent = promo
                ? inferCustomerDiscountPercent(row.standard_schedule, promo.schedule)
                : null;
              const activeParts = formatDirectionalParts(
                promo?.schedule ?? row.standard_schedule,
                row.currency,
              );
              const priceLine =
                'input' in activeParts
                  ? `${uiT('Input', '输入')} ${activeParts.input} · ${uiT('Output', '输出')} ${activeParts.output}`
                  : activeParts.unit;
              const promoPrefix = promo
                ? inferredPercent !== null && inferredPercent > 0 && inferredPercent < 100
                  ? formatZheOrPercent(inferredPercent, locale)
                  : uiT('Custom price', '专属价')
                : uiT('Standard price', '标准价');

              const untilEpoch = promo && /^\d+$/.test(promo.effective_until) ? Number(promo.effective_until) : null;
              const fromEpoch = promo && /^\d+$/.test(promo.effective_from) ? Number(promo.effective_from) : null;
              const isScheduled = promo?.state === 'scheduled';
              const ongoing = isOngoingEpoch(untilEpoch);
              const expiryTitle =
                promo && untilEpoch !== null
                  ? isScheduled && fromEpoch !== null
                    ? ongoing
                      ? uiF('Starts {0}', [formatUtcMonthDay(fromEpoch, locale)])
                      : uiF('{0} – {1}', [
                          formatUtcMonthDay(fromEpoch, locale),
                          formatUtcMonthDay(untilEpoch, locale),
                        ])
                    : ongoing
                      ? uiT('Ongoing', '长期有效')
                      : uiF('Ends {0}', [formatUtcMonthDay(untilEpoch, locale)])
                  : '';
              const expirySub =
                promo && untilEpoch !== null
                  ? isScheduled
                    ? uiT('Current month stays at standard price', '本月仍按标准价计费，到期自动恢复')
                    : ongoing
                      ? uiT('Continues until changed', '变更前持续生效')
                      : uiT('Returns to standard pricing after expiry', '到期后按标准价计费')
                  : '';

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
                        <p className="text-xs text-muted-foreground tabular-nums break-words">
                          {promoPrefix} · {priceLine}
                          {!uniformUnitSubtitle && (
                            <>
                              {' · '}
                              {formatCurrencyName(row.currency, locale)}
                            </>
                          )}
                        </p>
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
                      {promo ? uiT('Edit', '修改') : uiT('Set custom price', '设置专属价')}
                    </Button>
                  </div>

                  {/* AU1 332: Dedicated expiry & explicit Restore standard price row when active */}
                  {promo && (
                    <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 bg-muted/20">
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <p className="text-sm font-medium text-foreground">{expiryTitle}</p>
                        <p className="text-xs text-muted-foreground">{expirySub}</p>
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
