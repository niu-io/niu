import { useEffect, useRef, useState } from 'react';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { IconAlertTriangle, IconKey, IconSparkles, IconTopologyStar as Network } from "@tabler/icons-react";
import { Link, useNavigate, useParams, type LoaderFunctionArgs } from 'react-router';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import PageHeader from '@/components/PageHeader';
import ConnectPrompt from '@/components/ConnectPrompt';
import GatewayActivity from '@/features/executions/components/GatewayActivity';
import { QuickKeyDialog, useQuickKeyProvisioner } from '@/features/generations/QuickKeyDialog';
import { WorkspaceFundingBanner } from '@/components/WorkspaceFundingBanner';
import OverviewQuickStart from './components/OverviewQuickStart';
import AgentConnection from '@/shell/AgentConnection';
import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { money } from '@/lib/money';
import { fetchQuery, peekQuery } from '@/lib/query-cache';
import { loadCriticalRouteEndpoint, routeShouldRevalidate, useOptionalRouteLoaderData } from '@/lib/route-data';
import { useDashboardContext } from '@/shell/dashboard-context';
import { usePaymentReadiness } from '@/shell/payment-readiness';
import { usePlatformCurrency } from '@/shell/platform-currency';
import type { RouteHandle } from '@/shell/router-context';
import { useLocale } from '@/shell/ui-locale';

type OverviewOrgAccount = {
  currency: string;
  available_nanos: string;
  balance_nanos?: string;
  unlimited_credit?: boolean;
};

export const handle: RouteHandle = {
  destination: 'Workspace',
  navTo: '.',
  title: { en: 'Overview', zh: '概览' },
};

export function clientLoader(args: LoaderFunctionArgs) {
  return loadCriticalRouteEndpoint(args, ({ workspace }) => ({
    endpoint: workspace
      ? `/api/v1/workspaces/${workspace.id}/requests?limit=10`
      : null,
  }));
}

export const shouldRevalidate = routeShouldRevalidate;

export default function OverviewRoute() {
  const { t: uiT } = useUILocale();
  useOptionalRouteLoaderData();
  const { t } = useLocale();
  const navigate = useNavigate();
  const { token, workspace, models, modelsLoading = false, session, rememberChatKey, reloadWorkspaces } = useDashboardContext();
  const { currency: platformCurrency } = usePlatformCurrency();
  const canManagePlatform = Boolean(session?.permissions?.platform_admin || (session?.kind === 'installation' && session?.permissions?.manage_operators !== false));
  const canWrite = session?.permissions.write === true;
  const { workspace: workspaceSegment } = useParams();
  const currentWorkspaceSegment = workspaceSegment || workspace?.slug || workspace?.route_slug || 'default';
  const workspaceRoot = `/workspaces/${encodeURIComponent(currentWorkspaceSegment)}`;
  const modelsHref = `${workspaceRoot}/models`;
  const chatSearch = new URLSearchParams({ new: '1' });
  if (workspaceSegment || workspace) chatSearch.set('workspace', currentWorkspaceSegment);
  const generationsTarget = `/generations?${chatSearch}`;
  const scope = workspace ? { organizationId: workspace.organization_id, projectId: workspace.id } : null;
  const authorityKey = session
    ? `${session.kind}:${canManagePlatform ? 'p' : 'c'}:${session.profile?.email ?? ''}`
    : '';
  const paymentReadiness = usePaymentReadiness(token ?? '', workspace?.organization_id ?? null, authorityKey);
  const fundingBlocked = paymentReadiness.status === 'blocked';
  const catalogPending = Boolean(modelsLoading && models.length === 0);
  const needsApiKey = models.length > 0 && workspace?.active_key_count === 0;
  const [quickKeyOpen, setQuickKeyOpen] = useState(false);
  const quickKeyTriggerRef = useRef<HTMLButtonElement>(null);
  const quickKey = useQuickKeyProvisioner();

  const balancePath = token && workspace?.organization_id
    ? `/api/v1/organizations/${encodeURIComponent(workspace.organization_id)}/billing/balance`
    : null;
  const cachedBalance = balancePath
    ? peekQuery<{ data: OverviewOrgAccount[] }>(token, balancePath)?.data ?? null
    : null;
  const [orgAccounts, setOrgAccounts] = useState<OverviewOrgAccount[] | null>(() => cachedBalance);

  useEffect(() => {
    if (!token || !balancePath) {
      setOrgAccounts(null);
      return;
    }
    const cached = peekQuery<{ data: OverviewOrgAccount[] }>(token, balancePath)?.data ?? null;
    if (cached) setOrgAccounts(cached);
    const controller = new AbortController();
    void fetchQuery<{ data: OverviewOrgAccount[] }>(
      token,
      balancePath,
      async signal => {
        const res = await fetch(balancePath, {
          signal,
          headers: { authorization: `Bearer ${token}` },
        });
        if (!res.ok) throw new Error('balance unavailable');
        return (await res.json()) as { data: OverviewOrgAccount[] };
      },
      { signal: controller.signal, force: paymentReadiness.status === 'ready' },
    )
      .then(result => {
        if (!controller.signal.aborted && Array.isArray(result?.data)) {
          setOrgAccounts(result.data);
        }
      })
      .catch(() => {
        // Non-critical summary tile; falls back cleanly without breaking Overview.
      });
    return () => controller.abort();
  }, [token, balancePath, paymentReadiness.status]);

  const primaryAccount = orgAccounts
    ? (platformCurrency ? orgAccounts.find(account => account.currency === platformCurrency) : undefined) ?? orgAccounts[0] ?? null
    : null;
  const primaryBalanceLabel = primaryAccount
    ? primaryAccount.unlimited_credit
      ? t('Unlimited credit', '无限授信')
      : money(primaryAccount.available_nanos, primaryAccount.currency)
    : orgAccounts !== null
      ? t('No balance yet', '暂无余额')
      : null;

  async function handleQuickCreateAndOpen() {
    if (!token || !workspace) return;
    const created = await quickKey.run({
      token,
      organizationId: workspace.organization_id,
      workspaceId: workspace.id,
      rememberChatKey,
      reloadWorkspaces,
    });
    if (!created) return;
    setQuickKeyOpen(false);
    const nextSearch = new URLSearchParams(chatSearch);
    nextSearch.set('key', created.slug || created.id);
    navigate(`/generations?${nextSearch}`);
  }

  const emptyState = <OverviewQuickStart />;
  return <>
    <PageHeader title={t('Overview', '概览')} action={token && !catalogPending && <div className="overview-primary-actions flex flex-wrap items-center gap-2"><AgentConnection variant="outline" className="header-icon-action" label={t('Connect agent', '接入 Agent')} workspaceSlug={currentWorkspaceSegment} />{models.length
      ? needsApiKey
        ? canWrite
          ? <Button ref={quickKeyTriggerRef} type="button" className="header-icon-action" aria-label={t('Create API key', '创建 API 密钥')} title={t('Create API key', '创建 API 密钥')} onClick={() => { quickKey.setError(''); setQuickKeyOpen(true); }}><IconKey aria-hidden="true" /><span>{t('Create key', '创建密钥')}</span></Button>
          : <Button asChild variant="outline"><Link to={`${workspaceRoot}/keys`} className="header-icon-action"><IconKey aria-hidden="true" /><span>{t('Keys', '密钥')}</span></Link></Button>
        : <Button asChild><Link to={generationsTarget} className="header-icon-action" aria-label={t('Open Generations', '开始生成')} title={t('Open Generations', '开始生成')}><IconSparkles aria-hidden="true" /><span>{t('Open Generations', '开始生成')}</span></Link></Button>
      : canManagePlatform
        ? <Button asChild><Link to="/admin" className="header-icon-action" aria-label={t('Admin setup', '进入管理后台')} title={t('Admin setup', '进入管理后台')}><Network aria-hidden="true" /><span>{t('Admin setup', '进入管理后台')}</span></Link></Button>
        : <Button asChild><Link to={modelsHref} className="header-icon-action" aria-label={t('Browse models', '浏览模型')} title={t('Browse models', '浏览模型')}><Network aria-hidden="true" /><span>{t('Browse models', '浏览模型')}</span></Link></Button>}</div>} />

    {token && workspace?.deactivated_at && (
      <Alert variant="destructive" className="mb-5" data-testid="overview-workspace-suspended-alert">
        <IconAlertTriangle size={16} aria-hidden="true" />
        <AlertTitle>{t('This workspace is suspended', '该工作空间已停用')}</AlertTitle>
        <AlertDescription>
          {t(
            'New calls are blocked for this workspace. Sibling workspaces remain active, in-flight settlements complete normally, and history remains readable.',
            '该工作空间的新调用已停止；同组织下的其他工作空间不受影响，在途结算与历史凭证保持完整可查。',
          )}
          {workspace.deactivated_reason ? ` (${workspace.deactivated_reason})` : ''}
        </AlertDescription>
      </Alert>
    )}
    {token && workspace && <WorkspaceFundingBanner organizationId={workspace.organization_id} className="mb-5" />}

    {token && workspace && (
      <section aria-label={t('Workspace status', '工作空间状态')} className="mb-5 grid gap-3 sm:grid-cols-3">
        <Link to={modelsHref} className="flex items-center justify-between gap-3 rounded-[var(--radius-panel)] bg-card px-4 py-3.5 transition-colors hover:bg-accent/50">
          <div className="min-w-0">
            <p className="text-xs text-muted-foreground">
              {fundingBlocked
                ? t('Catalog models (funding needed)', '目录模型（待入账后可调用）')
                : t('Available models', '可用模型')}
            </p>
            <p className="mt-1 text-lg font-semibold tabular-nums" aria-busy={catalogPending || undefined}>
              {catalogPending ? '—' : models.length}
            </p>
          </div>
          <span className="text-xs text-muted-foreground">{t('Browse', '查看')} →</span>
        </Link>
        <Link to={`${workspaceRoot}/keys`} className="flex items-center justify-between gap-3 rounded-[var(--radius-panel)] bg-card px-4 py-3.5 transition-colors hover:bg-accent/50">
          <div className="min-w-0">
            <p className="text-xs text-muted-foreground">{t('Active API keys', '有效 API 密钥')}</p>
            <p className="mt-1 text-lg font-semibold tabular-nums">{workspace.active_key_count ?? 0}</p>
          </div>
          <span className="text-xs text-muted-foreground">{t('Manage', '管理')} →</span>
        </Link>
        <Link to={`${workspaceRoot}/billing`} className="flex items-center justify-between gap-3 rounded-[var(--radius-panel)] bg-card px-4 py-3.5 transition-colors hover:bg-accent/50" data-testid="overview-balance-tile">
          <div className="min-w-0">
            <p className="text-xs text-muted-foreground">{primaryBalanceLabel ? t('Available balance', '可用余额') : t('Credits & billing', '额度与账单')}</p>
            {primaryBalanceLabel ? (
              <p className="mt-1 truncate text-lg font-semibold tabular-nums text-foreground" title={primaryBalanceLabel}>
                {primaryBalanceLabel}
              </p>
            ) : (
              <p className="mt-1 text-sm font-medium text-foreground">{t('Balance, top-ups & rates', '余额、充值与费率')}</p>
            )}
          </div>
          <span className="shrink-0 text-xs text-muted-foreground">{t('Open', '查看')} →</span>
        </Link>
      </section>
    )}

    <QuickKeyDialog
      open={quickKeyOpen}
      onOpenChange={setQuickKeyOpen}
      mode="setup"
      canWrite={canWrite}
      workspaceRoot={workspaceRoot}
      returnTo={generationsTarget}
      busy={quickKey.busy}
      error={quickKey.error}
      onQuickCreate={() => void handleQuickCreateAndOpen()}
      triggerRef={quickKeyTriggerRef}
    />

    <section className="cost-workbench" aria-label={uiT("Recent gateway requests")}>
      {token ? <GatewayActivity compact emptyState={emptyState} workspaceRoute={workspaceRoot} hideBillingLink={false} key={`${token}:${workspace?.id ?? ''}`} token={token} models={models.map(model => model.id)} initialScope={scope} /> : <div className="cost-connect panel">
        <ConnectPrompt />
      </div>}
    </section>
  </>;
}
