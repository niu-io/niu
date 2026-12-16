import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { Empty, EmptyContent, EmptyHeader, EmptyMedia, EmptyTitle, EmptyDescription } from '@/components/ui/empty';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useEffect, useMemo, useRef, useState, type MouseEvent } from 'react';
import { Link, useLocation, useNavigate, useSearchParams } from 'react-router';
import { IconAlertTriangle, IconBuilding, IconChevronDown, IconDots, IconPlus, IconRefresh, IconSearch } from '@tabler/icons-react';
import { usePlatformCurrency } from '@/shell/platform-currency';
import PageHeader from '@/components/PageHeader';
import { TableSkeleton } from '@/components/PageSkeletons';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { RegistrationRequestsQueue } from '@/features/platform-settings/registration-review';
import { cachedGet, markCachedStale, peekCachedGet, request } from '@/features/providers/api';
import { invalidateQueries } from '@/lib/query-cache';
import { formatBalanceMoney, formatRateMoney } from '@/lib/money';
import { NiuAdminClient, type CompanyMetadata, type CustomerBalance, type PlatformCustomerReadinessSummary, type PlatformRegistrationQueuePage } from '@niu-io/sdk/admin';
import CustomerSetup from './setup';
import { GrantEditor, GrantHistory } from './grants';
import { GiftCorrectionEditor } from './gift-corrections';
import { TopupEditor } from './topups';
import { CompanyBrandedUnitsDialog } from './unit-accounts';
import { CreditEditor, CreditsSummaryCell, customerDisplayName, isPersonalCustomer, type AccountPage, type Company, type Editor } from './customer-shared';

import { CreateCompany } from './create-company';
import { CUSTOMER_ACCOUNTS_PATH } from './customer-shared';

function primaryCustomerAccount(company: Company, platformCurrency: string): CustomerBalance | null {
  return company.accounts.find(acc => acc.currency === platformCurrency) ?? company.accounts[0] ?? null;
}

function shouldIgnoreRowNavigation(event: MouseEvent<HTMLTableRowElement>): boolean {
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return true;
  if (typeof window !== 'undefined' && window.getSelection()?.toString()) return true;
  const target = event.target as HTMLElement | null;
  return Boolean(target?.closest('a, button, input, [role="menuitem"], [role="menu"], [data-slot="dropdown-menu-trigger"]'));
}

/**
 * Customer directory for onboarding, pricing, and balance administration.
 * All directory columns come from the single platform customer snapshot endpoint.
 */
export function Customers({
  token,
  canSetup,
  onWorkspaceCreated,
}: {
  token: string;
  canSetup: boolean;
  onWorkspaceCreated: () => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const navigate = useNavigate();
  const [searchParams, setSearchParams] = useSearchParams();
  const activeTab = searchParams.get('tab') === 'registrations' ? 'registrations' : 'customers';

  function selectTab(nextTab: 'customers' | 'registrations') {
    const next = new URLSearchParams(searchParams);
    if (nextTab === 'registrations') next.set('tab', 'registrations');
    else next.delete('tab');
    setSearchParams(next, { replace: true });
  }

  const { currency: platformCurrency } = usePlatformCurrency();
  const client = useMemo(
    () => new NiuAdminClient({ fetch, adminToken: token, baseURL: new URL('/api/v1', location.origin).href }),
    [token],
  );
  const initialPage = token ? peekCachedGet<AccountPage>(token, CUSTOMER_ACCOUNTS_PATH) : undefined;
  const initialValid = initialPage && Array.isArray(initialPage.data) ? initialPage : undefined;
  const [companies, setCompanies] = useState<Company[]>(() => initialValid?.data ?? []);
  const [readinessSummary, setReadinessSummary] = useState<PlatformCustomerReadinessSummary | null>(() => initialValid?.readiness_summary ?? null);
  const [hasUnfilteredCustomers, setHasUnfilteredCustomers] = useState(Boolean(initialValid?.data.length));
  const [cursor, setCursor] = useState<string | null>(() => initialValid?.next_after ?? null);
  const [loading, setLoading] = useState(() => Boolean(token && !initialValid));
  const [error, setError] = useState('');
  const [failedCursor, setFailedCursor] = useState<string>();
  const [notice, setNotice] = useState('');
  const [create, setCreate] = useState(false);
  const [selected, setSelected] = useState<CompanyMetadata | null>(null);
  const [editor, setEditor] = useState<Editor | null>(null);
  const route = useLocation();
  const [draft, setDraft] = useState<{ key: string; value: string } | null>(null);
  const query = draft?.key === route.key ? draft.value : searchParams.get('q') ?? '';
  useEffect(() => { setDraft(null); }, [route.key]);
  const kind = searchParams.get('kind');
  const kindFilter = kind === 'personal' || kind === 'organization' ? kind : 'all';
  const rawReadiness = searchParams.get('readiness');
  const readinessFilter: 'all' | 'blocked' | 'ready' =
    rawReadiness === 'blocked' || rawReadiness === 'ready' ? rawReadiness : 'all';
  const directoryState = { customerDirectorySearch: route.search };

  function updateFilters(text: string, type: string, nextReadiness: 'all' | 'blocked' | 'ready' = readinessFilter) {
    setDraft({ key: route.key, value: text });
    const next = new URLSearchParams(searchParams);
    if (text) next.set('q', text); else next.delete('q');
    if (type !== 'all') next.set('kind', type); else next.delete('kind');
    if (nextReadiness !== 'all') next.set('readiness', nextReadiness); else next.delete('readiness');
    setSearchParams(next, { replace: true, preventScrollReset: true });
  }
  const [pendingRegistrations, setPendingRegistrations] = useState(0);
  const [refreshTick, setRefreshTick] = useState(0);
  const active = useRef<AbortController | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const searchTriggerRef = useRef<HTMLButtonElement>(null);
  const filterInitializedRef = useRef(false);

  async function load(
    after?: string,
    force = true,
    searchQuery?: string,
    accountKind?: 'all' | 'personal' | 'organization',
    readiness?: 'all' | 'blocked' | 'ready',
  ) {
    active.current?.abort();
    const controller = new AbortController();
    active.current = controller;
    const trimmedQuery = (searchQuery ?? query).trim();
    const effectiveKind = accountKind ?? kindFilter;
    const effectiveReadiness = readiness ?? readinessFilter;
    const hasFilter = Boolean(trimmedQuery) || effectiveKind !== 'all' || effectiveReadiness !== 'all';
    if (after || force || !initialValid || hasFilter) setLoading(true);
    setError('');
    setFailedCursor(undefined);
    const params = new URLSearchParams({ limit: '50' });
    if (after) params.set('after', after);
    if (trimmedQuery) params.set('q', trimmedQuery);
    if (effectiveKind !== 'all') params.set('kind', effectiveKind);
    if (effectiveReadiness !== 'all') params.set('readiness', effectiveReadiness);
    const path = `/api/v1/admin/customers?${params.toString()}`;
    try {
      const page = after || hasFilter
        ? await request<AccountPage>(token, path, 'GET', undefined, controller.signal)
        : await cachedGet<AccountPage>(token, path, { signal: controller.signal, force });
      if (controller.signal.aborted) return;
      if (!Array.isArray(page.data) || page.next_after === after) {
        throw new Error('Account page did not advance. Refresh accounts.');
      }
      if (!after && !hasFilter) setHasUnfilteredCustomers(page.data.length > 0);
      if (page.readiness_summary) setReadinessSummary(page.readiness_summary);
      setCompanies(current =>
        after
          ? [...current, ...page.data.filter(row => !current.some(saved => saved.organization_id === row.organization_id))]
          : page.data,
      );
      setCursor(page.next_after);
    } catch (reason) {
      if (!after && !hasFilter) markCachedStale(token, CUSTOMER_ACCOUNTS_PATH);
      if (!controller.signal.aborted) {
        setError(reason instanceof Error ? reason.message : 'Customer balances unavailable.');
        setFailedCursor(after);
      }
    } finally {
      if (!controller.signal.aborted) setLoading(false);
    }
  }

  useEffect(() => {
    void load(undefined, false, query, kindFilter, readinessFilter);
    return () => active.current?.abort();
  }, [token]);

  useEffect(() => {
    if (!filterInitializedRef.current) {
      filterInitializedRef.current = true;
      return;
    }
    const delay = query.trim() ? 220 : 0;
    const timer = window.setTimeout(() => {
      void load(undefined, true, query, kindFilter, readinessFilter);
    }, delay);
    return () => window.clearTimeout(timer);
  }, [query, kindFilter, readinessFilter]);

  useEffect(() => {
    if (!token || activeTab === 'registrations') return;
    const controller = new AbortController();
    void request<PlatformRegistrationQueuePage>(
      token,
      '/api/v1/admin/registrations?status=pending&limit=1',
      'GET',
      undefined,
      controller.signal,
    )
      .then(page => {
        if (!controller.signal.aborted) setPendingRegistrations(page.counts.pending);
      })
      .catch(() => {
        // Ignore badge prefetch errors; opening Registrations surfaces failures.
      });
    return () => controller.abort();
  }, [token, refreshTick, activeTab]);

  const filteredCompanies = useMemo(() => {
    const terms = query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
    return companies.filter(company => {
      if (kindFilter === 'personal' && !isPersonalCustomer(company)) return false;
      if (kindFilter === 'organization' && isPersonalCustomer(company)) return false;
      if (readinessFilter === 'blocked' && company.service_readiness?.ready !== false) return false;
      if (readinessFilter === 'ready' && company.service_readiness?.ready === false) return false;
      if (!terms.length) return true;
      const haystack = [
        customerDisplayName(company, uiT),
        company.organization_name,
        company.owner?.name ?? '',
        company.owner?.email ?? '',
      ]
        .join(' ')
        .toLocaleLowerCase();
      return terms.every(term => haystack.includes(term));
    });
  }, [companies, kindFilter, query, readinessFilter, uiT]);

  function refresh() {
    setRefreshTick(value => value + 1);
    void load(undefined, true, query, kindFilter, readinessFilter);
  }

  function openSetup(company: Company) {
    setNotice('');
    setSelected({ id: company.organization_id, name: customerDisplayName(company, uiT) });
  }

  function openEditor(next: Editor) {
    setNotice('');
    setEditor(next);
  }

  function companyLabel(company: Company) {
    return customerDisplayName(company, uiT);
  }

  function renderOwnerSubtitle(company: Company) {
    if (company.owner === undefined) return null;
    if (!company.owner) {
      return <p className="mt-0.5 text-xs text-muted-foreground">{uiT("Owner not set")}</p>;
    }
    const label = companyLabel(company);
    const sameName = company.owner.name.trim().toLowerCase() === label.trim().toLowerCase();
    const text = company.owner.email
      ? sameName
        ? company.owner.email
        : `${company.owner.name} · ${company.owner.email}`
      : sameName
        ? ''
        : company.owner.name;
    if (!text) return null;
    return <p className="mt-0.5 text-xs text-muted-foreground [overflow-wrap:anywhere]">{text}</p>;
  }

  function renderBalanceCell(company: Company, account: CustomerBalance | null) {
    if (!account) {
      if (company.credits) {
        return <div className="flex justify-end"><CreditsSummaryCell credits={company.credits} /></div>;
      }
      return <span className="text-sm text-muted-foreground">{uiT("No balance yet", "暂无余额")}</span>;
    }
    const balanceNanos = BigInt(account.balance_nanos);
    const creditNanos = BigInt(account.credit_limit_nanos);
    const reservedNanos = BigInt(account.reserved_nanos || '0');
    const unlimited = Boolean(account.unlimited_credit);
    const currencyMismatch = Boolean(platformCurrency && account.currency !== platformCurrency);
    const extraCurrencies = Math.max(0, company.accounts.length - 1);
    return (
      <div className="space-y-0.5">
        <p title={formatRateMoney(account.balance_nanos, account.currency)} className={`whitespace-nowrap font-medium tabular-nums ${!unlimited && balanceNanos < 0n ? 'text-destructive' : ''}`}>
          {formatBalanceMoney(account.balance_nanos, account.currency)}
        </p>
        {currencyMismatch && (
          <p className="whitespace-nowrap text-xs text-destructive">
            {uiT(`Not spendable in ${platformCurrency}`, `不可用于 ${platformCurrency} 扣费`)}
          </p>
        )}
        {unlimited ? (
          <p className="whitespace-nowrap text-xs text-muted-foreground">
            {uiT("Unlimited credit", "无限授信")}
          </p>
        ) : creditNanos > 0n ? (
          <p className="whitespace-nowrap text-xs text-muted-foreground tabular-nums">
            {uiF("Credit {0}", [formatRateMoney(account.credit_limit_nanos, account.currency)])}
          </p>
        ) : null}
        {reservedNanos > 0n && (
          <p className="whitespace-nowrap text-xs text-muted-foreground tabular-nums">
            {uiT(`Reserved ${formatRateMoney(account.reserved_nanos, account.currency)}`, `预留 ${formatRateMoney(account.reserved_nanos, account.currency)}`)}
          </p>
        )}
        {extraCurrencies > 0 && (
          <p className="whitespace-nowrap text-xs text-muted-foreground">
            {extraCurrencies === 1 ? uiT("+1 currency", "+1 种币种") : uiF("+{0} currencies", [extraCurrencies])}
          </p>
        )}
        {company.credits && (
          <div className="flex justify-end text-xs text-muted-foreground">
            <CreditsSummaryCell credits={company.credits} />
          </div>
        )}
      </div>
    );
  }

  function renderPricingCell(company: Company) {
    const customCount = company.custom_price_count ?? 0;
    if (customCount > 0) {
      return (
        <Badge variant="secondary" className="font-normal">
          {customCount === 1 ? uiT("1 custom price", "1 个专属价") : uiF("{0} custom prices", [customCount])}
        </Badge>
      );
    }
    return <span className="text-sm text-muted-foreground">{uiT("Standard", "标准价")}</span>;
  }

  function renderWorkspacesCell(company: Company) {
    if (company.workspace_count === undefined) {
      return <span className="text-sm text-muted-foreground">—</span>;
    }
    const wsLabel =
      company.workspace_count === 0
        ? uiT("No workspaces")
        : company.workspace_count === 1
          ? uiT("1 workspace")
          : uiF("{0} workspaces", [company.workspace_count]);
    const memberCount = company.member_count ?? 0;
    if (memberCount <= 1) {
      return <span className="text-sm text-muted-foreground">{wsLabel}</span>;
    }
    const memberLabel = uiF("{0} members", [memberCount]);
    return (
      <span className="text-sm text-muted-foreground">
        {wsLabel} · {memberLabel}
      </span>
    );
  }

  function rowActions(company: Company, account: CustomerBalance | null) {
    const detailHref = `/admin/customers/${encodeURIComponent(company.slug || company.organization_id)}`;
    const transactionAccount = platformCurrency
      ? company.accounts.find(acc => acc.currency === platformCurrency) ?? null
      : account;
    const canTransact = Boolean(platformCurrency);
    const blocked = company.service_readiness?.ready === false;
    return (
      <div className="inline-flex items-center justify-end gap-1">
        {blocked ? (
          <Button asChild variant="default" size="sm" className="hidden sm:inline-flex">
            <Link to={detailHref} state={directoryState}>{uiT("Arrange funding", "入账 / 授信")}</Link>
          </Button>
        ) : (
          <Button asChild variant="outline" size="sm" className="hidden sm:inline-flex">
            <Link to={detailHref} state={directoryState}>{uiT("Manage", "管理")}</Link>
          </Button>
        )}
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              variant="ghost"
              size="icon"
              disabled={loading || !!error}
              onPointerDown={event => { opener.current = event.currentTarget; }}
              onClick={event => { opener.current = event.currentTarget; }}
              aria-label={uiF("Actions for {0}", [companyLabel(company)])}
            >
              <IconDots size={16} />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem asChild className="sm:hidden">
              <Link to={detailHref} state={directoryState}>{uiT("Manage", "管理")}</Link>
            </DropdownMenuItem>
            <DropdownMenuItem asChild>
              <Link to={`${detailHref}?tab=pricing`} state={directoryState}>{uiT("Customer pricing", "专属价格")}</Link>
            </DropdownMenuItem>
            {account && (
              <DropdownMenuItem onSelect={() => openEditor({ kind: 'history', company, account })}>
                {uiT("Noncash grant history")}
              </DropdownMenuItem>
            )}
            <DropdownMenuSeparator />
            <DropdownMenuItem disabled={!canTransact} onSelect={() => openEditor({ kind: 'topup', company, account: transactionAccount })}>
              {uiT("Top up balance")}
            </DropdownMenuItem>
            <DropdownMenuItem disabled={!canTransact} onSelect={() => openEditor({ kind: 'credit', company, account: transactionAccount })}>
              {uiT("Set credit")}
            </DropdownMenuItem>
            {canSetup && (
              <DropdownMenuItem onSelect={() => openSetup(company)}>
                {uiT("Set up")}
              </DropdownMenuItem>
            )}
            <DropdownMenuItem disabled={!canTransact} onSelect={() => openEditor({ kind: 'grant', company, account: transactionAccount })}>
              {uiT("Grant noncash balance")}
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => openEditor({ kind: 'units', company, account })}>
              {uiT("Manage Branded Credits")}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    );
  }

  return (
    <section className="empty-region min-w-0 space-y-5" aria-label={uiT("Customers")}>
      <Tabs value={activeTab} onValueChange={value => selectTab(value === 'registrations' ? 'registrations' : 'customers')}>
        <PageHeader
          title={uiT("Customers")}
          tabs={
            <TabsList variant="line" aria-label={uiT("Customer sections", "客户管理分区")}>
              <TabsTrigger value="customers">{uiT("Customers", "客户列表")}</TabsTrigger>
              <TabsTrigger value="registrations" className="gap-1.5">
                <span>{uiT("Registrations", "注册审批")}</span>
                {pendingRegistrations > 0 && (
                  <Badge variant="default" className="px-1.5 py-0 text-[11px]">
                    {pendingRegistrations}
                  </Badge>
                )}
              </TabsTrigger>
            </TabsList>
          }
          action={
            activeTab === 'customers' ? (
              <>
                <Button variant="ghost" size="icon-sm" disabled={loading} aria-label={uiT("Refresh customers")} title={uiT("Refresh customers")} onClick={refresh}>
                  <IconRefresh size={16} className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
                </Button>
                {canSetup && (
                  <Button aria-label={uiT("New customer")} onClick={event => { opener.current = event.currentTarget; setCreate(true); }}>
                    <IconPlus size={16} aria-hidden="true" />
                    <span>{uiT("New customer")}</span>
                  </Button>
                )}
              </>
            ) : (
              <Button asChild variant="outline" size="sm">
                <Link to="/admin/settings?tab=registration">{uiT("Registration policy", "注册策略")}</Link>
              </Button>
            )
          }
        />

        <TabsContent value="customers" className="space-y-4">
          {(hasUnfilteredCustomers || companies.length > 0 || query.trim().length > 0 || kindFilter !== 'all' || readinessFilter !== 'all') && (
            <div className="flex flex-wrap items-center gap-2">
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    aria-label={uiT("Filter readiness status", "筛选账号可用状态")}
                    className={readinessFilter === 'blocked' ? 'border-destructive/50 text-destructive' : undefined}
                  >
                    <span>
                      {readinessFilter === 'blocked'
                        ? uiT("Funding needed", "待配置")
                        : readinessFilter === 'ready'
                          ? uiT("Funded", "资金就绪")
                          : uiT("All status", "全部状态")}
                    </span>
                    <IconChevronDown size={15} className="text-muted-foreground" aria-hidden="true" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuRadioGroup
                    value={readinessFilter}
                    onValueChange={value => updateFilters(query, kindFilter, value as 'all' | 'blocked' | 'ready')}
                  >
                    <DropdownMenuRadioItem value="all">{uiT("All status", "全部状态")}</DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="blocked">{uiT("Blocked · Needs funding", "无法调用 · 待入账/授信")}</DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="ready">{uiT("Ready", "可正常调用")}</DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    aria-label={uiT("Filter customer type", "筛选客户类型")}
                  >
                    <span>
                      {kindFilter === 'personal'
                        ? uiT("Personal", "个人")
                        : kindFilter === 'organization'
                          ? uiT("Organization", "组织")
                          : uiT("All", "全部")}
                    </span>
                    <IconChevronDown size={15} className="text-muted-foreground" aria-hidden="true" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuRadioGroup
                    value={kindFilter}
                    onValueChange={value => updateFilters(query, value, readinessFilter)}
                  >
                    <DropdownMenuRadioItem value="all">{uiT("All", "全部")}</DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="personal">{uiT("Personal", "个人")}</DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="organization">{uiT("Organization", "组织")}</DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
              <Popover>
                <PopoverTrigger asChild>
                  <Button
                    ref={searchTriggerRef}
                    type="button"
                    variant="ghost"
                    size={query.trim() ? "sm" : "icon"}
                    aria-label={[uiT("Search customers", "搜索客户"), query.trim()].filter(Boolean).join(" · ")}
                    title={query.trim() || uiT("Search customers", "搜索客户")}
                    className={query ? "text-primary bg-accent" : undefined}
                  >
                    <IconSearch size={17} />
                    {query.trim() && <span className="max-w-20 truncate sm:max-w-36">{query.trim()}</span>}
                  </Button>
                </PopoverTrigger>
                <PopoverContent align="end" className="w-80 max-w-[calc(100vw-2rem)] space-y-2">
                  <Input
                    autoFocus
                    type="search"
                    aria-label={uiT("Search customers", "搜索客户")}
                    placeholder={uiT("Search by company, owner, or email…", "按名称、负责人或邮箱搜索…")}
                    value={query}
                    onChange={event => updateFilters(event.target.value, kindFilter)}
                  />
                  {query && (
                    <Button type="button" variant="ghost" size="sm" onClick={() => updateFilters('', kindFilter)}>
                      {uiT("Reset search")}
                    </Button>
                  )}
                </PopoverContent>
              </Popover>
            </div>
          )}
          {readinessSummary && readinessSummary.blocked_customer_count > 0 && (
            <Alert variant="destructive" data-testid="customers-blocked-banner">
              <IconAlertTriangle size={16} aria-hidden="true" />
              <AlertTitle>
                {!readinessSummary.currency_configured
                  ? uiT("Platform currency is not configured — all customer accounts are blocked", "尚未配置平台计费币种，所有客户账号当前均无法调用模型")
                  : readinessSummary.blocked_customer_count === 1
                    ? uiT("1 customer account cannot call models yet", "有 1 个客户账号当前无法调用模型")
                    : uiF("{0} customer accounts cannot call models yet", [readinessSummary.blocked_customer_count])}
              </AlertTitle>
              <AlertDescription className="space-y-2.5">
                <p>
                  {!readinessSummary.currency_configured
                    ? uiT(
                        "Configure the platform currency in Platform Settings before customers can be funded or send model requests.",
                        "请先在平台设置中配置计费币种，否则客户无法入账也无法发起模型调用。",
                      )
                    : uiT(
                        "Online checkout is not enabled, and these customer accounts have no balance, noncash grant, or approved credit limit yet. Arrange funding on each blocked account or configure online payments.",
                        "当前未启用在线充值，且以下客户账号尚未入账、未发放赠金也未设置信用额度，发起模型调用会返回 402。请为受阻客户入账/授信，或配置在线支付渠道。",
                      )}
                </p>
                <div className="flex flex-wrap gap-2">
                  {readinessFilter === 'blocked' ? (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      className="bg-background/90 text-foreground hover:bg-background"
                      onClick={() => updateFilters(query, kindFilter, 'all')}
                    >
                      {uiT("Show all customers", "查看全部客户")}
                    </Button>
                  ) : (
                    <Button
                      type="button"
                      variant="default"
                      size="sm"
                      onClick={() => updateFilters(query, kindFilter, 'blocked')}
                    >
                      {uiT("Show blocked accounts", "仅看受阻客户")}
                    </Button>
                  )}
                  <Button
                    asChild
                    variant="outline"
                    size="sm"
                    className="bg-background/90 text-foreground hover:bg-background"
                  >
                    <Link to="/admin/settings?tab=payments">
                      {!readinessSummary.currency_configured
                        ? uiT("Configure platform currency", "去配置平台币种")
                        : uiT("Configure payments", "去配置在线支付")}
                    </Link>
                  </Button>
                </div>
              </AlertDescription>
            </Alert>
          )}

          {pendingRegistrations > 0 && (
            <Alert>
              <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
                <span>
                  {uiT("Pending Limited Preview account registrations:", "待审批的有限预览账号申请：")}{" "}
                  <strong>{pendingRegistrations}</strong>
                </span>
                <Button type="button" variant="outline" size="sm" onClick={() => selectTab('registrations')}>
                  {uiT("Review requests", "前往审批")}
                </Button>
              </AlertDescription>
            </Alert>
          )}

          {notice && <p role="status" className="text-sm text-foreground">{uiT(notice)}</p>}

          {error && (
            <Alert variant="destructive">
              <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
                <span>{uiT(error)}</span>
                <Button variant="outline" size="sm" disabled={loading} onClick={() => void load(failedCursor)}>
                  {uiT("Retry")}
                </Button>
              </AlertDescription>
            </Alert>
          )}

          {loading && !companies.length && <TableSkeleton columns={5} rows={5} label={uiT("Loading customer balances…")} />}

          {!loading && !error && !companies.length && !query.trim() && kindFilter === 'all' && readinessFilter === 'all' && (
            <Empty>
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <IconBuilding size={20} aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle>{uiT("No customers yet")}</EmptyTitle>
                <EmptyDescription>
                  {uiT("No customers yet. Create a company to start setting up independent customer access.")}
                </EmptyDescription>
              </EmptyHeader>
              {canSetup && (
                <EmptyContent>
                  <Button onClick={event => { opener.current = event.currentTarget; setCreate(true); }}>
                    <IconPlus size={16} aria-hidden="true" />
                    <span>{uiT("New customer")}</span>
                  </Button>
                </EmptyContent>
              )}
            </Empty>
          )}

          {!loading && !error && (companies.length > 0 || query.trim().length > 0 || kindFilter !== 'all' || readinessFilter !== 'all') && filteredCompanies.length === 0 && (
            <Empty role="status">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <IconSearch size={20} aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle>{uiT("No matching customers", "没有匹配的客户")}</EmptyTitle>
              </EmptyHeader>
              <EmptyContent>
                <Button
                  type="button"
                  variant="outline"
                  onClick={() => {
                    updateFilters('', 'all', 'all');
                    searchTriggerRef.current?.focus();
                  }}
                >
                  {kindFilter === "all" && readinessFilter === "all" ? uiT("Clear search") : uiT("Clear filters")}
                </Button>
              </EmptyContent>
            </Empty>
          )}

          {filteredCompanies.length > 0 && (
            <Table aria-label={uiT("Customer companies")}>
              <TableHeader>
                <TableRow>
                  <TableHead>{uiT("Customer", "客户")}</TableHead>
                  <TableHead className="text-right">{uiT("Balance", "余额")}</TableHead>
                  <TableHead className="hidden sm:table-cell">{uiT("Pricing", "价格方案")}</TableHead>
                  <TableHead className="hidden md:table-cell">{uiT("Workspaces")}</TableHead>
                  <TableHead className="text-right"><span className="sr-only">{uiT("Actions")}</span></TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {filteredCompanies.map(company => {
                  const account = primaryCustomerAccount(company, platformCurrency);
                  const detailHref = `/admin/customers/${encodeURIComponent(company.slug || company.organization_id)}`;
                  const personalAccount = isPersonalCustomer(company);
                  return (
                    <TableRow
                      key={company.organization_id}
                      className="cursor-pointer"
                      onClick={event => {
                        if (shouldIgnoreRowNavigation(event)) return;
                        void navigate(detailHref, { state: directoryState });
                      }}
                    >
                      <TableCell className="whitespace-normal sm:min-w-44">
                        <div className="flex flex-wrap items-center gap-1.5 [overflow-wrap:anywhere]">
                          <Link className="font-medium text-foreground hover:underline underline-offset-4" to={detailHref} state={directoryState}>
                            {companyLabel(company)}
                          </Link>
                          <Badge variant="outline" className="px-1.5 py-0 text-[11px] font-normal text-muted-foreground">
                            {personalAccount ? uiT("Personal", "个人") : uiT("Organization", "组织")}
                          </Badge>
                          {company.deactivated_at && (
                            <Badge variant="destructive" className="px-1.5 py-0 text-[11px] font-medium">
                              {uiT("Suspended", "已暂停")}
                            </Badge>
                          )}
                          {!company.deactivated_at && company.service_readiness?.ready === false && (
                            <Badge variant="destructive" className="px-1.5 py-0 text-[11px] font-medium">
                              {company.service_readiness.reason === 'currency_required'
                                ? uiT("Blocked · Currency not set", "无法调用 · 未设币种")
                                : uiT("Blocked · Needs funding", "无法调用 · 待入账/授信")}
                            </Badge>
                          )}
                        </div>
                        {renderOwnerSubtitle(company)}
                        <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-muted-foreground sm:hidden">
                          <span>{(company.custom_price_count ?? 0) > 0 ? uiF("{0} custom prices", [company.custom_price_count ?? 0]) : uiT("Standard", "标准价")}</span>
                          {company.workspace_count !== undefined && (
                            <span>· {company.workspace_count === 1 ? uiT("1 workspace") : uiF("{0} workspaces", [company.workspace_count])}</span>
                          )}
                          {company.service_readiness?.ready === false && !company.deactivated_at && (
                            <span className="font-medium text-destructive">
                              · {uiT("Action: funding needed", "待办：需入账/授信")}
                            </span>
                          )}
                        </div>
                      </TableCell>
                      <TableCell className="text-right whitespace-nowrap align-middle">
                        {renderBalanceCell(company, account)}
                      </TableCell>
                      <TableCell className="hidden sm:table-cell whitespace-nowrap align-middle">
                        {renderPricingCell(company)}
                      </TableCell>
                      <TableCell className="hidden md:table-cell whitespace-nowrap align-middle">
                        {renderWorkspacesCell(company)}
                      </TableCell>
                      <TableCell className="text-right whitespace-nowrap align-middle">
                        {rowActions(company, account)}
                      </TableCell>
                    </TableRow>
                  );
                })}
              </TableBody>
            </Table>
          )}

          {cursor && (
            <Button variant="outline" disabled={loading} onClick={() => void load(cursor)}>
              {loading ? uiT("Loading…") : uiT("More companies")}
            </Button>
          )}
        </TabsContent>

        <TabsContent value="registrations" className="pt-2">
          <RegistrationRequestsQueue
            token={token}
            showPolicySection={false}
            onCountsChange={counts => setPendingRegistrations(counts.pending)}
            onApproved={() => {
              onWorkspaceCreated();
              refresh();
            }}
          />
        </TabsContent>
      </Tabs>

      <CreateCompany
        onRestoreFocus={() => opener.current?.focus()}
        open={create}
        onOpenChange={setCreate}
        client={client}
        token={token}
        existingCompanies={companies}
        onCreated={(company, options) => {
          invalidateQueries(CUSTOMER_ACCOUNTS_PATH);
          if (options?.joinedExisting) {
            void load(undefined, true, query, kindFilter);
            return;
          }
          setCompanies(old => [
            {
              organization_id: company.id,
              organization_name: company.name,
              account_kind: options?.accountKind ?? 'organization',
              owner: options?.ownerEmail ? { name: options.ownerName || company.name, email: options.ownerEmail } : null,
              workspace_count: options?.workspaceCreated ? 1 : 0,
              member_count: options?.ownerEmail ? 1 : 0,
              custom_price_count: 0,
              accounts: [],
              credits: null,
            },
            ...old.filter(row => row.organization_id !== company.id),
          ]);
          if (options?.completedSetup) {
            if (options.workspaceCreated) onWorkspaceCreated();
            void load(undefined, true, query, kindFilter);
            return;
          }
          setCreate(false);
          setSelected(company);
          void load(undefined, true, query, kindFilter);
        }}
      />
      {selected && (
        <CustomerSetup
          onRestoreFocus={() => opener.current?.focus()}
          key={selected.id}
          company={selected}
          token={token}
          client={client}
          onClose={() => {
            setSelected(null);
            setRefreshTick(value => value + 1);
            void load();
          }}
          onWorkspaceCreated={() => {
            onWorkspaceCreated();
            setRefreshTick(value => value + 1);
            void load();
          }}
        />
      )}
      {editor?.kind === 'units' && (
        <CompanyBrandedUnitsDialog
          token={token}
          organizationId={editor.company.organization_id}
          organizationName={companyLabel(editor.company)}
          returnFocusTo={opener.current}
          onClose={() => {
            setEditor(null);
            void load();
          }}
          onChanged={msg => {
            setNotice(msg);
            void load();
          }}
        />
      )}
      {editor?.kind === 'topup' && (
        <TopupEditor
          token={token}
          editor={editor}
          onClose={() => setEditor(null)}
          onSaved={() => {
            setEditor(null);
            setNotice('Customer balance topped up.');
            void load();
          }}
        />
      )}
      {editor?.kind === 'grant' && (
        <GrantEditor
          token={token}
          editor={editor}
          onClose={() => {
            setEditor(null);
            void load();
          }}
          onIssued={() => {
            setNotice('Noncash grant issuance confirmed. This is not a cash receipt.');
            void load();
          }}
        />
      )}
      {editor?.kind === 'history' && (
        <GrantHistory
          token={token}
          editor={editor}
          onClose={() => {
            setEditor(null);
            void load();
          }}
          onOpen={prepared => setEditor({ ...editor, kind: 'grant', prepared })}
          onCorrect={gift => setEditor({ ...editor, kind: 'correction', gift })}
        />
      )}
      {editor?.kind === 'correction' && editor.gift && (
        <GiftCorrectionEditor
          token={token}
          editor={{ ...editor, gift: editor.gift }}
          onClose={() => {
            setEditor({ ...editor, kind: 'history' });
            void load();
          }}
          onCorrected={() => {
            setNotice('Noncash gift correction confirmed. No cash refund was recorded.');
            void load();
          }}
        />
      )}
      {editor?.kind === 'credit' && (
        <CreditEditor
          token={token}
          editor={editor}
          onClose={() => setEditor(null)}
          onSaved={() => {
            setEditor(null);
            setNotice('Credit policy saved.');
            void load();
          }}
        />
      )}
    </section>
  );
}
