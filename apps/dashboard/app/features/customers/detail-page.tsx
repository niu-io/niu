import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, Navigate, useLocation, useParams, useSearchParams } from 'react-router';
import { IconAlertTriangle, IconArrowLeft, IconBuilding, IconCheck, IconChevronDown, IconCopy, IconCreditCard, IconDots, IconPlus, IconRefresh, IconSettings, IconUserPlus } from '@tabler/icons-react';
import { NiuAdminClient, type CustomerBalance } from '@niu-io/sdk/admin';
import PageHeader from '@/components/PageHeader';
import { ListRowsSkeleton, TableSkeleton } from '@/components/PageSkeletons';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { amountFromNanos, amountToNanos, formatRateMoney, money } from '@/lib/money';
import { blockInputEnterSubmit } from '@/features/retail-pricing/text-diff';
import { canManagePlatform, useDashboardContext } from '@/shell/dashboard-context';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { translateUI, useLocale as useUILocale } from '@/shell/ui-locale';
import { CurrencyAccountsTable, parseLedgerNanos } from '@/features/billing/CreditsAccountSummary';
import { CustomerPricingPanel } from './customer-pricing';
import { GiftCorrectionEditor } from './gift-corrections';
import { GrantEditor, GrantHistory } from './grants';
import {
  CreditEditor,
  CreditsSummaryCell,
  customerDisplayName,
  formatCustomerDateTime,
  formatCustomerShortDate,
  loadCustomerCompany,
  memberRoleLabel,
  transactionKindLabel,
  type Company,
  type CompanyMemberSummary,
  type CompanyWorkspaceSummary,
  type Editor,
} from './customer-shared';
import CustomerSetup from './setup';
import { TopupEditor } from './topups';
import { CompanyBrandedUnitsDialog } from './unit-accounts';

type DetailTab = 'overview' | 'pricing' | 'access';

export default function CustomerDetailRoute() {
  const { t: uiT } = useUILocale();
  const context = useDashboardContext();
  const { customerId = '' } = useParams();

  if (!canManagePlatform(context.session)) {
    return (
      <Alert>
        <AlertTitle>{uiT('Platform administrator access required')}</AlertTitle>
        <AlertDescription>
          <p>{uiT('Your account does not have Platform administrator access. Ask an installation administrator to grant it.')}</p>
        </AlertDescription>
      </Alert>
    );
  }

  return (
    <CustomerDetail
      key={`${context.token}:${customerId}`}
      token={context.token}
      customerId={customerId}
      onWorkspaceCreated={context.reloadWorkspaces}
    />
  );
}

export function CustomerDetail({
  token,
  customerId,
  onWorkspaceCreated,
}: {
  token: string;
  customerId: string;
  onWorkspaceCreated: () => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const dashboardContext = useDashboardContext();
  const { currency: platformCurrency } = usePlatformCurrency();
  const [search, setSearch] = useSearchParams();
  const routeLocation = useLocation();
  const directorySearch = routeLocation.state?.customerDirectorySearch;
  const directoryHref = '/admin/customers' + (typeof directorySearch === 'string' && directorySearch.startsWith('?') ? directorySearch : '');
  const rawTab = search.get('tab');
  const activeTab: DetailTab = rawTab === 'pricing' || rawTab === 'access' ? rawTab : 'overview';

  function selectTab(nextTab: DetailTab) {
    const next = new URLSearchParams(search);
    if (nextTab === 'overview') next.delete('tab');
    else next.set('tab', nextTab);
    setSearch(next, { replace: true, state: routeLocation.state });
  }

  const client = useMemo(
    () => new NiuAdminClient({ fetch, adminToken: token, baseURL: new URL('/api/v1', location.origin).href }),
    [token],
  );

  const [company, setCompany] = useState<Company | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [setupOpen, setSetupOpen] = useState(false);
  const [editor, setEditor] = useState<Editor | null>(null);
  const [statusDialogOpen, setStatusDialogOpen] = useState(false);
  const [statusReason, setStatusReason] = useState('');
  const [statusBusy, setStatusBusy] = useState(false);
  const [statusError, setStatusError] = useState('');
  const [workspaceStatusTarget, setWorkspaceStatusTarget] = useState<CompanyWorkspaceSummary | null>(null);
  const [workspaceStatusReason, setWorkspaceStatusReason] = useState('');
  const [workspaceStatusBusy, setWorkspaceStatusBusy] = useState(false);
  const [workspaceStatusError, setWorkspaceStatusError] = useState('');
  const [inviteOpen, setInviteOpen] = useState(false);
  const [inviteEmail, setInviteEmail] = useState('');
  const [inviteRole, setInviteRole] = useState<'viewer' | 'admin' | 'owner'>('viewer');
  const [inviteWorkspaceId, setInviteWorkspaceId] = useState<string>('');
  const [inviteBusy, setInviteBusy] = useState(false);
  const [inviteError, setInviteError] = useState('');
  const [inviteLink, setInviteLink] = useState('');
  const [copiedInviteLink, setCopiedInviteLink] = useState(false);
  const [revokeMemberTarget, setRevokeMemberTarget] = useState<CompanyMemberSummary | null>(null);
  const [revokeMemberBusy, setRevokeMemberBusy] = useState(false);
  const [revokeMemberError, setRevokeMemberError] = useState('');
  const [limitTarget, setLimitTarget] = useState<CompanyWorkspaceSummary | null>(null);
  const [limitLoading, setLimitLoading] = useState(false);
  const [limitBusy, setLimitBusy] = useState(false);
  const [limitError, setLimitError] = useState('');
  const [limitAmount, setLimitAmount] = useState('');
  const [limitRevision, setLimitRevision] = useState('0');
  const [limitCurrentSpend, setLimitCurrentSpend] = useState('0');
  const [limitCurrentCap, setLimitCurrentCap] = useState<string | null>(null);
  const [limitMonthlySpend, setLimitMonthlySpend] = useState('0');
  const [limitMonthlyCap, setLimitMonthlyCap] = useState<string | null>(null);
  const [limitMonthlyTimezone, setLimitMonthlyTimezone] = useState<string>(
    () => Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC',
  );
  const [limitMonthlyResetsAt, setLimitMonthlyResetsAt] = useState<string | null>(null);
  const [delegateHandoffTarget, setDelegateHandoffTarget] = useState<CompanyWorkspaceSummary | null>(null);
  const [copiedDelegateLink, setCopiedDelegateLink] = useState(false);
  const openerRef = useRef<HTMLElement | null>(null);
  const abortRef = useRef<AbortController | null>(null);

  const load = useCallback(async () => {
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    setLoading(true);
    setError('');
    try {
      const found = await loadCustomerCompany(token, customerId, controller.signal);
      if (controller.signal.aborted) return;
      setCompany(found);
    } catch (failure) {
      if (!controller.signal.aborted) {
        setError(failure instanceof Error ? failure.message : translateUI('Could not load customer details.'));
      }
    } finally {
      if (!controller.signal.aborted) setLoading(false);
    }
  }, [customerId, token]);

  useEffect(() => {
    void load();
    return () => abortRef.current?.abort();
  }, [load]);

  const memberWorkspaceIds = useMemo(
    () => new Set((dashboardContext?.workspaces ?? []).map(w => w.id)),
    [dashboardContext?.workspaces],
  );

  const openWorkspaceLimitDialog = useCallback(
    async (ws: CompanyWorkspaceSummary, target: HTMLElement | null) => {
      openerRef.current = target;
      setLimitTarget(ws);
      setLimitError('');
      setLimitLoading(true);
      setLimitAmount('');
      setLimitRevision('0');
      setLimitCurrentSpend('0');
      setLimitCurrentCap(null);
      setLimitMonthlySpend('0');
      setLimitMonthlyCap(null);
      setLimitMonthlyResetsAt(null);
      const localTz = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
      setLimitMonthlyTimezone(localTz);
      try {
        const res = await fetch(
          `/api/v1/admin/workspaces/${encodeURIComponent(ws.id)}/limits?timezone=${encodeURIComponent(localTz)}`,
          { headers: { authorization: `Bearer ${token}` } },
        );
        const body = await res.json().catch(() => null);
        if (!res.ok) {
          throw new Error(
            body?.error?.message
              ? uiT(String(body.error.message))
              : uiT('Could not load workspace spending limit.', '无法加载工作空间限额。'),
          );
        }
        const rows = Array.isArray(body?.data) ? body.data : [];
        const acctCurrency =
          company?.accounts.find(acc => acc.currency === platformCurrency)?.currency ??
          company?.accounts[0]?.currency ??
          platformCurrency ??
          'USD';
        const match = rows.find((item: { currency?: string }) => item.currency === acctCurrency) ?? rows[0] ?? null;
        if (match) {
          setLimitRevision(String(match.revision ?? '0'));
          setLimitCurrentSpend(String(match.committed_nanos ?? '0'));
          setLimitCurrentCap(match.limit_nanos ?? null);
          setLimitMonthlySpend(String(match.monthly_committed_nanos ?? '0'));
          setLimitMonthlyCap(match.monthly_limit_nanos ?? null);
          setLimitMonthlyTimezone(
            typeof match.monthly_timezone === 'string' && match.monthly_timezone.trim()
              ? match.monthly_timezone
              : localTz,
          );
          setLimitMonthlyResetsAt(typeof match.monthly_resets_at === 'string' ? match.monthly_resets_at : null);
          setLimitAmount(match.monthly_limit_nanos ? amountFromNanos(String(match.monthly_limit_nanos)) : '');
        }
      } catch (cause) {
        setLimitError(
          cause instanceof Error
            ? uiT(cause.message)
            : uiT('Could not load workspace spending limit.', '无法加载工作空间限额。'),
        );
      } finally {
        setLimitLoading(false);
      }
    },
    [company?.accounts, platformCurrency, token, uiT],
  );

  if (loading && !company) {
    return (
      <section className="empty-region min-w-0 space-y-5" aria-label={uiT('Customer details', '客户详情')}>
        <Button asChild variant="ghost" size="sm" className="-ml-2 w-fit">
          <Link to={directoryHref}>
            <IconArrowLeft size={15} aria-hidden="true" />
            <span>{uiT('Customers')}</span>
          </Link>
        </Button>
        <TableSkeleton columns={4} rows={4} label={uiT('Loading customer details…', '正在加载客户详情…')} />
      </section>
    );
  }

  if (!loading && !company) {
    return (
      <section className="empty-region min-w-0 space-y-5" aria-label={uiT('Customer details', '客户详情')}>
        <Button asChild variant="ghost" size="sm" className="-ml-2 w-fit">
          <Link to={directoryHref}>
            <IconArrowLeft size={15} aria-hidden="true" />
            <span>{uiT('Customers')}</span>
          </Link>
        </Button>
        {error ? (
          <Alert variant="destructive">
            <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
              <span>{error}</span>
              <Button type="button" variant="outline" size="sm" onClick={() => void load()}>{uiT('Retry')}</Button>
            </AlertDescription>
          </Alert>
        ) : (
          <Empty className="min-h-48">
            <EmptyHeader>
              <EmptyMedia variant="icon"><IconBuilding size={20} aria-hidden="true" /></EmptyMedia>
              <EmptyTitle>{uiT('Customer not found', '未找到该客户')}</EmptyTitle>
              <EmptyDescription>{uiT('This customer account could not be found in the current directory.', '当前客户列表中未找到该客户账号。')}</EmptyDescription>
            </EmptyHeader>
            <Button asChild variant="outline" size="sm">
              <Link to={directoryHref}>{uiT('Back to Customers', '返回客户管理')}</Link>
            </Button>
          </Empty>
        )}
      </section>
    );
  }

  if (!company) return null;
  if (company.slug && company.slug !== customerId) {
    return <Navigate replace state={routeLocation.state} to={`/admin/customers/${encodeURIComponent(company.slug)}${routeLocation.search}${routeLocation.hash}`} />;
  }
  const currentCompany: Company = company;

  const companyName = customerDisplayName(currentCompany, uiT);
  const platformAccount: CustomerBalance | null = platformCurrency
    ? currentCompany.accounts.find(acc => acc.currency === platformCurrency) ?? null
    : null;
  const primaryAccount: CustomerBalance | null =
    platformAccount ?? currentCompany.accounts[0] ?? null;
  const transactionAccount: CustomerBalance | null = platformCurrency ? platformAccount : primaryAccount;
  const currencyMismatch = Boolean(platformCurrency && currentCompany.accounts.length > 0 && !platformAccount);
  const canTransactPrimary = Boolean(platformCurrency);
  const workspaces: CompanyWorkspaceSummary[] = currentCompany.workspaces ?? [];
  const members: CompanyMemberSummary[] = currentCompany.members ?? [];
  const transactions = currentCompany.recent_transactions ?? [];
  const customPriceCount = currentCompany.custom_price_count ?? 0;
  const memberCount = currentCompany.member_count ?? members.length;
  const workspaceNameById = new Map(workspaces.map(ws => [ws.id, ws.name]));
  const reservedNanos = parseLedgerNanos(primaryAccount?.reserved_nanos);
  const outstandingNanos = parseLedgerNanos(primaryAccount?.outstanding_nanos);
  const balanceNanos = parseLedgerNanos(primaryAccount?.balance_nanos);

  function openEditorFrom(kind: Editor['kind'], account: CustomerBalance | null, target: HTMLElement | null) {
    openerRef.current = target;
    setNotice('');
    setEditor({ kind, company: currentCompany, account });
  }

  return (
    <section className="empty-region min-w-0 space-y-5" aria-label={companyName}>
      <PageHeader
        title={companyName}
        syncRouteTitle
        routeTitleKey={currentCompany.organization_id}
        action={
          <>
            <Button
              type="button"
              size="sm"
              disabled={!canTransactPrimary}
              onClick={event => openEditorFrom('topup', transactionAccount, event.currentTarget)}
            >
              <IconPlus size={15} aria-hidden="true" />
              <span>{uiT('Top up', '充值')}</span>
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="hidden sm:inline-flex"
              disabled={!canTransactPrimary}
              onClick={event => openEditorFrom('credit', transactionAccount, event.currentTarget)}
            >
              <IconCreditCard size={15} aria-hidden="true" />
              <span>{uiT('Credit limit', '信用额度')}</span>
            </Button>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  aria-label={uiT('More actions')}
                  onPointerDown={event => { openerRef.current = event.currentTarget; }}
                  onClick={event => { openerRef.current = event.currentTarget; }}
                >
                  <IconDots size={16} aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                {primaryAccount && (
                  <DropdownMenuItem onSelect={() => openEditorFrom('history', primaryAccount, openerRef.current)}>
                    {uiT('Noncash grant history')}
                  </DropdownMenuItem>
                )}
                {primaryAccount && <DropdownMenuSeparator />}
                <DropdownMenuItem
                  className="sm:hidden"
                  disabled={!canTransactPrimary}
                  onSelect={() => openEditorFrom('credit', transactionAccount, openerRef.current)}
                >
                  {uiT('Credit limit', '信用额度')}
                </DropdownMenuItem>
                <DropdownMenuItem
                  onSelect={() => {
                    setNotice('');
                    setSetupOpen(true);
                  }}
                >
                  {uiT('Set up access', '配置工作空间与账号')}
                </DropdownMenuItem>
                <DropdownMenuItem
                  disabled={!canTransactPrimary}
                  onSelect={() => openEditorFrom('grant', transactionAccount, openerRef.current)}
                >
                  {uiT('Grant noncash balance')}
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => openEditorFrom('units', primaryAccount, openerRef.current)}>
                  {uiT('Manage Branded Credits')}
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem
                  onSelect={() => {
                    setStatusError('');
                    setStatusReason(currentCompany.deactivated_reason ?? '');
                    setStatusDialogOpen(true);
                  }}
                >
                  {currentCompany.deactivated_at
                    ? uiT('Reactivate customer', '恢复客户服务')
                    : uiT('Suspend customer', '暂停客户服务')}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
            <Button
              type="button"
              variant="outline"
              size="icon"
              className="hidden sm:inline-flex"
              disabled={loading}
              aria-label={uiT('Refresh')}
              title={uiT('Refresh')}
              onClick={() => void load()}
            >
              <IconRefresh size={15} aria-hidden="true" />
            </Button>
          </>
        }
      />

      {notice && <p role="status" className="text-sm text-foreground">{uiT(notice)}</p>}
      {currentCompany.deactivated_at && (
        <Alert variant="destructive" data-testid="customer-suspended-alert">
          <IconAlertTriangle size={16} aria-hidden="true" />
          <AlertTitle>{uiT('This customer account is suspended', '该客户账号已暂停服务')}</AlertTitle>
          <AlertDescription className="space-y-2">
            <p>
              {uiT(
                'New API dispatches are blocked immediately. In-flight settlements continue normally, and financial ledgers and request history remain read-only and preserved.',
                '所有新模型调用均已立即阻止；在途请求仍正常结算，账本与调用历史保持只读完整留存。',
              )}
              {currentCompany.deactivated_reason ? ` (${currentCompany.deactivated_reason})` : ''}
            </p>
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="bg-background/90 text-foreground hover:bg-background"
              onClick={() => {
                setStatusError('');
                setStatusReason('');
                setStatusDialogOpen(true);
              }}
            >
              {uiT('Reactivate customer', '恢复客户服务')}
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {currentCompany.service_readiness && !currentCompany.service_readiness.ready && (
        <Alert variant="destructive" data-testid="customer-blocked-alert">
          <IconAlertTriangle size={16} aria-hidden="true" />
          <AlertTitle>
            {currentCompany.service_readiness.reason === 'currency_required'
              ? uiT('Platform currency is not configured — this customer cannot call models', '平台币种尚未配置，该客户当前无法调用模型')
              : uiT('This customer account cannot call models yet', '此客户账号当前无法调用模型')}
          </AlertTitle>
          <AlertDescription className="space-y-3">
            <p>
              {currentCompany.service_readiness.reason === 'currency_required'
                ? uiT(
                    'Configure the platform currency in Platform Settings before arranging funding or enabling model requests.',
                    '请先在平台设置中配置平台计费币种，再为客户入账或开启模型调用。',
                  )
                : uiT(
                    'Record a top-up, issue a grant or set a credit limit to fund this account.',
                    '请为该客户充值、发放赠金或设置信用额度。',
                  )}
            </p>
            <div className="flex flex-wrap gap-2">
              {currentCompany.service_readiness.reason !== 'currency_required' && (
                <>
                  <Button
                    type="button"
                    size="sm"
                    disabled={!canTransactPrimary}
                    onClick={event => openEditorFrom('topup', primaryAccount, event.currentTarget)}
                  >
                    {uiT('Top up balance', '立即充值')}
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="bg-background/90 text-foreground hover:bg-background"
                    disabled={!canTransactPrimary}
                    onClick={event => openEditorFrom('grant', primaryAccount, event.currentTarget)}
                  >
                    {uiT('Grant noncash balance', '发放赠金')}
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="bg-background/90 text-foreground hover:bg-background"
                    disabled={!canTransactPrimary}
                    onClick={event => openEditorFrom('credit', primaryAccount, event.currentTarget)}
                  >
                    {uiT('Set credit limit', '设置信用额度')}
                  </Button>
                </>
              )}
              <Button
                asChild
                variant="outline"
                size="sm"
                className="bg-background/90 text-foreground hover:bg-background"
              >
                <Link to="/admin/settings?tab=payments">
                  {currentCompany.service_readiness.reason === 'currency_required'
                    ? uiT('Configure platform currency', '配置平台币种')
                    : uiT('Payment settings', '配置在线支付')}
                </Link>
              </Button>
            </div>
          </AlertDescription>
        </Alert>
      )}
      {error && (
        <Alert variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
            <span>{error}</span>
            <Button type="button" variant="outline" size="sm" onClick={() => void load()}>{uiT('Retry')}</Button>
          </AlertDescription>
        </Alert>
      )}

      <Tabs value={activeTab} onValueChange={v => selectTab(v as DetailTab)}>
        <div className="max-w-full overflow-x-auto overflow-y-hidden">
          <TabsList variant="line" aria-label={uiT('Customer detail sections', '客户管理标签页')}>
            <TabsTrigger value="overview">{uiT('Overview', '概览')}</TabsTrigger>
            <TabsTrigger value="pricing" className="gap-1.5">
              <span>{uiT('Pricing', '专属价格')}</span>
              {customPriceCount > 0 && (
                <Badge variant="secondary" className="px-1.5 py-0 text-[11px] font-normal">
                  {customPriceCount}
                </Badge>
              )}
            </TabsTrigger>
            <TabsTrigger value="access">{uiT('Workspaces & members', '工作空间与成员')}</TabsTrigger>
          </TabsList>
        </div>

        <TabsContent value="overview" className="space-y-6 pt-2">
          {currencyMismatch && platformCurrency && (
            <Alert variant="destructive" data-testid="customer-currency-mismatch-alert">
              <IconAlertTriangle size={16} aria-hidden="true" />
              <AlertTitle>
                {uiT(`No ${platformCurrency} account yet`, `该客户尚未开通 ${platformCurrency} 账本`)}
              </AlertTitle>
              <AlertDescription>
                {uiT(
                  `The platform currently bills in ${platformCurrency}, while this customer only has balances in ${currentCompany.accounts.map(a => a.currency).join(', ')}. Use Top up or Credit limit to initialize a ${platformCurrency} account so API calls succeed.`,
                  `当前平台按 ${platformCurrency} 计费，而该客户仅存在 ${currentCompany.accounts.map(a => a.currency).join('、')} 账户。请点击「充值」或「信用额度」为其开通 ${platformCurrency} 账本，否则模型调用会返回 402。`,
                )}
              </AlertDescription>
            </Alert>
          )}
          <div className="grid gap-3 sm:grid-cols-3">
            <div className="rounded-xl bg-muted/45 p-4 space-y-1">
              <p className="text-xs text-muted-foreground">{uiT('Balance', '账户余额')}</p>
              <p className={`text-xl font-semibold tabular-nums ${!primaryAccount?.unlimited_credit && balanceNanos < 0n ? 'text-destructive' : ''}`}>
                {primaryAccount ? formatRateMoney(primaryAccount.balance_nanos, primaryAccount.currency) : uiT('No balance yet', '暂无余额')}
              </p>
              <p className="text-xs text-muted-foreground tabular-nums">
                {primaryAccount
                  ? [
                      primaryAccount.currency,
                      uiT(
                        `Reserved: ${formatRateMoney(primaryAccount.reserved_nanos ?? '0', primaryAccount.currency)}`,
                        `请求预留：${formatRateMoney(primaryAccount.reserved_nanos ?? '0', primaryAccount.currency)}`,
                      ),
                      outstandingNanos > reservedNanos
                        ? uiF('Pending settlement: {0}', [formatRateMoney(primaryAccount.outstanding_nanos ?? '0', primaryAccount.currency)])
                        : null,
                    ]
                      .filter(Boolean)
                      .join(' · ')
                  : uiT('Top up or set credit to initialize', '充值或设置信用额度后自动开户')}
              </p>
            </div>

            <div className="rounded-xl bg-muted/45 p-4 space-y-1">
              <p className="text-xs text-muted-foreground">{uiT('Credit limit', '信用额度')}</p>
              <p className="text-xl font-semibold tabular-nums">
                {primaryAccount
                  ? primaryAccount.unlimited_credit
                    ? uiT('Unlimited', '无限授信')
                    : formatRateMoney(primaryAccount.credit_limit_nanos, primaryAccount.currency)
                  : formatRateMoney('0', platformCurrency || 'USD')}
              </p>
              <p className="text-xs text-muted-foreground tabular-nums">
                {primaryAccount
                  ? primaryAccount.unlimited_credit
                    ? uiT('Continuous arrears allowed', '允许持续欠费记账')
                    : uiF('Available to spend: {0}', [formatRateMoney(primaryAccount.available_nanos, primaryAccount.currency)])
                  : uiT('Prepaid only', '仅预付费')}
              </p>
            </div>

            <div className="rounded-xl bg-muted/45 p-4 space-y-1">
              <p className="text-xs text-muted-foreground">{uiT('Pricing', '价格方案')}</p>
              <p className="text-xl font-semibold">
                {customPriceCount > 0
                  ? customPriceCount === 1
                    ? uiT('1 custom price', '1 个专属价')
                    : uiF('{0} custom prices', [customPriceCount])
                  : uiT('Standard pricing', '标准售价')}
              </p>
              <Button
                type="button"
                variant="link"
                size="sm"
                className="h-auto p-0 text-xs"
                onClick={() => selectTab('pricing')}
              >
                {uiT('Manage pricing', '管理专属价格')}
              </Button>
            </div>
          </div>

          <div className="rounded-xl bg-muted/45 p-4 space-y-4">
            <h2 className="text-sm font-medium">{uiT('Customer details', '客户信息')}</h2>
            <dl className="grid gap-4 text-sm sm:grid-cols-2 lg:grid-cols-4">
              <div className="space-y-1">
                <dt className="text-xs text-muted-foreground">{uiT('Owner', '负责人')}</dt>
                <dd className="min-w-0">
                  {currentCompany.owner ? (
                    <div className="space-y-0.5">
                      <p className="font-medium [overflow-wrap:anywhere]">{currentCompany.owner.name}</p>
                      {currentCompany.owner.email && (
                        <p className="text-xs text-muted-foreground [overflow-wrap:anywhere]">{currentCompany.owner.email}</p>
                      )}
                    </div>
                  ) : (
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-muted-foreground">{uiT('Owner not set')}</span>
                      <Button
                        type="button"
                        variant="link"
                        size="sm"
                        className="h-auto p-0 text-xs"
                        onClick={event => {
                          openerRef.current = event.currentTarget;
                          setSetupOpen(true);
                        }}
                      >
                        {uiT('Set up')}
                      </Button>
                    </div>
                  )}
                </dd>
              </div>

              <div className="space-y-1">
                <dt className="text-xs text-muted-foreground">{uiT('Workspaces')}</dt>
                <dd className="min-w-0">
                  {workspaces.length > 0 ? (
                    <div className="flex flex-wrap items-center gap-x-1.5 gap-y-1">
                      {workspaces.slice(0, 2).map((ws, idx) => (
                        <span key={ws.id} className="inline-flex items-center gap-1.5">
                          {idx > 0 && <span className="text-muted-foreground" aria-hidden="true">·</span>}
                          <Link
                            className="font-medium underline-offset-4 hover:underline"
                            to={`/workspaces/${encodeURIComponent(ws.slug || ws.id)}`}
                          >
                            {ws.name}
                          </Link>
                        </span>
                      ))}
                      {workspaces.length > 2 && (
                        <Button
                          type="button"
                          variant="link"
                          size="sm"
                          className="h-auto p-0 text-xs"
                          onClick={() => selectTab('access')}
                        >
                          {uiF('+{0} more', [workspaces.length - 2])}
                        </Button>
                      )}
                    </div>
                  ) : (
                    <span className="text-muted-foreground">{uiT('No workspaces')}</span>
                  )}
                </dd>
              </div>

              <div className="space-y-1">
                <dt className="text-xs text-muted-foreground">{uiT('Members', '成员')}</dt>
                <dd>
                  {memberCount > 0 ? (
                    <Button
                      type="button"
                      variant="link"
                      size="sm"
                      className="h-auto p-0 text-sm font-medium text-foreground"
                      onClick={() => selectTab('access')}
                    >
                      {memberCount === 1 ? uiT('1 member', '1 位成员') : uiF('{0} members', [memberCount])}
                    </Button>
                  ) : (
                    <span className="text-muted-foreground">0</span>
                  )}
                </dd>
              </div>

              <div className="space-y-1">
                <dt className="text-xs text-muted-foreground">{uiT('Created', '创建时间')}</dt>
                <dd className="font-medium tabular-nums">{formatCustomerShortDate(currentCompany.created_at, locale)}</dd>
              </div>
            </dl>

            {currentCompany.credits && (
              <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border/60 pt-3">
                <div className="space-y-0.5">
                  <p className="text-xs text-muted-foreground">{uiT('Credits')}</p>
                  <CreditsSummaryCell credits={currentCompany.credits} />
                </div>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={event => openEditorFrom('units', primaryAccount, event.currentTarget)}
                >
                  {uiT('Manage Branded Credits')}
                </Button>
              </div>
            )}
          </div>

          {(currentCompany.accounts.length > 1 || currencyMismatch) && (
            <div className="space-y-2">
              <h2 className="text-sm font-medium">{uiT('All currency accounts', '全部币种账户')}</h2>
              <CurrencyAccountsTable
                accounts={currentCompany.accounts}
                platformCurrency={platformCurrency}
                ariaLabel={uiT('Customer currency accounts', '客户币种账户')}
              />
            </div>
          )}

          <div className="space-y-3">
            <h2 className="text-sm font-medium">{uiT('Recent billing activity', '近期资金流水')}</h2>
            {transactions.length > 0 ? (
              <Table aria-label={uiT('Recent billing activity', '近期资金流水')}>
                <TableHeader>
                  <TableRow>
                    <TableHead>{uiT('Date', '时间')}</TableHead>
                    <TableHead>{uiT('Type', '类型')}</TableHead>
                    <TableHead className="text-right">{uiT('Amount', '金额')}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {transactions.map(tx => {
                    const amount = BigInt(tx.amount_nanos);
                    const formatted =
                      amount > 0n
                        ? `+${formatRateMoney(tx.amount_nanos, tx.currency)}`
                        : formatRateMoney(tx.amount_nanos, tx.currency);
                    return (
                      <TableRow key={tx.id}>
                        <TableCell className="whitespace-nowrap text-muted-foreground tabular-nums">
                          {formatCustomerDateTime(tx.created_at, locale)}
                        </TableCell>
                        <TableCell>
                          <Badge variant={amount > 0n ? 'secondary' : 'outline'} className="font-normal">
                            {transactionKindLabel(tx.kind, uiT)}
                          </Badge>
                        </TableCell>
                        <TableCell
                          className={`text-right whitespace-nowrap font-medium tabular-nums ${
                            amount > 0n ? 'text-emerald-600 dark:text-emerald-400' : ''
                          }`}
                        >
                          {formatted}
                        </TableCell>
                      </TableRow>
                    );
                  })}
                </TableBody>
              </Table>
            ) : (
              <div className="rounded-xl bg-muted/45 px-4 py-6 text-sm text-muted-foreground">
                {uiT('No billing activity yet. Top-ups and usage charges will appear here.', '暂无资金流水，充值与调用扣费记录将显示在此处。')}
              </div>
            )}
          </div>
        </TabsContent>

        <TabsContent value="pricing" className="space-y-4 pt-2">
          <p className="text-sm text-muted-foreground">
            {uiT(
              'Set customer-specific prices off platform standard prices. Unchanged models use the platform standard price.',
              '为该客户设置专属模型价格；未单独设置的模型自动按平台标准售价计费。',
            )}
          </p>
          <CustomerPricingPanel
            token={token}
            organizationId={currentCompany.organization_id}
            showRefresh={false}
            onChanged={() => void load()}
          />
        </TabsContent>

        <TabsContent value="access" className="space-y-6 pt-2">
          <div className="flex flex-wrap justify-end gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={event => {
                openerRef.current = event.currentTarget;
                setInviteEmail('');
                setInviteRole('viewer');
                setInviteWorkspaceId(workspaces[0]?.id ?? '');
                setInviteError('');
                setInviteLink('');
                setInviteOpen(true);
              }}
            >
              <IconUserPlus size={15} aria-hidden="true" />
              <span>{uiT('Invite member', '邀请成员')}</span>
            </Button>
            <Button
              type="button"
              size="sm"
              onClick={event => {
                openerRef.current = event.currentTarget;
                setSetupOpen(true);
              }}
            >
              <IconSettings size={15} aria-hidden="true" />
              <span>{uiT('Set up access', '配置工作空间与账号')}</span>
            </Button>
          </div>

          <div className="space-y-2.5">
            <h2 className="text-sm font-medium">{uiT('Workspaces')}</h2>
            {workspaces.length > 0 ? (
              <Table className="customer-access-table" aria-label={uiT('Customer workspaces', '客户工作空间')}>
                <TableHeader>
                  <TableRow>
                    <TableHead>{uiT('Workspace')}</TableHead>
                    <TableHead>{uiT('URL slug', '路径标识')}</TableHead>
                    <TableHead>{uiT('Status', '状态')}</TableHead>
                    <TableHead className="text-right">{uiT('Created', '创建时间')}</TableHead>
                    <TableHead className="text-right">{uiT('Actions', '操作')}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {workspaces.map(ws => (
                    <TableRow key={ws.id}>
                      <TableCell data-label={uiT('Workspace')} className="font-medium">
                        <Link
                          className="underline-offset-4 hover:underline"
                          to={`/workspaces/${encodeURIComponent(ws.slug || ws.id)}`}
                        >
                          {ws.name}
                        </Link>
                      </TableCell>
                      <TableCell data-label={uiT('URL slug', '路径标识')} className="font-mono text-xs text-muted-foreground">
                        {ws.slug ? `/${ws.slug}` : '—'}
                      </TableCell>
                      <TableCell data-label={uiT('Status', '状态')}>
                        <Badge variant={ws.deactivated_at ? 'destructive' : 'secondary'} className="font-normal">
                          {ws.deactivated_at ? uiT('Suspended', '已停用') : uiT('Active', '可用')}
                        </Badge>
                      </TableCell>
                      <TableCell data-label={uiT('Created', '创建时间')} className="text-right text-muted-foreground tabular-nums">
                        {formatCustomerShortDate(ws.created_at, locale)}
                      </TableCell>
                      <TableCell data-label={uiT('Actions', '操作')} className="text-right">
                        <div className="flex flex-wrap justify-end gap-1.5">
                          <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            onClick={event => void openWorkspaceLimitDialog(ws, event.currentTarget)}
                          >
                            {uiT('Spending limit', '设置限额')}
                          </Button>
                          {memberWorkspaceIds.has(ws.id) ? (
                            <Button asChild variant="ghost" size="sm">
                              <Link to={`/connect?workspace=${encodeURIComponent(ws.slug || ws.id)}`}>
                                {uiT('Delegate agent', '委托 Agent')}
                              </Link>
                            </Button>
                          ) : (
                            <Button
                              type="button"
                              variant="ghost"
                              size="sm"
                              onClick={event => {
                                openerRef.current = event.currentTarget;
                                setCopiedDelegateLink(false);
                                setDelegateHandoffTarget(ws);
                              }}
                            >
                              {uiT('Delegate agent', '委托 Agent')}
                            </Button>
                          )}
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            onClick={event => {
                              openerRef.current = event.currentTarget;
                              setWorkspaceStatusError('');
                              setWorkspaceStatusReason(ws.deactivated_reason ?? '');
                              setWorkspaceStatusTarget(ws);
                            }}
                          >
                            {ws.deactivated_at
                              ? uiT('Reactivate workspace', '恢复工作空间')
                              : uiT('Suspend workspace', '停用工作空间')}
                          </Button>
                        </div>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            ) : (
              <div className="rounded-xl bg-muted/45 px-4 py-5 text-sm text-muted-foreground">
                {uiT('No workspaces yet.')}
              </div>
            )}
          </div>

          <div className="space-y-2.5">
            <h2 className="text-sm font-medium">{uiT('Members', '成员')}</h2>
            {members.length > 0 ? (
              <Table className="customer-access-table" aria-label={uiT('Customer members', '客户成员')}>
                <TableHeader>
                  <TableRow>
                    <TableHead>{uiT('Member', '成员')}</TableHead>
                    <TableHead>{uiT('Email', '邮箱')}</TableHead>
                    <TableHead>{uiT('Role')}</TableHead>
                    <TableHead>{uiT('Scope', '范围')}</TableHead>
                    <TableHead className="text-right">{uiT('Joined', '加入时间')}</TableHead>
                    <TableHead className="text-right">{uiT('Actions', '操作')}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {members.map(member => (
                    <TableRow key={member.id}>
                      <TableCell data-label={uiT('Member', '成员')} className="font-medium [overflow-wrap:anywhere]">{member.name}</TableCell>
                      <TableCell data-label={uiT('Email', '邮箱')} className="text-muted-foreground [overflow-wrap:anywhere]">{member.email ?? '—'}</TableCell>
                      <TableCell data-label={uiT('Role')}>
                        <Badge className="justify-self-end" variant={member.role === 'owner' && !member.project_id ? 'default' : 'outline'}>
                          {memberRoleLabel(member.role, uiT)}
                        </Badge>
                      </TableCell>
                      <TableCell data-label={uiT('Scope', '范围')} className="text-muted-foreground">
                        {member.project_id
                          ? workspaceNameById.get(member.project_id) ?? uiT('Workspace')
                          : uiT('All workspaces')}
                      </TableCell>
                      <TableCell data-label={uiT('Joined', '加入时间')} className="text-right text-muted-foreground tabular-nums">
                        {formatCustomerShortDate(member.created_at, locale)}
                      </TableCell>
                      <TableCell data-label={uiT('Actions', '操作')} className="text-right">
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
                          onClick={event => {
                            openerRef.current = event.currentTarget;
                            setRevokeMemberError('');
                            setRevokeMemberTarget(member);
                          }}
                        >
                          {uiT('Revoke access', '撤销访问')}
                        </Button>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            ) : (
              <div className="rounded-xl bg-muted/45 px-4 py-5 text-sm text-muted-foreground">
                {uiT('No members yet.', '暂无成员。')}
              </div>
            )}
          </div>
        </TabsContent>
      </Tabs>

      {/* Single-level Invite Member Dialog */}
      <Dialog
        open={inviteOpen}
        onOpenChange={open => {
          if (!inviteBusy && !open) setInviteOpen(false);
        }}
      >
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (openerRef.current?.isConnected) {
              event.preventDefault();
              openerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiT('Invite member', '邀请成员')}</DialogTitle>
            <DialogDescription>
              {uiT('Creates a one-time invitation link scoped to the selected role and workspace. No plaintext password is created.', '创建绑定角色与工作空间的一次性邀请链接，不产生明文密码。')}
            </DialogDescription>
          </DialogHeader>
          {inviteLink ? (
            <div className="space-y-3">
              <p className="text-sm text-foreground">
                {uiT('Invitation created. Waiting for the member to accept using this one-time link:', '已创建邀请，等待成员通过下方一次性链接接受：')}
              </p>
              <div className="flex items-center gap-2">
                <Input readOnly value={inviteLink} aria-label={uiT('One-time invitation link', '一次性邀请链接')} className="font-mono text-xs" />
                {inviteLink.startsWith('http') && (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="shrink-0"
                    onClick={() => {
                      void navigator.clipboard?.writeText(inviteLink).then(() => {
                        setCopiedInviteLink(true);
                        window.setTimeout(() => setCopiedInviteLink(false), 2000);
                      });
                    }}
                  >
                    {copiedInviteLink ? uiT('Copied', '已复制') : uiT('Copy', '复制')}
                  </Button>
                )}
              </div>
              <DialogFooter>
                <Button type="button" onClick={() => { setInviteOpen(false); setCopiedInviteLink(false); }}>{uiT('Done', '完成')}</Button>
              </DialogFooter>
            </div>
          ) : (
            <form
              onSubmit={async event => {
                event.preventDefault();
                if (!inviteEmail.trim()) return;
                setInviteBusy(true);
                setInviteError('');
                try {
                  const res = await fetch(
                    `/api/v1/organizations/${encodeURIComponent(currentCompany.organization_id)}/invitations`,
                    {
                      method: 'POST',
                      headers: {
                        authorization: `Bearer ${token}`,
                        'content-type': 'application/json',
                      },
                      body: JSON.stringify({
                        email: inviteEmail.trim(),
                        role: inviteRole,
                        project_id: inviteWorkspaceId || null,
                      }),
                    },
                  );
                  const payload = await res.json().catch(() => null);
                  if (!res.ok) {
                    throw new Error(payload?.error?.message || uiT('Could not create invitation.', '无法创建成员邀请。'));
                  }
                  const acceptPath = payload?.data?.accept_path ?? payload?.accept_path;
                  const rawToken = payload?.data?.token ?? payload?.token ?? '';
                  const link = typeof acceptPath === 'string' && acceptPath.startsWith('/')
                    ? `${window.location.origin}${acceptPath}`
                    : rawToken
                      ? `${window.location.origin}/invite/${encodeURIComponent(rawToken)}`
                      : uiT('Invitation sent by email.', '邀请已发送。');
                  setCopiedInviteLink(false);
                  setInviteLink(link);
                  setNotice(uiT('Member invitation created.', '已创建成员邀请，等待本人接受。'));
                } catch (cause) {
                  setInviteError(cause instanceof Error ? cause.message : uiT('Could not create invitation.', '无法创建成员邀请。'));
                } finally {
                  setInviteBusy(false);
                }
              }}
              className="space-y-4"
            >
              <div className="grid gap-2">
                <Label htmlFor="invite-member-email">{uiT('Member email', '成员邮箱')}</Label>
                <Input
                  id="invite-member-email"
                  type="email"
                  required
                  autoFocus
                  disabled={inviteBusy}
                  value={inviteEmail}
                  onChange={e => setInviteEmail(e.target.value)}
                  placeholder="member@company.com"
                />
              </div>
              <div className="grid gap-2">
                <Label>{uiT('Permission level', '权限')}</Label>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button type="button" variant="outline" className="w-full justify-between font-normal" disabled={inviteBusy}>
                      <span>{memberRoleLabel(inviteRole, uiT)}</span>
                      <IconChevronDown size={14} aria-hidden="true" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    <DropdownMenuRadioGroup value={inviteRole} onValueChange={v => setInviteRole(v as 'viewer' | 'admin' | 'owner')}>
                      <DropdownMenuRadioItem value="viewer">{memberRoleLabel('viewer', uiT)}</DropdownMenuRadioItem>
                      <DropdownMenuRadioItem value="admin">{memberRoleLabel('admin', uiT)}</DropdownMenuRadioItem>
                      <DropdownMenuRadioItem value="owner">{memberRoleLabel('owner', uiT)}</DropdownMenuRadioItem>
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
              <div className="grid gap-2">
                <Label>{uiT('Workspace scope', '适用工作空间')}</Label>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button type="button" variant="outline" className="w-full justify-between font-normal" disabled={inviteBusy}>
                      <span>
                        {inviteWorkspaceId
                          ? workspaceNameById.get(inviteWorkspaceId) ?? uiT('Workspace')
                          : uiT('All workspaces')}
                      </span>
                      <IconChevronDown size={14} aria-hidden="true" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    <DropdownMenuRadioGroup value={inviteWorkspaceId} onValueChange={setInviteWorkspaceId}>
                      <DropdownMenuRadioItem value="">{uiT('All workspaces')}</DropdownMenuRadioItem>
                      {workspaces.map(ws => (
                        <DropdownMenuRadioItem key={ws.id} value={ws.id}>
                          {ws.name}
                        </DropdownMenuRadioItem>
                      ))}
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
              {inviteError && <p role="alert" className="text-sm text-destructive">{inviteError}</p>}
              <DialogFooter>
                <Button type="button" variant="outline" disabled={inviteBusy} onClick={() => setInviteOpen(false)}>{uiT('Cancel')}</Button>
                <Button type="submit" disabled={inviteBusy || !inviteEmail.trim()}>
                  {inviteBusy ? uiT('Creating…', '正在创建…') : uiT('Create invitation', '创建邀请')}
                </Button>
              </DialogFooter>
            </form>
          )}
        </DialogContent>
      </Dialog>

      {/* Single-level Revoke Member Access Confirmation Dialog */}
      <Dialog
        open={Boolean(revokeMemberTarget)}
        onOpenChange={open => {
          if (!revokeMemberBusy && !open) setRevokeMemberTarget(null);
        }}
      >
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (openerRef.current?.isConnected) {
              event.preventDefault();
              openerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiT('Revoke member access', '撤销访问')}</DialogTitle>
            <DialogDescription>
              {uiT(
                'After revoking, existing sessions and delegated agents for this member can no longer start new requests. Historical billing and request records remain preserved.',
                '撤销后，旧会话和委托都不能发起新请求，历史账单与请求记录完整保留。',
              )}
            </DialogDescription>
          </DialogHeader>
          {revokeMemberTarget && (
            <p className="text-sm font-medium">
              {revokeMemberTarget.name}
              {revokeMemberTarget.email ? ` (${revokeMemberTarget.email})` : ''}
            </p>
          )}
          {revokeMemberError && <p role="alert" className="text-sm text-destructive">{revokeMemberError}</p>}
          <DialogFooter>
            <Button type="button" variant="outline" disabled={revokeMemberBusy} onClick={() => setRevokeMemberTarget(null)}>{uiT('Cancel')}</Button>
            <Button
              type="button"
              variant="destructive"
              disabled={revokeMemberBusy}
              onClick={async () => {
                if (!revokeMemberTarget) return;
                setRevokeMemberBusy(true);
                setRevokeMemberError('');
                try {
                  const res = await fetch(
                    `/api/v1/members/${encodeURIComponent(revokeMemberTarget.id)}`,
                    {
                      method: 'DELETE',
                      headers: { authorization: `Bearer ${token}` },
                    },
                  );
                  if (!res.ok) {
                    const payload = await res.json().catch(() => null);
                    throw new Error(payload?.error?.message || uiT('Could not revoke member access.', '无法撤销成员访问权限。'));
                  }
                  setRevokeMemberTarget(null);
                  setNotice(uiT('Member access revoked. Historical records remain preserved.', '已撤销访问，历史记录保留。'));
                  void load();
                } catch (cause) {
                  setRevokeMemberError(cause instanceof Error ? cause.message : uiT('Could not revoke member access.', '无法撤销成员访问权限。'));
                } finally {
                  setRevokeMemberBusy(false);
                }
              }}
            >
              {revokeMemberBusy ? uiT('Revoking…', '正在撤销…') : uiT('Confirm revoke', '确认撤销')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {setupOpen && (
        <CustomerSetup
          onRestoreFocus={() => openerRef.current?.focus()}
          company={{ id: currentCompany.organization_id, name: companyName }}
          token={token}
          client={client}
          onClose={() => {
            setSetupOpen(false);
            void load();
          }}
          onWorkspaceCreated={() => {
            onWorkspaceCreated();
            void load();
          }}
        />
      )}
      {editor?.kind === 'units' && (
        <CompanyBrandedUnitsDialog
          token={token}
          organizationId={currentCompany.organization_id}
          organizationName={companyName}
          returnFocusTo={openerRef.current}
          onClose={() => { setEditor(null); void load(); }}
          onChanged={msg => { setNotice(msg); void load(); }}
        />
      )}
      {editor?.kind === 'topup' && (
        <TopupEditor
          token={token}
          editor={editor}
          onClose={() => setEditor(null)}
          onSaved={() => { setEditor(null); setNotice('Customer balance topped up.'); void load(); }}
        />
      )}
      {editor?.kind === 'grant' && (
        <GrantEditor
          token={token}
          editor={editor}
          onClose={() => { setEditor(null); void load(); }}
          onIssued={() => { setNotice('Noncash grant issuance confirmed. This is not a cash receipt.'); void load(); }}
        />
      )}
      {editor?.kind === 'history' && (
        <GrantHistory
          token={token}
          editor={editor}
          onClose={() => { setEditor(null); void load(); }}
          onOpen={prepared => setEditor({ ...editor, kind: 'grant', prepared })}
          onCorrect={gift => setEditor({ ...editor, kind: 'correction', gift })}
        />
      )}
      {editor?.kind === 'correction' && editor.gift && (
        <GiftCorrectionEditor
          token={token}
          editor={{ ...editor, gift: editor.gift }}
          onClose={() => { setEditor({ ...editor, kind: 'history' }); void load(); }}
          onCorrected={() => { setNotice('Noncash gift correction confirmed. No cash refund was recorded.'); void load(); }}
        />
      )}
      {editor?.kind === 'credit' && (
        <CreditEditor
          token={token}
          editor={editor}
          onClose={() => setEditor(null)}
          onSaved={() => { setEditor(null); setNotice('Credit policy saved.'); void load(); }}
        />
      )}
      <Dialog
        open={statusDialogOpen}
        onOpenChange={open => {
          if (!statusBusy) {
            setStatusDialogOpen(open);
            if (!open) setStatusError('');
          }
        }}
      >
        <DialogContent
          onCloseAutoFocus={event => {
            if (openerRef.current?.isConnected) {
              event.preventDefault();
              openerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {currentCompany.deactivated_at
                ? uiT('Reactivate customer account', '恢复客户服务')
                : uiT('Suspend customer account', '暂停客户服务')}
            </DialogTitle>
            <DialogDescription>
              {currentCompany.deactivated_at
                ? uiT(
                    'Restores API dispatch eligibility for this customer while preserving existing keys, balances, and audit history.',
                    '恢复该客户的新请求派发资格，原有密钥、余额与历史账目保持不变。',
                  )
                : uiT(
                    'Blocks all new API dispatches immediately across this organization. In-flight requests still settle normally, and financial ledgers are never deleted.',
                    '立即阻止该组织下所有 API 密钥的新派发；在途请求正常结算，财务账本与历史记录永久只读保留且不可删除。',
                  )}
            </DialogDescription>
          </DialogHeader>
          {!currentCompany.deactivated_at && (
            <div className="space-y-2">
              <Label htmlFor="customer-suspend-reason">{uiT('Reason (optional)', '暂停原因（选填）')}</Label>
              <Input
                id="customer-suspend-reason"
                maxLength={500}
                value={statusReason}
                disabled={statusBusy}
                placeholder={uiT('e.g. Account exit requested', '例如：客户申请停止合作 / 退出')}
                onChange={event => setStatusReason(event.target.value)}
              />
            </div>
          )}
          {statusError && (
            <Alert variant="destructive">
              <AlertDescription>{statusError}</AlertDescription>
            </Alert>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" disabled={statusBusy} onClick={() => setStatusDialogOpen(false)}>
              {uiT('Cancel')}
            </Button>
            <Button
              type="button"
              variant={currentCompany.deactivated_at ? 'default' : 'destructive'}
              disabled={statusBusy}
              onClick={() => {
                setStatusBusy(true);
                setStatusError('');
                const nextActive = Boolean(currentCompany.deactivated_at);
                void client
                  .setPlatformCustomerStatus(currentCompany.slug || currentCompany.organization_id, {
                    active: nextActive,
                    reason: nextActive ? null : statusReason.trim() || null,
                  })
                  .then(res => {
                    setStatusDialogOpen(false);
                    const pendingCount = (res.data.in_flight_reservations ?? 0) + (res.data.unsettled_attempts ?? 0);
                    setNotice(
                      nextActive
                        ? uiT('Customer reactivated.', '客户服务已恢复。')
                        : pendingCount > 0
                          ? uiF('Customer suspended. {0} in-flight/unsettled items remain for settlement.', [pendingCount])
                          : uiT('Customer suspended. New dispatches are blocked.', '客户已暂停，新调用已立即阻止。'),
                    );
                    void load();
                  })
                  .catch(cause => {
                    setStatusError(cause instanceof Error ? cause.message : uiT('Could not update customer status.', '无法更新客户状态。'));
                  })
                  .finally(() => setStatusBusy(false));
              }}
            >
              {statusBusy
                ? uiT('Updating…', '更新中…')
                : currentCompany.deactivated_at
                  ? uiT('Reactivate customer', '确认恢复')
                  : uiT('Suspend customer', '确认暂停')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      {/* Platform-admin Workspace Spending Limit Dialog (no workspace membership impersonation) */}
      <Dialog
        open={Boolean(limitTarget)}
        onOpenChange={open => {
          if (!limitBusy && !open) {
            setLimitTarget(null);
            setLimitError('');
          }
        }}
      >
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (openerRef.current?.isConnected) {
              event.preventDefault();
              openerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiT('Workspace spending limit', '设置工作空间限额')}</DialogTitle>
            <DialogDescription>
              {companyName} · {limitTarget?.name}
              {limitTarget?.slug ? ` (/${limitTarget.slug})` : ''} · {primaryAccount?.currency || platformCurrency || 'USD'}
            </DialogDescription>
          </DialogHeader>
          {limitLoading ? (
            <ListRowsSkeleton rows={2} label={uiT('Loading current limit…', '正在读取当前限额…')} />
          ) : (
            <form
              className="space-y-4"
              onKeyDown={blockInputEnterSubmit}
              onSubmit={async event => {
                event.preventDefault();
                if (!limitTarget || limitBusy) return;
                const activeCurrency = primaryAccount?.currency || platformCurrency || 'USD';
                let nanos: string;
                try {
                  if (!limitAmount.trim()) throw new Error();
                  const parsed = amountToNanos(limitAmount.trim(), true);
                  if (BigInt(parsed) < 0n) throw new Error();
                  nanos = parsed;
                  if (BigInt(nanos) < BigInt(limitMonthlySpend || '0')) {
                    setLimitError(
                      uiF('Monthly limit cannot be lower than the {0} already used this month.', [
                        money(limitMonthlySpend, activeCurrency),
                      ]),
                    );
                    return;
                  }
                } catch {
                  setLimitError(uiT('Enter a valid non-negative spending limit amount (e.g. 50.00).', '请输入有效的非负限额金额（例如 50.00）。'));
                  return;
                }
                setLimitBusy(true);
                setLimitError('');
                try {
                  const res = await fetch(
                    `/api/v1/admin/workspaces/${encodeURIComponent(limitTarget.id)}/limits/${encodeURIComponent(activeCurrency)}`,
                    {
                      method: 'PUT',
                      headers: {
                        authorization: `Bearer ${token}`,
                        'content-type': 'application/json',
                      },
                      body: JSON.stringify({
                        monthly_limit_nanos: nanos,
                        monthly_timezone: limitMonthlyTimezone || 'UTC',
                        expected_revision: limitRevision,
                      }),
                    },
                  );
                  const body = await res.json().catch(() => null);
                  if (!res.ok) {
                    const errType = typeof body?.error?.type === 'string' ? body.error.type : '';
                    if (errType === 'spending_limit_below_committed' || res.status === 402) {
                      throw new Error(
                        uiT(
                          'Monthly limit cannot be lower than the amount already used this month (including active reservations).',
                          '月度上限不能低于本月已用金额（含在途预留）。',
                        ),
                      );
                    }
                    throw new Error(
                      body?.error?.message
                        ? uiT(String(body.error.message))
                        : uiT('Could not update workspace spending limit.', '无法保存工作空间限额。'),
                    );
                  }
                  setLimitTarget(null);
                  setNotice(
                    uiF('Monthly workspace spending limit updated to {0}.', [money(nanos, activeCurrency)]),
                  );
                  void load();
                } catch (cause) {
                  setLimitError(
                    cause instanceof Error
                      ? uiT(cause.message)
                      : uiT('Could not update workspace spending limit.', '无法保存工作空间限额。'),
                  );
                } finally {
                  setLimitBusy(false);
                }
              }}
            >
              <div className="grid grid-cols-2 gap-3 rounded-lg bg-muted/40 p-3 text-sm">
                <div>
                  <p className="text-xs text-muted-foreground">{uiT('Current monthly limit', '当前月度上限')}</p>
                  <p className="font-medium tabular-nums">
                    {limitMonthlyCap !== null
                      ? money(limitMonthlyCap, primaryAccount?.currency || platformCurrency || 'USD')
                      : uiT('No monthly limit', '未设置月度上限')}
                  </p>
                </div>
                <div>
                  <p className="text-xs text-muted-foreground">{uiT('Used this month', '本月已用')}</p>
                  <p className="font-medium tabular-nums">
                    {money(limitMonthlySpend, primaryAccount?.currency || platformCurrency || 'USD')}
                  </p>
                </div>
                {limitMonthlyResetsAt && (
                  <div className="col-span-2 border-t border-border/50 pt-2 text-xs text-muted-foreground">
                    {uiF('Next monthly reset: {0} ({1})', [
                      formatCustomerDateTime(limitMonthlyResetsAt, locale, limitMonthlyTimezone),
                      limitMonthlyTimezone,
                    ])}
                  </div>
                )}
                {limitCurrentCap !== null && (
                  <div className="col-span-2 border-t border-border/50 pt-2 text-xs text-muted-foreground">
                    {uiF('Preserved cumulative cap: {0} · Total committed: {1}', [
                      money(limitCurrentCap, primaryAccount?.currency || platformCurrency || 'USD'),
                      money(limitCurrentSpend, primaryAccount?.currency || platformCurrency || 'USD'),
                    ])}
                  </div>
                )}
              </div>
              <div className="space-y-2">
                <Label htmlFor="admin-workspace-limit-amount">
                  {uiF('Monthly spending limit ({0})', [primaryAccount?.currency || platformCurrency || 'USD'])}
                </Label>
                <Input
                  id="admin-workspace-limit-amount"
                  inputMode="decimal"
                  required
                  disabled={limitBusy}
                  placeholder={uiT('e.g. 50.00', '例如 50.00')}
                  value={limitAmount}
                  onChange={e => { setLimitAmount(e.target.value); setLimitError(''); }}
                />
                <p className="text-xs text-muted-foreground">
                  {uiT(
                    'Measured in the workspace settlement currency; usage already recorded this month does not reset. Cannot be lowered below current-month usage.',
                    '以工作空间结算币种计，本月已用金额不会重置；不能低于本月已发生的消耗，且会保留既有累计上限约束。',
                  )}
                </p>
              </div>
              {limitError && (
                <Alert variant="destructive">
                  <AlertDescription>{limitError}</AlertDescription>
                </Alert>
              )}
              <DialogFooter>
                <Button type="button" variant="outline" disabled={limitBusy} onClick={() => setLimitTarget(null)}>
                  {uiT('Cancel')}
                </Button>
                <Button type="submit" disabled={limitBusy}>
                  {limitBusy ? uiT('Saving…', '保存中…') : uiT('Save limit', '保存限额')}
                </Button>
              </DialogFooter>
            </form>
          )}
        </DialogContent>
      </Dialog>

      {/* Non-member Platform Admin -> Workspace Owner Delegation Handoff Dialog */}
      <Dialog
        open={Boolean(delegateHandoffTarget)}
        onOpenChange={open => { if (!open) setDelegateHandoffTarget(null); }}
      >
        <DialogContent
          className="sm:max-w-lg"
          onCloseAutoFocus={event => {
            if (openerRef.current?.isConnected) {
              event.preventDefault();
              openerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiT('Hand off agent delegation to workspace owner', '交由工作空间负责人批准委托')}</DialogTitle>
            <DialogDescription>
              {uiT(
                'Agent delegation authorizes model calls charged to this customer and MUST be approved by an authorized member of the target workspace. Platform administrator access alone cannot approve agent calls for a customer workspace.',
                '委托 Agent 会授予该客户工作空间的模型调用权限，必须由目标工作空间有权成员本人批准；平台管理员身份不能越权代批客户调用。',
              )}
            </DialogDescription>
          </DialogHeader>
          {delegateHandoffTarget && (() => {
            const targetSlug = delegateHandoffTarget.slug || delegateHandoffTarget.id;
            const delegateUrl = `${window.location.origin}/connect?workspace=${encodeURIComponent(targetSlug)}`;
            return (
              <div className="space-y-3 text-sm">
                <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 rounded-lg bg-muted/40 p-3.5 text-xs">
                  <dt className="text-muted-foreground">{uiT('Customer', '客户')}</dt>
                  <dd className="font-medium text-foreground">{companyName}</dd>
                  <dt className="text-muted-foreground">{uiT('Target workspace', '目标工作空间')}</dt>
                  <dd className="font-medium text-foreground">{delegateHandoffTarget.name} (<span className="font-mono">/{targetSlug}</span>)</dd>
                  {currentCompany.owner?.email && (
                    <>
                      <dt className="text-muted-foreground">{uiT('Workspace owner', '负责人')}</dt>
                      <dd className="font-medium text-foreground">{currentCompany.owner.name} · {currentCompany.owner.email}</dd>
                    </>
                  )}
                </dl>
                <div className="space-y-1.5">
                  <Label>{uiT('Pinned workspace delegation link (share with workspace owner/admin)', '锁定目标工作空间的委托链接（交由负责人打开）')}</Label>
                  <code className="block break-all rounded-md border border-border/60 bg-background p-2.5 font-mono text-xs select-all">
                    {delegateUrl}
                  </code>
                  <p className="text-xs text-muted-foreground">
                    {uiT('Opening this link verifies membership in this exact workspace and refuses to fall back to any other billing workspace.', '负责人登录后会核验对该工作空间的成员权限，若无权将明确阻断，绝不会误切到本人的其他付费工作空间。')}
                  </p>
                </div>
                <DialogFooter className="flex-wrap gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => {
                      void navigator.clipboard.writeText(delegateUrl).then(() => {
                        setCopiedDelegateLink(true);
                        window.setTimeout(() => setCopiedDelegateLink(false), 1800);
                      }).catch(() => { /* clipboard unavailable; link remains selectable */ });
                    }}
                  >
                    {copiedDelegateLink ? <IconCheck size={14} aria-hidden="true" /> : <IconCopy size={14} aria-hidden="true" />}
                    <span>{copiedDelegateLink ? uiT('Copied', '已复制') : uiT('Copy delegation link', '复制委托链接')}</span>
                  </Button>
                  <Button type="button" onClick={() => setDelegateHandoffTarget(null)}>
                    {uiT('Done', '完成')}
                  </Button>
                </DialogFooter>
              </div>
            );
          })()}
        </DialogContent>
      </Dialog>

      <Dialog
        open={Boolean(workspaceStatusTarget)}
        onOpenChange={open => {
          if (!workspaceStatusBusy && !open) {
            setWorkspaceStatusTarget(null);
            setWorkspaceStatusError('');
          }
        }}
      >
        <DialogContent
          onCloseAutoFocus={event => {
            if (openerRef.current?.isConnected) {
              event.preventDefault();
              openerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {workspaceStatusTarget?.deactivated_at
                ? uiT('Reactivate workspace', '恢复工作空间')
                : uiT('Suspend workspace', '停用工作空间')}
            </DialogTitle>
            <DialogDescription>
              {workspaceStatusTarget?.deactivated_at
                ? uiT(
                    'Restores new API dispatches and delegated agent calls for this workspace without affecting sibling workspaces.',
                    '恢复该工作空间的新调用与委托 Agent 权限，其他工作空间不受影响。',
                  )
                : uiT(
                    'Blocks new calls for this workspace only, keeps sibling workspaces active, and preserves in-flight settlements and historical records.',
                    '阻止新调用，保留在途结算和历史凭证；同客户下的其他工作空间不受影响。',
                  )}
            </DialogDescription>
          </DialogHeader>
          {workspaceStatusTarget && !workspaceStatusTarget.deactivated_at && (
            <div className="space-y-2">
              <Label htmlFor="workspace-suspend-reason">{uiT('Reason (optional)', '停用原因（选填）')}</Label>
              <Input
                id="workspace-suspend-reason"
                maxLength={500}
                value={workspaceStatusReason}
                disabled={workspaceStatusBusy}
                placeholder={uiT('e.g. R&D environment retired', '例如：研发环境停用，运营空间继续保留')}
                onChange={event => setWorkspaceStatusReason(event.target.value)}
              />
            </div>
          )}
          {workspaceStatusError && (
            <Alert variant="destructive">
              <AlertDescription>{workspaceStatusError}</AlertDescription>
            </Alert>
          )}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={workspaceStatusBusy}
              onClick={() => setWorkspaceStatusTarget(null)}
            >
              {uiT('Cancel')}
            </Button>
            <Button
              type="button"
              variant={workspaceStatusTarget?.deactivated_at ? 'default' : 'destructive'}
              disabled={workspaceStatusBusy || !workspaceStatusTarget}
              onClick={() => {
                if (!workspaceStatusTarget) return;
                setWorkspaceStatusBusy(true);
                setWorkspaceStatusError('');
                const nextActive = Boolean(workspaceStatusTarget.deactivated_at);
                void client
                  .setWorkspaceStatus(workspaceStatusTarget.slug || workspaceStatusTarget.id, {
                    active: nextActive,
                    reason: nextActive ? null : workspaceStatusReason.trim() || null,
                  })
                  .then(res => {
                    setWorkspaceStatusTarget(null);
                    const pendingCount = (res.data.in_flight_reservations ?? 0) + (res.data.unsettled_attempts ?? 0);
                    setNotice(
                      nextActive
                        ? uiT('Workspace reactivated.', '工作空间已恢复。')
                        : pendingCount > 0
                          ? uiF('New calls stopped. {0} in-flight/unsettled items remain for settlement.', [pendingCount])
                          : uiT('New calls stopped.', '已停止新调用。'),
                    );
                    onWorkspaceCreated();
                    void load();
                  })
                  .catch(cause => {
                    setWorkspaceStatusError(
                      cause instanceof Error
                        ? cause.message
                        : uiT('Could not update workspace status.', '无法更新工作空间状态。'),
                    );
                  })
                  .finally(() => setWorkspaceStatusBusy(false));
              }}
            >
              {workspaceStatusBusy
                ? uiT('Updating…', '更新中…')
                : workspaceStatusTarget?.deactivated_at
                  ? uiT('Confirm reactivation', '确认恢复')
                  : uiT('Confirm suspension', '确认停用')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
