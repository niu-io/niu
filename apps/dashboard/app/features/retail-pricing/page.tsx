import { DropdownMenu, DropdownMenuTrigger, DropdownMenuContent, DropdownMenuItem, DropdownMenuRadioGroup, DropdownMenuRadioItem } from '@/components/ui/dropdown-menu';
import { Empty, EmptyContent, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { translateUI } from '@/shell/ui-locale';
import { readLocale as readUILocale } from '@/shell/ui-locale';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import LegacyMediaContracts from './legacy-media';
import { mediaPrice, PriceComparison, supplyStateOf, type PricingHealth } from './pricing-health';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { IconAlertTriangle, IconChevronDown, IconCurrencyDollar, IconSearch, IconDots, IconRefresh } from '@tabler/icons-react';
import { ListRowsSkeleton, TableSkeleton } from '@/components/PageSkeletons';
import { fetchQuery, invalidateQueries, peekQuery } from '@/lib/query-cache';
import { useDashboardContext } from '@/shell/dashboard-context';
import { usePlatformCurrency, type BillingMode } from '@/shell/platform-currency';
import PageHeader from '@/components/PageHeader';
import ProviderLogo from '@/components/ProviderLogo';
import { modelIdentity } from '@/lib/providers';
import { formatStatementMoney, money } from '@/lib/money';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Sheet, SheetContent, SheetDescription, SheetFooter, SheetHeader, SheetTitle } from '@/components/ui/sheet';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { request } from '@/features/providers/api';
import { TextStandardEditor } from './text-editor';
import { MediaStandardEditor } from './media-editor';
import { PromotionEditor } from './promotion-editor';
import { ScheduleRevision, SellingSchedule } from './schedule';
import { PromotionsManager } from './promotions';
import { BrandedUnitTariffsSection } from './unit-tariffs';
import SellingPolicyProposalBanner from '@/features/pricing/SellingPolicyProposalBanner';
import { buildAlignedTextScheduleFromHealth, type AlignedDimensionChange, type TextScheduleFloorResult } from './schedule-floor';
import {
  defaultSuggestedExchangeRate,
  findCurrencyMismatchTextRows,
  parseExchangeRate,
  scaleTextScheduleByRate,
  type RetailPriceRowWithHealth,
} from './currency-conversion';
import type { RetailLatestCharge, RetailPriceRecord, RetailPriceHistory } from '@niu-io/sdk/admin';

function looksLikeRawEndpointHost(value: string): boolean {
  const trimmed = value.trim().toLowerCase();
  if (!trimmed) return true;
  if (/^https?:\/\//.test(trimmed)) return true;
  if (/^(?:localhost|\d{1,3}(?:\.\d{1,3}){3})(?::\d+)?(?:\/[^\s]*)?$/.test(trimmed)) return true;
  return false;
}

function formatChargeTimestamp(iso: string, locale: string): string {
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) return iso;
  if (locale.toLowerCase().startsWith('zh')) {
    const month = parsed.getMonth() + 1;
    const day = parsed.getDate();
    const hh = String(parsed.getHours()).padStart(2, '0');
    const mm = String(parsed.getMinutes()).padStart(2, '0');
    const ss = String(parsed.getSeconds()).padStart(2, '0');
    return `${month} 月 ${day} 日 ${hh}:${mm}:${ss}`;
  }
  return parsed.toLocaleString(locale, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  });
}

const base = '/api/v1/admin/pricing/standard-prices';
const date = (value: string) => Number.isFinite(Date.parse(value)) ? new Date(value).toLocaleString(readUILocale()) : translateUI('Date unavailable');
const seconds = (value: string) => /^\d+$/.test(value) ? date(new Date(Number(value) * 1000).toISOString()) : translateUI('Date unavailable');
export default function RetailPricingRoute() {
  const { token, refreshModels } = useDashboardContext();
  return <Standards key={token} token={token} refreshModels={refreshModels} />;
}
function Standards({ token, refreshModels }: { token: string; refreshModels: () => Promise<void> }) {
  const { t: uiT, format: uiF } = useUILocale();
  const { billingMode, currency, unit } = usePlatformCurrency();
  const [search, setSearch] = useSearchParams();
  const tabParam = search.get('tab');
  const [viewMode, setViewMode] = useState<BillingMode | null>(
    tabParam === 'credits' || tabParam === 'currency' ? tabParam : null,
  );
  const activeMode: BillingMode = billingMode ?? 'currency';
  const showModeTabs = activeMode === 'credits' || Boolean(unit) || tabParam === 'credits' || tabParam === 'currency';
  const mode: BillingMode = tabParam === 'credits' || tabParam === 'currency'
    ? tabParam
    : viewMode ?? activeMode;
  const billingBadge = <Badge variant="secondary">{uiT("Used for billing", "计费中")}</Badge>;
  const scope = token || 'public';
  const firstPagePath = base + '?limit=50';
  const initialPage = peekQuery<{ data: (RetailPriceRecord & { pricing_health?: PricingHealth })[]; next_after: string | null }>(scope, firstPagePath);
  const [rows, setRows] = useState<(RetailPriceRecord & { pricing_health?: PricingHealth })[]>(() => Array.isArray(initialPage?.data) ? initialPage.data : []);
  const [cursor, setCursor] = useState<string | null>(() => initialPage?.next_after ?? null);
  const [loading, setLoading] = useState(() => !initialPage), [error, setError] = useState(''), [filter, setFilter] = useState('');
  const priceSearch = useRef<HTMLInputElement>(null);
  const [supplyFilter, setSupplyFilter] = useState<'all' | 'active' | 'below_cost' | 'inactive'>('all');
  const [alignDialogOpen, setAlignDialogOpen] = useState(false);
  const [convertDialogOpen, setConvertDialogOpen] = useState(false);
  const [failed, setFailed] = useState<string>(), [selected, setSelected] = useState<RetailPriceRecord | null>(null);
  const [latestChargeRow, setLatestChargeRow] = useState<RetailPriceRecord | null>(null);
  const [editor, setEditor] = useState<{ kind: 'text' | 'media'; previous: RetailPriceRecord | null; initialModel?: string } | null>(null);
  const [editorOpen, setEditorOpen] = useState(false);
  const [notice, setNotice] = useState('');
  const dialogOpener = useRef<HTMLButtonElement | null>(null);
  const publishButton = useRef<HTMLButtonElement>(null);
  function restorePricingFocus(event: Event) {
    const target = dialogOpener.current?.isConnected ? dialogOpener.current : publishButton.current;
    if (target && !target.disabled) {
      event.preventDefault();
      target.focus();
    }
  }
  const legacyOpener = useRef<HTMLButtonElement>(null);
  const [legacyOpen, setLegacyOpen] = useState(false);
  const [promotion, setPromotion] = useState<RetailPriceRecord | null>(null);
  const [managed, setManaged] = useState<RetailPriceRecord | null>(null);
  const active = useRef<AbortController | null>(null);
  async function load(after?: string, force = false) {
    active.current?.abort(); const controller = new AbortController(); active.current = controller;
    setLoading(true); setError(''); setFailed(undefined);
    try {
      const path = base + '?limit=50' + (after ? '&after=' + encodeURIComponent(after) : '');
      const result = after
        ? await request<{ data: (RetailPriceRecord & { pricing_health?: PricingHealth })[]; next_after: string | null }>(token, path, 'GET', undefined, controller.signal)
        : await fetchQuery(
            scope,
            path,
            signal => request<{ data: (RetailPriceRecord & { pricing_health?: PricingHealth })[]; next_after: string | null }>(token, path, 'GET', undefined, signal),
            { signal: controller.signal, force, awaitRevalidate: true },
          );
      if (controller.signal.aborted) return;
      if (!Array.isArray(result.data) || result.next_after === after) throw new Error('Price page did not advance. Refresh prices.');
      setRows(current => after ? [...current, ...result.data.filter(row => !current.some(item => item.price_id === row.price_id))] : result.data); setCursor(result.next_after);
    } catch (failure) { if (!controller.signal.aborted) { setFailed(after); setError(failure instanceof Error ? failure.message : 'Standard prices unavailable.'); } }
    finally { if (!controller.signal.aborted) setLoading(false); }
  }
  function closeEditor(pending: boolean, conflict = false) {
    setEditorOpen(false);
    if (!pending) setEditor(null);
    if (conflict) reloadFresh();
  }
  const reloadFresh = () => {
    invalidateQueries(base);
    invalidateQueries('/api/v1/models');
    void refreshModels();
    void load(undefined, true);
  };
  useEffect(() => { void load(); return () => active.current?.abort(); }, [token]);
  const requestedModel = search.get('model')?.trim() ?? '';
  const requestedPublish = search.get('publish');
  useEffect(() => {
    if (!requestedModel || (requestedPublish !== 'text' && requestedPublish !== 'media')) return;
    setFilter(requestedModel);
    if (mode !== 'currency' || !currency || loading || error || editor) return;
    const existing = rows.find(row => row.model_alias === requestedModel && row.schedule.kind === requestedPublish) ?? null;
    if (!existing && cursor) return;
    setEditor({ kind: requestedPublish, previous: existing, initialModel: requestedModel });
    setEditorOpen(true);
    const next = new URLSearchParams(search);
    next.delete('publish');
    setSearch(next, { replace: true });
  }, [requestedModel, requestedPublish, mode, currency, loading, error, editor, rows, cursor, search, setSearch]);
  useEffect(() => {
    if (mode === 'currency' && (filter.trim() || supplyFilter !== 'all') && cursor && !loading && !error) void load(cursor);
  }, [filter, mode, supplyFilter, cursor, loading, error]);
  const hasSupplyData = rows.some(row => supplyStateOf(row.pricing_health) !== 'unknown');
  const activeSupplyCount = rows.filter(row => supplyStateOf(row.pricing_health) === 'active').length;
  const inactiveSupplyCount = rows.filter(row => {
    const state = supplyStateOf(row.pricing_health);
    return state === 'inactive' || state === 'unconfigured';
  }).length;
  const isRowBelowCost = (row: RetailPriceRecord & { pricing_health?: PricingHealth }) => {
    const state = supplyStateOf(row.pricing_health);
    if (state === 'inactive' || state === 'unconfigured') return false;
    return Boolean(row.pricing_health?.checks.some(check => check.status === 'below_cost'));
  };
  const belowCostCount = rows.filter(isRowBelowCost).length;
  const alignableBelowCost = rows
    .map(row => {
      const plan = buildAlignedTextScheduleFromHealth(row);
      return plan ? { row, ...plan } : null;
    })
    .filter(
      (item): item is { row: RetailPriceRecord & { pricing_health?: PricingHealth }; aligned: TextScheduleFloorResult; changes: AlignedDimensionChange[] } =>
        item !== null,
    );
  const currencyMismatchRows = findCurrencyMismatchTextRows(rows, currency);
  const mismatchCurrencies = [...new Set(currencyMismatchRows.map(row => row.currency))];
  const primaryMismatchCurrency = mismatchCurrencies[0] ?? '';
  const primaryMismatchRows = primaryMismatchCurrency
    ? currencyMismatchRows.filter(row => row.currency === primaryMismatchCurrency)
    : [];
  const sortedRows = hasSupplyData
    ? [...rows].sort((a, b) => {
        const rank = (row: RetailPriceRecord & { pricing_health?: PricingHealth }) => {
          if (isRowBelowCost(row)) return 0;
          const state = supplyStateOf(row.pricing_health);
          return state === 'active' ? 1 : state === 'unknown' ? 2 : state === 'inactive' ? 3 : 4;
        };
        return rank(a) - rank(b);
      })
    : rows;
  const visible = sortedRows.filter(row => {
    if (!row.model_alias.toLowerCase().includes(filter.trim().toLowerCase())) return false;
    if (supplyFilter === 'all' || !hasSupplyData) return true;
    if (supplyFilter === 'below_cost') return isRowBelowCost(row);
    const state = supplyStateOf(row.pricing_health);
    return supplyFilter === 'active' ? state === 'active' : state !== 'active';
  });
  const supplyFilterLabel =
    supplyFilter === 'active'
      ? uiF("Active supply ({0})", [cursor ? activeSupplyCount + "+" : activeSupplyCount])
      : supplyFilter === 'below_cost'
        ? uiF("Below purchase cost ({0})", [cursor ? belowCostCount + "+" : belowCostCount])
        : supplyFilter === 'inactive'
          ? uiF("No active supply ({0})", [cursor ? inactiveSupplyCount + "+" : inactiveSupplyCount])
          : uiF("All models ({0})", [cursor ? rows.length + "+" : rows.length]);
  const modelSearch = <div className="relative w-full min-w-0 sm:max-w-sm"><IconSearch size={15} className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-muted-foreground" aria-hidden="true" /><Input ref={priceSearch} type="search" className="pl-9" aria-label={uiT("Filter model prices")} placeholder={uiT("Filter by model name…")} value={filter} onChange={event => setFilter(event.target.value)} /></div>;
  const supplyFilterControl = hasSupplyData ? (
    <div className="flex flex-wrap items-center gap-2">
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            type="button"
            variant="outline"
            size="sm"
            aria-label={uiT("Filter by supply status", "按供应状态筛选")}
            className={supplyFilter === 'below_cost' ? 'border-destructive/50 text-destructive' : undefined}
          >
            <span>{supplyFilterLabel}</span>
            <IconChevronDown size={14} aria-hidden="true" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start">
          <DropdownMenuRadioGroup value={supplyFilter} onValueChange={value => setSupplyFilter(value as 'all' | 'active' | 'below_cost' | 'inactive')}>
            <DropdownMenuRadioItem value="all">{uiF("All models ({0})", [cursor ? rows.length + "+" : rows.length])}</DropdownMenuRadioItem>
            <DropdownMenuRadioItem value="active">{uiF("Active supply ({0})", [cursor ? activeSupplyCount + "+" : activeSupplyCount])}</DropdownMenuRadioItem>
            {belowCostCount > 0 && (
              <DropdownMenuRadioItem value="below_cost">{uiF("Below purchase cost ({0})", [cursor ? belowCostCount + "+" : belowCostCount])}</DropdownMenuRadioItem>
            )}
            <DropdownMenuRadioItem value="inactive">{uiF("No active supply ({0})", [cursor ? inactiveSupplyCount + "+" : inactiveSupplyCount])}</DropdownMenuRadioItem>
          </DropdownMenuRadioGroup>
        </DropdownMenuContent>
      </DropdownMenu>
      {!cursor && inactiveSupplyCount > 0 && (
        <span className="text-xs text-muted-foreground">
          {uiF("{0} active · {1} without active supply", [activeSupplyCount, inactiveSupplyCount])}
        </span>
      )}
    </div>
  ) : null;
  const [hasActiveSellingEntitlement, setHasActiveSellingEntitlement] = useState(false);
  const [hasPendingSellingProposal, setHasPendingSellingProposal] = useState(false);
  const handleSellingPolicyStateChange = useCallback(
    (next: { hasActiveEntitlement: boolean; hasProposals: boolean }) => {
      setHasActiveSellingEntitlement(next.hasActiveEntitlement);
      setHasPendingSellingProposal(next.hasProposals);
    },
    [],
  );
  const standardPriceModelSet = useMemo(
    () => new Set(rows.map(r => r.model_alias)),
    [rows],
  );
  const hideManualStandardPrompt =
    rows.length === 0 && (hasActiveSellingEntitlement || hasPendingSellingProposal);
  const showPrimaryPublishButton = rows.length === 0 && !hideManualStandardPrompt;
  const showFilterToolbar =
    rows.length > 0 &&
    (Boolean(filter.trim()) ||
      supplyFilter !== 'all' ||
      Boolean(cursor) ||
      rows.length > 2 ||
      belowCostCount > 0 ||
      inactiveSupplyCount > 0);
  const currencyHeaderActions = mode === 'currency' ? (
    <>
      <Button variant="ghost" size="icon-sm" disabled={loading} aria-label={uiT("Refresh prices")} title={uiT("Refresh prices")} onClick={reloadFresh}>
        <IconRefresh size={16} className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
      </Button>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button ref={legacyOpener} type="button" variant="outline" size="icon-sm" aria-label={uiT("More actions")} disabled={loading && !rows.length}>
            <IconDots size={16} aria-hidden="true" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          {!showPrimaryPublishButton && (
            <DropdownMenuItem disabled={!currency || (loading && !rows.length) || !!error || !!editor} onSelect={() => { dialogOpener.current = legacyOpener.current; setEditor({ kind: 'text', previous: null }); setEditorOpen(true); }}>{uiT("Publish text price")}</DropdownMenuItem>
          )}
          <DropdownMenuItem disabled={!currency || (loading && !rows.length) || !!error || !!editor} onSelect={() => { dialogOpener.current = legacyOpener.current; setEditor({ kind: 'media', previous: null }); setEditorOpen(true); }}>{uiT("Publish media price")}</DropdownMenuItem>
          <DropdownMenuItem onSelect={() => setLegacyOpen(true)}>{uiT("Existing media contracts")}</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      {showPrimaryPublishButton && (
        <Button ref={publishButton} size="sm" disabled={!currency || (loading && !rows.length) || !!error || !!editor} onClick={event => { dialogOpener.current = event.currentTarget; setEditor({ kind: 'text', previous: null }); setEditorOpen(true); }}>{uiT("Publish text price")}</Button>
      )}
    </>
  ) : undefined;
  return <div className="empty-region space-y-5">
    <Tabs value={mode} onValueChange={value => {
      const nextMode = value as BillingMode;
      setViewMode(nextMode);
      const next = new URLSearchParams(search);
      next.set('tab', nextMode);
      setSearch(next, { replace: true });
    }}>
      <PageHeader
        title={uiT("Standard pricing", "标准售价")}
        tabs={showModeTabs ? (
          <TabsList variant="line" aria-label={uiT("Pricing mode")}>
            <TabsTrigger value="currency">{uiT("Currency", "结算币种")}{billingMode === 'currency' && billingBadge}</TabsTrigger>
            <TabsTrigger value="credits">{uiT("Credits", "额度")}{billingMode === 'credits' && billingBadge}</TabsTrigger>
          </TabsList>
        ) : undefined}
        action={currencyHeaderActions}
      />
      {editor && !editorOpen && <Alert><AlertDescription className="flex flex-wrap items-center gap-2"><span>{uiT("A price publication is awaiting confirmation. Reopen it to check or retry before leaving this page.")}</span><Button type="button" variant="outline" onClick={event => { dialogOpener.current = event.currentTarget; setEditorOpen(true); }}>{uiT("Return to publication")}</Button></AlertDescription></Alert>}
      <TabsContent value="currency" className="space-y-4">
        <SellingPolicyProposalBanner
          token={token}
          standardPriceModels={standardPriceModelSet}
          onAuthorized={reloadFresh}
          onStateChange={handleSellingPolicyStateChange}
        />
        {!currency && <Alert><AlertDescription className="flex flex-wrap items-center gap-2"><span>{uiT("Configure the platform currency in Admin Settings before publishing currency prices. If it is already configured, refresh this page.")}</span><Button asChild variant="link" className="h-auto p-0"><Link to="/admin/settings">{uiT("Open Settings")}</Link></Button></AlertDescription></Alert>}
        {currency && primaryMismatchRows.length > 0 && (
          <Alert data-testid="pricing-currency-mismatch-alert">
            <IconAlertTriangle size={16} aria-hidden="true" />
            <AlertTitle>
              {primaryMismatchRows.length === 1
                ? uiF("1 model standard price is in {0} instead of {1}", [primaryMismatchCurrency, currency])
                : uiF("{0} model standard prices are in {1} instead of {2}", [cursor ? `${primaryMismatchRows.length}+` : primaryMismatchRows.length, primaryMismatchCurrency, currency])}
            </AlertTitle>
            <AlertDescription className="space-y-2.5">
              <p>
                {uiF(
                  "Customer accounts bill in {0}. Models whose standard price is only published in {1} cannot be invoked until a {0} standard price is published.",
                  [currency, primaryMismatchCurrency],
                )}
              </p>
              <div className="flex flex-wrap gap-2">
                <Button
                  type="button"
                  size="sm"
                  disabled={loading || Boolean(editor)}
                  onClick={event => {
                    dialogOpener.current = event.currentTarget;
                    setConvertDialogOpen(true);
                  }}
                >
                  {uiF("Convert {0} price(s) to {1}", [primaryMismatchRows.length, currency])}
                </Button>
              </div>
            </AlertDescription>
          </Alert>
        )}
        {belowCostCount > 0 && (
          <Alert variant="destructive" data-testid="pricing-below-cost-alert">
            <IconAlertTriangle size={16} aria-hidden="true" />
            <AlertTitle>
              {belowCostCount === 1
                ? uiT("1 model standard price is below active Provider purchase cost", "有 1 个模型的标准售价低于当前供应商采购成本")
                : uiF("{0} model standard prices are below active Provider purchase cost", [cursor ? `${belowCostCount}+` : belowCostCount])}
            </AlertTitle>
            <AlertDescription className="space-y-2.5">
              <p>
                {uiT(
                  "This usually occurs when a Provider purchase quote increased, or when an optional dimension (such as Cache read, Cache write, or a context tier) fell below the supplier's effective quote. Align them in one click so every dimension is at least the highest active purchase cost.",
                  "通常是因为供应商采购报价上调，或缓存读取/缓存写入/上下文分档等维度低于当前供应商生效采购价。可一键将低于采购价的维度全部上调至不低于最高生效采购成本（不影响历史订单）。",
                )}
              </p>
              <div className="flex flex-wrap gap-2">
                {alignableBelowCost.length > 0 && (
                  <Button
                    type="button"
                    size="sm"
                    variant="default"
                    disabled={loading || Boolean(editor)}
                    onClick={event => {
                      dialogOpener.current = event.currentTarget;
                      setAlignDialogOpen(true);
                    }}
                  >
                    {uiF("Align {0} below-cost price(s)", [alignableBelowCost.length])}
                  </Button>
                )}
                {supplyFilter === 'below_cost' ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    className="bg-background/90 text-foreground hover:bg-background"
                    onClick={() => setSupplyFilter('all')}
                  >
                    {uiT("Show all models", "查看全部模型")}
                  </Button>
                ) : (
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    className="bg-background/90 text-foreground hover:bg-background"
                    onClick={() => setSupplyFilter('below_cost')}
                  >
                    {uiT("Show below-cost only", "仅看低于采购价")}
                  </Button>
                )}
              </div>
            </AlertDescription>
          </Alert>
        )}
        {showFilterToolbar && (
          <div className="flex flex-wrap items-center justify-between gap-3">
            {modelSearch}
            {supplyFilterControl}
          </div>
        )}
        {notice && <p role="status">{uiT(notice)}</p>}
        {error && <Alert variant="destructive"><AlertDescription>{uiT(error)} <Button variant="outline" disabled={loading} onClick={() => void load(failed, true)}>{uiT("Retry prices")}</Button></AlertDescription></Alert>}
        {loading && !rows.length && <TableSkeleton columns={4} rows={5} label={uiT("Loading standard prices…")} />}
        {!!visible.length && (
          <Table className="standard-price-directory block w-full" aria-label={uiT("Platform standard selling prices")}>
            <TableHeader className="sr-only">
              <TableRow>
                <TableHead>{uiT('Model')}</TableHead>
                <TableHead>{uiT('Standard price')}</TableHead>
                <TableHead className="text-right">{uiT('Actions')}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody className="block space-y-4">
              {visible.map(row => {
                const supply = supplyStateOf(row.pricing_health);
                const namedProviders = (row.pricing_health?.active_providers ?? []).filter(
                  name => !looksLikeRawEndpointHost(name),
                );
                const unsupplied = supply === 'inactive' || supply === 'unconfigured';
                const below = unsupplied ? undefined : row.pricing_health?.checks.find(check => check.status === 'below_cost');
                const loss = below?.rates?.find(rate => below.dimensions.some(item => item.dimension === rate.dimension && item.minimum_input_tokens === rate.minimum_input_tokens));
                const showSupplyBadge =
                  unsupplied ||
                  (supply === 'active' && (inactiveSupplyCount > 0 || belowCostCount > 0) && namedProviders.length > 0);
                const unitLabel =
                  row.schedule.kind === 'text'
                    ? uiT('Per million tokens', '每百万 Token')
                    : row.schedule.meter === 'video_tokens'
                      ? uiT('Video tokens')
                      : row.schedule.meter === 'seconds'
                        ? uiT('Seconds')
                        : row.schedule.meter;
                const statusLine = unsupplied
                  ? unitLabel
                  : uiF('Active · {0}', [unitLabel]);
                const textSchedule = row.schedule.kind === 'text' ? row.schedule : null;
                const extraRateRows: Array<{ label: string; value: string }> = [];
                if (textSchedule) {
                  if (textSchedule.cached_prompt_rate != null) {
                    extraRateRows.push({
                      label: uiT('Cache read', '缓存读取'),
                      value: formatStatementMoney(textSchedule.cached_prompt_rate, row.currency),
                    });
                  }
                  if (textSchedule.cache_write_prompt_rate != null) {
                    extraRateRows.push({
                      label: uiT('Cache write', '缓存写入'),
                      value: formatStatementMoney(textSchedule.cache_write_prompt_rate, row.currency),
                    });
                  }
                  if (textSchedule.reasoning_completion_rate != null) {
                    extraRateRows.push({
                      label: uiT('Reasoning', '推理输出'),
                      value: formatStatementMoney(textSchedule.reasoning_completion_rate, row.currency),
                    });
                  }
                  if (textSchedule.request_fee_nanos !== '0') {
                    extraRateRows.push({
                      label: uiT('Request fee', '单次请求费'),
                      value: formatStatementMoney(textSchedule.request_fee_nanos, row.currency),
                    });
                  }
                  if (textSchedule.minimum_charge_nanos !== '0') {
                    extraRateRows.push({
                      label: uiT('Minimum charge', '最低消费'),
                      value: formatStatementMoney(textSchedule.minimum_charge_nanos, row.currency),
                    });
                  }
                }
                const latestCharge = row.latest_charge ?? null;

                return (
                  <TableRow
                    key={row.price_id}
                    className={`block rounded-2xl border border-border/70 bg-card p-5 transition-colors hover:bg-card${unsupplied ? ' opacity-75 hover:opacity-100' : ''}`}
                  >
                    <TableCell className="block p-0 whitespace-normal">
                      <div className="space-y-4">
                        <div className="space-y-1.5">
                          <p className="inline-flex items-center gap-2.5 text-[15px] font-semibold text-foreground break-words">
                            <ProviderLogo provider={modelIdentity({ id: row.model_alias })} size="small" />
                            <span>{row.model_alias}</span>
                          </p>
                          <div className="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
                            <span>{statusLine}</span>
                            {currency && row.currency !== currency && (
                              <Badge variant="outline" className="h-5 px-1.5 text-[11px] font-normal text-amber-700 dark:text-amber-400">
                                {uiF("Not in {0}", [currency])}
                              </Badge>
                            )}
                            {showSupplyBadge && supply === 'active' && (
                              <Badge variant="secondary" className="h-5 px-1.5 text-[11px] font-normal">
                                {uiF("Active supply · {0}", [namedProviders.join(', ')])}
                              </Badge>
                            )}
                            {supply === 'inactive' && (
                              <Badge variant="outline" className="h-5 px-1.5 text-[11px] font-normal text-muted-foreground">
                                {uiT("Supply inactive", "供应已停用")}
                              </Badge>
                            )}
                            {supply === 'unconfigured' && (
                              <Badge variant="outline" className="h-5 px-1.5 text-[11px] font-normal text-muted-foreground">
                                {uiT("No active supply", "无可用供应")}
                              </Badge>
                            )}
                            {below && (
                              <Badge variant="destructive" className="h-5 px-1.5 text-[11px] font-normal">
                                {uiT("Below purchase cost", "低于采购成本")}
                              </Badge>
                            )}
                          </div>
                        </div>

                        {textSchedule ? (
                          <div className="divide-y divide-border/60 text-sm">
                            <div className="flex items-center justify-between gap-4 py-2.5 first:pt-0">
                              <span className="text-muted-foreground">{uiT('Input', '输入')}</span>
                              <span className="font-semibold text-foreground tabular-nums">
                                {formatStatementMoney(textSchedule.prompt_rate, row.currency)}
                              </span>
                            </div>
                            <div className="flex items-center justify-between gap-4 py-2.5 last:pb-0">
                              <span className="text-muted-foreground">{uiT('Output', '输出')}</span>
                              <span className="font-semibold text-foreground tabular-nums">
                                {formatStatementMoney(textSchedule.completion_rate, row.currency)}
                              </span>
                            </div>
                            {extraRateRows.map(extra => (
                              <div key={extra.label} className="flex items-center justify-between gap-4 py-2.5 last:pb-0">
                                <span className="text-muted-foreground">{extra.label}</span>
                                <span className="font-semibold text-foreground tabular-nums">{extra.value}</span>
                              </div>
                            ))}
                            {textSchedule.context_tiers.length > 0 && (
                              <div className="pt-2.5">
                                <SellingSchedule schedule={textSchedule} currency={row.currency} compact />
                              </div>
                            )}
                          </div>
                        ) : (
                          <div className="text-sm tabular-nums">
                            <SellingSchedule schedule={row.schedule} currency={row.currency} compact />
                          </div>
                        )}

                        {below && (
                          <div className="space-y-1 text-xs text-destructive">
                            {loss && (
                              <p>
                                {uiT(loss.dimension)} · {below.provider} · {uiT("Standard selling price", "标准售价")} {money(loss.selling, row.currency)} · {uiT("Purchase price", "采购价")} {money(loss.purchase, row.currency)} / {uiT("million tokens", "百万 Token")}
                                {loss.minimum_input_tokens !== '0' && ' · ≥ ' + BigInt(loss.minimum_input_tokens).toLocaleString() + ' ' + uiT("Tokens")}
                              </p>
                            )}
                            {below.media_rates && (
                              <p>
                                {below.provider} · {uiT("Purchase price", "采购价")} {mediaPrice(below.media_rates.purchase, row.currency, uiT(below.media_rates.meter))} · {uiT("Standard selling price", "标准售价")} {mediaPrice(below.media_rates.selling, row.currency, uiT(below.media_rates.meter))}
                              </p>
                            )}
                          </div>
                        )}

                        <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
                          <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            disabled={loading || !!error || !!editor}
                            onClick={event => {
                              dialogOpener.current = event.currentTarget;
                              setEditor({ kind: row.schedule.kind, previous: row });
                              setEditorOpen(true);
                            }}
                          >
                            {uiT('Adjust price', '调整价格')}
                          </Button>
                          {latestCharge && (
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              disabled={loading || !!error}
                              onClick={event => {
                                dialogOpener.current = event.currentTarget;
                                setLatestChargeRow(row);
                              }}
                            >
                              {uiT('Latest charge', '最近扣款')}
                            </Button>
                          )}
                          <DropdownMenu>
                            <DropdownMenuTrigger asChild>
                              <Button
                                onPointerDownCapture={event => { dialogOpener.current = event.currentTarget; }}
                                onFocus={event => { dialogOpener.current = event.currentTarget; }}
                                variant="ghost"
                                size="icon-sm"
                                aria-label={uiT("More actions")}
                                disabled={loading || !!error}
                              >
                                <IconDots size={16} aria-hidden="true" />
                              </Button>
                            </DropdownMenuTrigger>
                            <DropdownMenuContent align="end">
                              <DropdownMenuItem onSelect={() => setSelected(row)}>
                                {uiT("Compare prices & history", "对比成本与调价记录")}
                              </DropdownMenuItem>
                              <DropdownMenuItem onSelect={() => setManaged(row)}>
                                {uiT("Promotions")}
                              </DropdownMenuItem>
                              <DropdownMenuItem asChild>
                                <Link to={`/admin/reports?${new URLSearchParams({ tab: 'unit-economics', model: row.model_alias, currency: row.currency, days: '7' })}`}>
                                  {uiT("View realized margin", "查看实际毛利")}
                                </Link>
                              </DropdownMenuItem>
                            </DropdownMenuContent>
                          </DropdownMenu>
                        </div>
                      </div>
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        )}
        {!loading && !error && !cursor && !visible.length && !hideManualStandardPrompt && <Empty className="min-h-48">
          <EmptyHeader><EmptyMedia variant="icon"><IconCurrencyDollar size={20} aria-hidden="true" /></EmptyMedia><EmptyTitle>{rows.length ? uiT("No matching prices") : uiT("No standard prices yet")}</EmptyTitle></EmptyHeader>
          {(filter.trim() || supplyFilter !== 'all') && <EmptyContent><Button variant="outline" onClick={() => {
            setFilter('');
            setSupplyFilter('all');
            priceSearch.current?.focus();
          }}>{uiT("Clear filters")}</Button></EmptyContent>}
        </Empty>}
        {cursor && <Button variant="outline" disabled={loading} onClick={() => void load(cursor)}>{uiT("More prices")}</Button>}
      </TabsContent>
      <TabsContent value="credits" className="space-y-4"><BrandedUnitTariffsSection token={token} filter={filter} searchControl={modelSearch} /></TabsContent>
    </Tabs>
    {legacyOpen && <LegacyMediaContracts token={token} returnFocus={legacyOpener} onClose={() => setLegacyOpen(false)}/>}
    {editor?.kind === 'text' && <TextStandardEditor token={token} previous={editor.previous} initialModel={editor.initialModel} open={editorOpen} onCloseAutoFocus={restorePricingFocus} onClose={closeEditor} onBaselineRefreshed={reloadFresh} onSaved={() => { setEditor(null); setNotice(uiT("Text standard price published.")); reloadFresh(); }} />}
    {editor?.kind === 'media' && <MediaStandardEditor token={token} previous={editor.previous} initialModel={editor.initialModel} open={editorOpen} onCloseAutoFocus={restorePricingFocus} onClose={closeEditor} onBaselineRefreshed={reloadFresh} onSaved={() => { setEditor(null); setNotice(uiT("Media standard price published.")); reloadFresh(); }} />}
    {managed && <PromotionsManager token={token} price={managed} onClose={() => { setManaged(null); reloadFresh(); }} onPublish={baseline => { setManaged(null); setPromotion(baseline); }} />}
    {promotion && <PromotionEditor token={token} baseline={promotion} onClose={() => { setPromotion(null); reloadFresh(); }} onSaved={() => { setPromotion(null); setNotice('Finite promotion published. Existing request prices are unchanged.'); reloadFresh(); }} />}
    {selected && <History key={selected.price_id} token={token} price={selected} onCloseAutoFocus={restorePricingFocus} onClose={() => setSelected(null)} />}
    {latestChargeRow?.latest_charge && (
      <LatestChargeDialog
        charge={latestChargeRow.latest_charge}
        onCloseAutoFocus={restorePricingFocus}
        onClose={() => setLatestChargeRow(null)}
      />
    )}
    {alignDialogOpen && (
      <AlignBelowCostDialog
        token={token}
        items={alignableBelowCost}
        onCloseAutoFocus={restorePricingFocus}
        onClose={() => setAlignDialogOpen(false)}
        onAligned={count => {
          setAlignDialogOpen(false);
          setNotice(uiF("Aligned {0} standard price(s) to at least active purchase cost.", [count]));
          reloadFresh();
        }}
      />
    )}
    {convertDialogOpen && currency && primaryMismatchRows.length > 0 && (
      <ConvertCurrencyPricesDialog
        token={token}
        sourceCurrency={primaryMismatchCurrency}
        targetCurrency={currency}
        items={primaryMismatchRows}
        onCloseAutoFocus={restorePricingFocus}
        onClose={() => setConvertDialogOpen(false)}
        onConverted={count => {
          setConvertDialogOpen(false);
          setNotice(uiF("Published {0} converted {1} standard price(s).", [count, currency]));
          reloadFresh();
        }}
      />
    )}
  </div>;
}

function ConvertCurrencyPricesDialog({
  token,
  sourceCurrency,
  targetCurrency,
  items,
  onClose,
  onCloseAutoFocus,
  onConverted,
}: {
  token: string;
  sourceCurrency: string;
  targetCurrency: string;
  items: RetailPriceRowWithHealth[];
  onClose: () => void;
  onCloseAutoFocus: (event: Event) => void;
  onConverted: (count: number) => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const [rateDraft, setRateDraft] = useState(() =>
    defaultSuggestedExchangeRate(sourceCurrency, targetCurrency),
  );
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState('');
  const [error, setError] = useState('');

  const parsedRate = parseExchangeRate(rateDraft);
  const previews = parsedRate
    ? items
        .map(row => {
          const converted = scaleTextScheduleByRate(row, parsedRate);
          return converted ? { row, converted } : null;
        })
        .filter((item): item is { row: RetailPriceRowWithHealth; converted: NonNullable<ReturnType<typeof scaleTextScheduleByRate>> } => item !== null)
    : [];

  async function publishAll() {
    if (busy || !parsedRate || !previews.length) return;
    setBusy(true);
    setError('');
    let publishedCount = 0;
    const failures: string[] = [];
    for (let index = 0; index < previews.length; index += 1) {
      const { row, converted } = previews[index];
      setProgress(uiF("Publishing {0}/{1}: {2}…", [index + 1, previews.length, row.model_alias]));
      try {
        await request(token, base, 'POST', {
          model_alias: row.model_alias,
          currency: targetCurrency,
          schedule: converted,
          expected_version: '0',
          idempotency_key: crypto.randomUUID(),
          reason: `Converted ${sourceCurrency} standard price to ${targetCurrency} at FX rate ${parsedRate.normalized}`,
        });
        publishedCount += 1;
      } catch (failure) {
        failures.push(`${row.model_alias}: ${failure instanceof Error ? failure.message : 'failed'}`);
      }
    }
    setBusy(false);
    setProgress('');
    if (failures.length > 0) {
      setError(failures.slice(0, 3).join('; '));
      if (publishedCount > 0) onConverted(publishedCount);
      return;
    }
    onConverted(publishedCount);
  }

  return (
    <Dialog open onOpenChange={next => { if (!next && !busy) onClose(); }}>
      <DialogContent
        onCloseAutoFocus={onCloseAutoFocus}
        className="w-[calc(100vw-2rem)] sm:max-w-2xl"
      >
        <DialogHeader>
          <DialogTitle>
            {uiF("Convert {0} standard prices to {1}", [sourceCurrency, targetCurrency])}
          </DialogTitle>
          <DialogDescription>
            {uiF(
              "Publishes new {0} standard selling prices by multiplying every {1} rate dimension (input, output, cache, reasoning, and context tiers) by your exchange rate. Historical {1} records remain preserved.",
              [targetCurrency, sourceCurrency],
            )}
          </DialogDescription>
        </DialogHeader>

        <div className="grid gap-2">
          <Label htmlFor="fx-convert-rate">
            {uiF("Exchange rate (1 {0} = ? {1})", [sourceCurrency, targetCurrency])}
          </Label>
          <Input
            id="fx-convert-rate"
            inputMode="decimal"
            value={rateDraft}
            disabled={busy}
            placeholder={uiT("e.g. 7.0", "例如 7.0")}
            onChange={event => setRateDraft(event.target.value)}
          />
          {!parsedRate && rateDraft.trim().length > 0 && (
            <p role="alert" className="text-xs text-destructive">
              {uiT("Enter a positive exchange rate with up to 6 decimal places.", "请输入正数汇率（最多 6 位小数）。")}
            </p>
          )}
        </div>

        {parsedRate && previews.length > 0 && (
          <div className="max-h-[45dvh] overflow-y-auto rounded-md border">
            <Table aria-label={uiT("Converted standard price preview", "换算标准售价预览")}>
              <TableHeader>
                <TableRow>
                  <TableHead>{uiT("Model")}</TableHead>
                  <TableHead>{sourceCurrency}</TableHead>
                  <TableHead>{targetCurrency}</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {previews.map(({ row, converted }) => (
                  <TableRow key={row.price_id}>
                    <TableCell className="align-top font-medium whitespace-normal break-words">
                      {row.model_alias}
                    </TableCell>
                    <TableCell className="whitespace-nowrap text-xs text-muted-foreground tabular-nums">
                      {row.schedule.kind === 'text'
                        ? `${money(row.schedule.prompt_rate, sourceCurrency)} / ${money(row.schedule.completion_rate, sourceCurrency)}`
                        : '—'}
                    </TableCell>
                    <TableCell className="whitespace-nowrap text-xs font-medium tabular-nums">
                      {money(converted.prompt_rate, targetCurrency)} / {money(converted.completion_rate, targetCurrency)}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </div>
        )}

        {progress && <p role="status" className="text-xs text-muted-foreground">{progress}</p>}
        {error && (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}

        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
            {uiT("Cancel")}
          </Button>
          <Button type="button" disabled={busy || !parsedRate || !previews.length} onClick={() => void publishAll()}>
            {busy
              ? uiT("Publishing…", "正在发布…")
              : uiF("Publish {0} {1} price(s)", [previews.length, targetCurrency])}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function AlignBelowCostDialog({
  token,
  items,
  onClose,
  onCloseAutoFocus,
  onAligned,
}: {
  token: string;
  items: Array<{
    row: RetailPriceRecord & { pricing_health?: PricingHealth };
    aligned: TextScheduleFloorResult;
    changes: AlignedDimensionChange[];
  }>;
  onClose: () => void;
  onCloseAutoFocus: (event: Event) => void;
  onAligned: (count: number) => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState('');
  const [error, setError] = useState('');

  async function applyAll() {
    if (busy || !items.length) return;
    setBusy(true);
    setError('');
    let alignedCount = 0;
    const failures: string[] = [];
    for (let index = 0; index < items.length; index += 1) {
      const { row, aligned } = items[index];
      if (row.schedule.kind !== 'text') continue;
      setProgress(uiF("Aligning {0}/{1}: {2}…", [index + 1, items.length, row.model_alias]));
      try {
        await request(token, base, 'POST', {
          model_alias: row.model_alias,
          currency: row.currency,
          schedule: {
            kind: 'text',
            prompt_rate: aligned.prompt_rate,
            completion_rate: aligned.completion_rate,
            cached_prompt_rate: aligned.cached_prompt_rate,
            cache_write_prompt_rate: aligned.cache_write_prompt_rate,
            reasoning_completion_rate: aligned.reasoning_completion_rate,
            request_fee_nanos: row.schedule.request_fee_nanos,
            minimum_charge_nanos: row.schedule.minimum_charge_nanos,
            context_tiers: aligned.context_tiers,
          },
          expected_version: row.version,
          idempotency_key: crypto.randomUUID(),
          reason: 'Aligned below-cost standard price to active Provider purchase cost',
        });
        alignedCount += 1;
      } catch (failure) {
        failures.push(`${row.model_alias}: ${failure instanceof Error ? failure.message : 'failed'}`);
      }
    }
    setBusy(false);
    setProgress('');
    if (failures.length > 0) {
      setError(failures.slice(0, 3).join('; '));
      if (alignedCount > 0) onAligned(alignedCount);
      return;
    }
    onAligned(alignedCount);
  }

  return (
    <Dialog open onOpenChange={next => { if (!next && !busy) onClose(); }}>
      <DialogContent
        onCloseAutoFocus={onCloseAutoFocus}
        className="w-[calc(100vw-2rem)] sm:max-w-2xl"
      >
        <DialogHeader>
          <DialogTitle>{uiT("Align below-cost standard prices", "一键对齐低于采购成本的标准售价")}</DialogTitle>
          <DialogDescription>
            {uiT(
              "Raises every below-cost selling dimension to match the highest active Provider purchase quote across all tiers. Existing non-below-cost rates and historical request billing are unchanged.",
              "仅将低于采购价的维度（含输入、输出、缓存与上下文分档）上调至不低于当前最高生效采购价；其余售价与历史请求账单保持不变。",
            )}
          </DialogDescription>
        </DialogHeader>

        <div className="max-h-[50dvh] overflow-y-auto rounded-md border">
          <Table aria-label={uiT("Below-cost prices to align", "待对齐的低价模型")}>
            <TableHeader>
              <TableRow>
                <TableHead>{uiT("Model")}</TableHead>
                <TableHead>{uiT("Adjustments", "调整项")}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {items.map(({ row, changes }) => (
                <TableRow key={row.price_id}>
                  <TableCell className="align-top font-medium whitespace-normal break-words">
                    {row.model_alias}
                  </TableCell>
                  <TableCell className="space-y-1 whitespace-normal text-xs tabular-nums">
                    {changes.map(change => (
                      <div key={`${change.dimension}:${change.minimum_input_tokens}`}>
                        <span className="font-medium text-foreground">{uiT(change.dimension)}</span>
                        {change.minimum_input_tokens !== '0' && (
                          <span className="text-muted-foreground"> (≥ {BigInt(change.minimum_input_tokens).toLocaleString()})</span>
                        )}
                        {': '}
                        <span className="text-destructive line-through">{money(change.current, row.currency)}</span>
                        {' → '}
                        <span className="font-medium text-foreground">{money(change.target, row.currency)}</span>
                      </div>
                    ))}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>

        {progress && <p role="status" className="text-xs text-muted-foreground">{progress}</p>}
        {error && (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}

        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
            {uiT("Cancel")}
          </Button>
          <Button type="button" disabled={busy || !items.length} onClick={() => void applyAll()}>
            {busy ? uiT("Aligning…", "正在对齐…") : uiF("Align {0} price(s)", [items.length])}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
function History({ token, price, onClose, onCloseAutoFocus }: { token: string; price: RetailPriceRecord; onClose: () => void; onCloseAutoFocus: (event: Event) => void }) {
  const { t: uiT } = useUILocale();
  const [history, setHistory] = useState<RetailPriceHistory | null>(null), [loading, setLoading] = useState(true), [error, setError] = useState(''), [failed, setFailed] = useState<string>();
  const active = useRef<AbortController | null>(null);
  async function load(before?: string) {
    active.current?.abort(); const controller = new AbortController(); active.current = controller; setLoading(true); setError(''); setFailed(undefined);
    try {
      const value = await request<RetailPriceHistory>(token, base + '/' + encodeURIComponent(price.price_id) + '/history?limit=50' + (before ? '&before=' + encodeURIComponent(before) : ''), 'GET', undefined, controller.signal);
      if (controller.signal.aborted) return;
      if (!Array.isArray(value.data) || value.next_before === before) throw new Error('History did not advance. Refresh history.');
      setHistory(current => before && current ? { ...value, data: [...current.data, ...value.data.filter(row => !current.data.some(saved => saved.revision === row.revision))] } : value);
    } catch (failure) { if (!controller.signal.aborted) { setFailed(before); setError(failure instanceof Error ? failure.message : 'Price history unavailable.'); } }
    finally { if (!controller.signal.aborted) setLoading(false); }
  }
  useEffect(() => () => active.current?.abort(), [token, price.price_id]);
  return (
    <Sheet open onOpenChange={open => { if (!open) onClose(); }}>
      <SheetContent onCloseAutoFocus={onCloseAutoFocus} className="w-full gap-5 overflow-y-auto p-5 sm:max-w-2xl">
        <SheetHeader className="p-0 pr-8">
          <SheetTitle>{uiT("Compare prices", "核对价格")}</SheetTitle>
          <SheetDescription>{price.model_alias} · {price.currency} · {uiT("Published")} {date(price.published_at)}</SheetDescription>
        </SheetHeader>
        {price.schedule.kind === 'text' && price.schedule.prompt_rate === '0' && price.schedule.completion_rate === '0' && <p>{uiT("Base input and output are free", "基础输入与输出免费")}</p>}
        {(!price.pricing_health?.checks.some(check => check.rates?.length || check.media_rates) || ['inactive', 'unconfigured'].includes(supplyStateOf(price.pricing_health))) && <section className="space-y-2">
          <h3 className="font-medium">{uiT('Standard price', '标准售价')}</h3>
          <SellingSchedule schedule={price.schedule} currency={price.currency} />
        </section>}
        <PriceComparison sellingLabel={uiT("Standard selling price", "标准售价")} modelAlias={price.model_alias} health={price.pricing_health} currency={price.currency} />
        <Button asChild variant="outline" className="self-start"><Link to={`/admin/reports?tab=unit-economics&model=${encodeURIComponent(price.model_alias)}`}>
          {uiT("View realized margin", "查看实际毛利")}
        </Link></Button>
        <details onToggle={event => { if (event.currentTarget.open && !history && !active.current) void load(); }}>
          <summary className="cursor-pointer font-medium">{uiT("Price history", "调价记录")}</summary>
          <div className="mt-3 space-y-3">
        {loading && !history && <ListRowsSkeleton rows={3} label={uiT("Loading price history…")} />}
        {error && (
          <Alert variant="destructive">
            <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
              <span>{uiT(error)}</span>
              <Button type="button" variant="outline" size="sm" disabled={loading} onClick={() => void load(failed)}>
                {uiT("Retry history")}
              </Button>
            </AlertDescription>
          </Alert>
        )}

        {history && (
          <div className="divide-y divide-border/70">
            {history.data.map((row, index) => {
              const rowIsFreeText =
                row.standard_schedule?.kind === 'text' &&
                row.standard_schedule.prompt_rate === '0' &&
                row.standard_schedule.completion_rate === '0';
              return (
                <section key={row.revision} className="space-y-3 py-4 first:pt-1 last:pb-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge variant="outline">
                      {row.action === 'standard_published'
                        ? uiT("Standard published")
                        : row.action === 'promotion_published'
                          ? uiT("Promotion published")
                          : uiT("Promotion retired")}
                    </Badge>
                    {rowIsFreeText && (
                      <Badge variant="destructive" className="font-normal">
                        {uiT("Free ($0.00)", "免费（$0.00）")}
                      </Badge>
                    )}
                    <span className="text-xs text-muted-foreground tabular-nums">{date(row.created_at)}</span>
                  </div>
                  {row.reason && (
                    <p className="text-sm text-muted-foreground break-words">
                      <span className="font-medium text-foreground">{uiT("Publication note:", "发布备注：")}</span>{" "}
                      {row.reason}
                    </p>
                  )}
                  {row.standard_schedule && <ScheduleRevision schedule={row.standard_schedule} prior={history.data.slice(index + 1).find(older => older.standard_schedule)?.standard_schedule} currency={price.currency} />}
                  {row.promotion && (
                    <>
                      <p className="text-sm">
                        {row.promotion.scope === 'global'
                          ? uiT("All customers")
                          : row.promotion.customer_name || uiT("Customer name unavailable")}
                      </p>
                      <p className="text-sm text-muted-foreground">
                        {uiT("Published period:")}{" "}{seconds(row.promotion.effective_from)} – {seconds(row.promotion.effective_until)}
                      </p>
                      <SellingSchedule schedule={row.promotion.schedule} currency={price.currency} />
                    </>
                  )}
                  {row.retirement && (
                    <p className="text-sm text-muted-foreground">
                      {uiT("Eligibility cutoff:")}{" "}{seconds(row.retirement.effective_until)}
                    </p>
                  )}
                </section>
              );
            })}
          </div>
        )}

        <SheetFooter className="p-0">
          <div>
            {history?.next_before && (
              <Button type="button" variant="outline" size="sm" disabled={loading} onClick={() => void load(history.next_before!)}>
                {uiT("Older events")}
              </Button>
            )}
          </div>

        </SheetFooter>
          </div>
        </details>
      </SheetContent>
    </Sheet>
  );
}

/**
 * Y1 (.150, 224): Single-level dialog displaying the most recent actual settled debit
 * under a standard price, derived strictly from the immutable billed rate snapshot
 * (`customer_tariff_revisions`), never reconstructed using today's current schedule.
 */
function LatestChargeDialog({
  charge,
  onClose,
  onCloseAutoFocus,
}: {
  charge: RetailLatestCharge;
  onClose: () => void;
  onCloseAutoFocus: (event: Event) => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const formatLineLabel = (line: RetailLatestCharge['breakdown']['lines'][number]): string => {
    const tokensText = line.tokens ? BigInt(line.tokens).toLocaleString(locale) : '';
    switch (line.kind) {
      case 'input':
        return tokensText ? uiF('Input {0} tokens', [tokensText]) : uiT('Input', '输入');
      case 'cached_input':
        return tokensText ? uiF('Cache read {0} tokens', [tokensText]) : uiT('Cache read', '缓存读取');
      case 'cache_write_input':
        return tokensText ? uiF('Cache write {0} tokens', [tokensText]) : uiT('Cache write', '缓存写入');
      case 'output':
        return tokensText ? uiF('Output {0} tokens', [tokensText]) : uiT('Output', '输出');
      case 'reasoning_output':
        return tokensText ? uiF('Reasoning {0} tokens', [tokensText]) : uiT('Reasoning', '推理输出');
      case 'request_fee':
        return uiT('Request fee', '单次请求费');
      case 'minimum_adjustment':
        return uiT('Minimum charge adjustment', '最低消费补足');
      default:
        return uiT('Adjustment', '结算调整');
    }
  };

  return (
    <Dialog open onOpenChange={next => { if (!next) onClose(); }}>
      <DialogContent
        className="w-[calc(100vw-2rem)] sm:max-w-md"
        onCloseAutoFocus={onCloseAutoFocus}
      >
        <DialogHeader>
          <DialogTitle>{uiT('Most recent charge', '最近一次扣款')}</DialogTitle>
          <DialogDescription className="sr-only">
            {`${charge.model_alias} · ${formatStatementMoney(charge.amount_nanos, charge.currency)}`}
          </DialogDescription>
        </DialogHeader>

        <dl className="divide-y divide-border/70 text-sm">
          <div className="flex items-center justify-between gap-4 py-3 first:pt-1">
            <dt className="text-muted-foreground">{uiT('Model', '模型')}</dt>
            <dd className="text-right font-semibold text-foreground break-words">
              {charge.model_alias}
            </dd>
          </div>
          <div className="flex items-center justify-between gap-4 py-3">
            <dt className="text-muted-foreground">{uiT('Workspace', '工作空间')}</dt>
            <dd className="text-right font-semibold text-foreground break-words">
              {charge.workspace_name}
            </dd>
          </div>
          <div className="flex items-center justify-between gap-4 py-3">
            <dt className="text-muted-foreground">{uiT('Time', '时间')}</dt>
            <dd className="text-right font-medium text-foreground tabular-nums">
              {formatChargeTimestamp(charge.billed_at, locale)}
            </dd>
          </div>
          {charge.breakdown.lines.map((line, idx) => (
            <div key={`${line.kind}:${idx}`} className="flex items-center justify-between gap-4 py-3">
              <dt className="text-muted-foreground">{formatLineLabel(line)}</dt>
              <dd className="text-right font-semibold text-foreground tabular-nums">
                {formatStatementMoney(line.amount_nanos, charge.currency)}
              </dd>
            </div>
          ))}
          <div className="flex items-center justify-between gap-4 py-3 last:pb-1">
            <dt className="text-muted-foreground">{uiT('Actual debit', '实际扣款')}</dt>
            <dd className="text-right font-semibold text-foreground tabular-nums">
              {formatStatementMoney(charge.amount_nanos, charge.currency)}
            </dd>
          </div>
        </dl>

        {!charge.matches_current_revision && (
          <p className="text-xs leading-relaxed text-muted-foreground">
            {uiT(
              'Settled using the rate active at call time, not recalculated with today’s price.',
              '此笔按调用当时生效的价格版本结算，未按当前售价重算。',
            )}
          </p>
        )}

        <DialogFooter>
          <Button type="button" onClick={onClose} className="w-full sm:w-auto">
            {uiT('Close', '关闭')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
