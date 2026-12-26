import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import {
  IconAlertTriangle,
  IconCheck,
  IconClock,
  IconRefresh,
  IconSparkles,
} from '@tabler/icons-react';
import type { PlatformRegistrationQueuePage, ProviderServiceDescriptor } from '@niu-io/sdk';
import type { PlatformConnectionIncident } from '@niu-io/sdk/admin';
import PageHeader from '@/components/PageHeader';
import { TableSkeleton } from '@/components/PageSkeletons';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { loadIncidents } from '@/features/incidents/api';
import { cachedGet, peekCachedGet } from '@/features/providers/api';
import ProviderConnectDialog from '@/features/providers/components/ProviderConnectDialog';
import ProviderMark from '@/features/providers/components/ProviderMark';
import { providerPreset, type ProviderPreset } from '@/features/providers/provider-presets';
import { replacementHref, type ProviderSetup } from '@/features/providers/provider-setup';
import { money as formatMoney } from '@/lib/money';
import { invalidateForMutation } from '@/lib/query-cache';
import { useDashboardContext } from '@/shell/dashboard-context';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { readLocale, useLocale } from '@/shell/ui-locale';

type ProviderSummary = ProviderSetup & {
  id: string;
  slug?: string;
  name: string;
};

type OverviewTodayRequests = {
  total_requests: number;
  direct_completed: number;
  auto_failover: number;
  not_executed: number;
  pending_verification: number;
  raw_attempts: number;
};

type OverviewRecentRequest = {
  reference: string;
  attempt_id?: string;
  created_at: string;
  customer_name: string;
  customer_slug: string;
  workspace_name: string;
  workspace_slug: string;
  model_alias: string;
  provider_name: string | null;
  provider_slug: string | null;
  attempt_count: number;
  outcome: 'direct_completed' | 'auto_failover' | 'not_executed' | 'pending_verification';
  prompt_tokens: number | null;
  completion_tokens: number | null;
  customer_charge_nanos: string;
  customer_charge_currency: string | null;
  provider_cost_nanos: string;
  provider_cost_currency: string | null;
  settlement_certainty: string;
};

type MissingAgreementCredential = {
  provider_id: string;
  provider_slug: string;
  provider_name: string;
  vendor_id: string;
  vendor_revision: number;
  key_alias: string | null;
  short_label: string | null;
  key_last4: string | null;
  model_count: number;
  models: string[];
};

type AwaitingOfficialCredential = {
  provider_id: string;
  provider_slug: string;
  provider_name: string;
  vendor_id: string;
  key_alias: string | null;
  short_label: string | null;
  key_last4: string | null;
  model_count: number;
  next_check_at: string | null;
};

type ActiveOnboardingJobItem = {
  job_id: string;
  provider_id: string | null;
  provider_slug: string | null;
  provider_name: string | null;
  vendor_id: string;
  key_alias: string | null;
  short_label: string | null;
  key_last4: string | null;
  job_kind: string;
  status: string;
  phase: string;
  discovered_count: number;
  ready_count: number;
  error_code: string | null;
  next_retry_at: string | null;
  updated_at: string;
};

type PlatformOverviewData = {
  timezone: string;
  window_start: string;
  window_end: string;
  today_requests: OverviewTodayRequests;
  recent_requests: OverviewRecentRequest[];
  pending_reconciliation_count: number;
  missing_agreement_credentials: MissingAgreementCredential[];
  awaiting_official_pricing_credentials: AwaitingOfficialCredential[];
  active_onboarding_jobs: ActiveOnboardingJobItem[];
};

type IncidentMonitorState = {
  items: PlatformConnectionIncident[];
  checked: boolean;
  error: boolean;
  checkedAtMs: number | null;
};

type DecisionItem = {
  id: string;
  title: string;
  detail: string;
  actionLabel: string;
  to: string;
};

const FALLBACK_GOOGLE_PRESET: ProviderPreset = {
  id: 'google',
  name: 'Google AI Studio',
  adapter: 'gemini',
  apiBase: 'https://generativelanguage.googleapis.com/v1beta',
  website: 'https://aistudio.google.com/apikey',
  integration: 'google',
  searchAliases: ['google', 'gemini', 'ai studio', '谷歌'],
};

function formatLocalTime(iso: string | null | undefined, locale: string): string {
  if (!iso) return '—';
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) return iso;
  return new Intl.DateTimeFormat(locale, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  }).format(parsed);
}

function formatCredentialName(
  item: {
    key_alias?: string | null;
    short_label?: string | null;
    key_last4?: string | null;
  },
  fallbackLabel: string,
): string {
  const parts: string[] = [];
  if (item.key_alias?.trim()) parts.push(item.key_alias.trim());
  else if (item.short_label?.trim()) parts.push(item.short_label.trim());
  if (item.key_last4?.trim()) parts.push(`…${item.key_last4.trim()}`);
  return parts.join(' · ') || fallbackLabel;
}

export default function AdminOverviewPage() {
  const navigate = useNavigate();
  const { token } = useDashboardContext();
  const { currency, ready: currencyReady, failed: currencyFailed, reload: reloadCurrency } = usePlatformCurrency();
  const { t, format } = useLocale();
  const locale = readLocale() === 'zh-CN' ? 'zh-CN' : 'en-US';

  const localTimeZone = useMemo(() => {
    try {
      return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
    } catch {
      return 'UTC';
    }
  }, []);
  const overviewPath = `/api/v1/admin/overview?timezone=${encodeURIComponent(localTimeZone)}`;
  const cachedProviders = token ? peekCachedGet<{ data: ProviderSummary[] }>(token, '/api/v1/admin/providers')?.data : undefined;
  const cachedOverview = token ? peekCachedGet<{ data: PlatformOverviewData }>(token, overviewPath)?.data : undefined;
  const cachedRegs = token ? peekCachedGet<PlatformRegistrationQueuePage>(token, '/api/v1/admin/registrations?status=pending&limit=1')?.counts?.pending : undefined;

  const [providers, setProviders] = useState<ProviderSummary[] | null>(() => Array.isArray(cachedProviders) ? cachedProviders : null);
  const [providersError, setProvidersError] = useState(false);
  const [overview, setOverview] = useState<PlatformOverviewData | null>(() => cachedOverview ?? null);
  const [overviewError, setOverviewError] = useState(false);
  const [pendingRegistrations, setPendingRegistrations] = useState<number>(() => cachedRegs ?? 0);
  const [registrationsError, setRegistrationsError] = useState(false);
  const [googlePreset, setGooglePreset] = useState<ProviderPreset>(FALLBACK_GOOGLE_PRESET);
  const [connectOpen, setConnectOpen] = useState(false);
  const [loading, setLoading] = useState(() => Boolean(token && !(Array.isArray(cachedProviders) && cachedOverview)));
  const overviewRequestRef = useRef<AbortController | null>(null);
  const refreshIncidentsRef = useRef<(() => void) | null>(null);
  const [incidentMonitor, setIncidentMonitor] = useState<IncidentMonitorState>({
    items: [],
    checked: false,
    error: false,
    checkedAtMs: null,
  });

  const loadAll = useCallback(async (signal: AbortSignal, force = false) => {
    if (force || !(peekCachedGet(token, '/api/v1/admin/providers') && peekCachedGet(token, overviewPath))) {
      setLoading(true);
    }
    const [providersRes, overviewRes, registrationsRes, presetsRes] = await Promise.allSettled([
      cachedGet<{ data: ProviderSummary[] }>(token, '/api/v1/admin/providers', { signal, force }),
      cachedGet<{ data: PlatformOverviewData }>(token, overviewPath, { signal, force }),
      cachedGet<PlatformRegistrationQueuePage>(token, '/api/v1/admin/registrations?status=pending&limit=1', { signal, force }),
      cachedGet<{ data: ProviderServiceDescriptor[] }>(token, '/api/v1/admin/providers/presets', { signal, force }),
    ]);
    if (signal.aborted) return;

    if (providersRes.status === 'fulfilled' && Array.isArray(providersRes.value?.data)) {
      setProviders(providersRes.value.data);
      setProvidersError(false);
    } else {
      setProviders(null);
      setProvidersError(true);
    }

    if (overviewRes.status === 'fulfilled' && overviewRes.value?.data) {
      setOverview(overviewRes.value.data);
      setOverviewError(false);
    } else {
      setOverview(null);
      setOverviewError(true);
    }

    if (registrationsRes.status === 'fulfilled' && registrationsRes.value?.counts) {
      setPendingRegistrations(registrationsRes.value.counts.pending);
      setRegistrationsError(false);
    } else {
      setRegistrationsError(true);
    }

    if (presetsRes.status === 'fulfilled' && Array.isArray(presetsRes.value?.data)) {
      const found = presetsRes.value.data.find(item => item.id === 'google');
      if (found) setGooglePreset(providerPreset(found));
    }

    setLoading(false);
  }, [token, overviewPath]);

  const triggerOverviewLoad = useCallback((force = false) => {
    if (!token) return;
    overviewRequestRef.current?.abort();
    const controller = new AbortController();
    overviewRequestRef.current = controller;
    void loadAll(controller.signal, force);
  }, [token, loadAll]);

  useEffect(() => {
    triggerOverviewLoad(false);
    return () => overviewRequestRef.current?.abort();
  }, [triggerOverviewLoad]);

  // Single unified active-incident monitor (only meaningful once at least one Provider exists).
  const hasConnectedProviders = Boolean(providers && providers.length > 0);
  useEffect(() => {
    if (!token || !hasConnectedProviders) return;
    const controller = new AbortController();
    let pending = false;
    let errored = false;
    let retryTimer: number | undefined;

    function scheduleNext(delayMs: number) {
      window.clearTimeout(retryTimer);
      if (!controller.signal.aborted) {
        retryTimer = window.setTimeout(() => void refreshIncidents(), delayMs);
      }
    }

    async function refreshIncidents() {
      if (pending || controller.signal.aborted) return;
      pending = true;
      try {
        const page = await loadIncidents(token, 'active', controller.signal);
        if (!controller.signal.aborted) {
          errored = false;
          setIncidentMonitor({
            items: page.data,
            checked: true,
            error: false,
            checkedAtMs: Date.now(),
          });
          scheduleNext(30_000);
        }
      } catch {
        if (!controller.signal.aborted) {
          errored = true;
          setIncidentMonitor(current => ({
            ...current,
            checked: true,
            error: true,
          }));
          scheduleNext(5_000);
        }
      } finally {
        pending = false;
      }
    }

    function handleWake() {
      if (document.visibilityState === 'hidden') return;
      if (errored || !pending) void refreshIncidents();
    }

    refreshIncidentsRef.current = () => {
      void refreshIncidents();
    };
    void refreshIncidents();
    window.addEventListener('online', handleWake);
    window.addEventListener('focus', handleWake);
    document.addEventListener('visibilitychange', handleWake);
    return () => {
      refreshIncidentsRef.current = null;
      controller.abort();
      window.clearTimeout(retryTimer);
      window.removeEventListener('online', handleWake);
      window.removeEventListener('focus', handleWake);
      document.removeEventListener('visibilitychange', handleWake);
    };
  }, [token, hasConnectedProviders]);

  function refreshAll() {
    reloadCurrency();
    triggerOverviewLoad();
    refreshIncidentsRef.current?.();
  }

  const decisions: DecisionItem[] = [];
  if (hasConnectedProviders) {
    if (currencyReady !== false && !currency && !currencyFailed) {
      decisions.push({
        id: 'decision-currency',
        title: t('Set platform currency', '设置平台结算币种'),
        detail: t(
          'Required before publishing customer prices or verifying payment gateways.',
          '发布客户售价或验证收款方式前需先确定一次性的平台币种。',
        ),
        actionLabel: t('Set currency', '设置币种'),
        to: '/admin/settings',
      });
    }
    for (const item of overview?.missing_agreement_credentials ?? []) {
      const credLabel = formatCredentialName(item, t('API key', 'API 密钥'));
      const modelPreview = item.models.slice(0, 2).join(', ');
      decisions.push({
        id: `decision-agreement-${item.vendor_id}`,
        title: format('{0} ({1}) needs procurement terms', [item.provider_name, credLabel]),
        detail: modelPreview
          ? format('{0} discovered models awaiting purchase agreement ({1})', [item.model_count, modelPreview])
          : format('{0} discovered models awaiting purchase agreement.', [item.model_count]),
        actionLabel: t('Review models and costs', '查看模型与成本'),
        to: `/admin/providers/${encodeURIComponent(item.provider_slug || item.provider_id)}/models?scope=1&key=${encodeURIComponent(item.short_label ?? '')}`,
      });
    }
    if (pendingRegistrations > 0) {
      decisions.push({
        id: 'decision-registrations',
        title: format('{0} registration requests awaiting approval', [pendingRegistrations]),
        detail: t('Review applicant details and decide whether to approve access.', '核对申请人信息并决定是否批准开通。'),
        actionLabel: t('Review requests', '前往审批'),
        to: '/admin/customers?tab=registrations',
      });
    } else if (registrationsError) {
      decisions.push({
        id: 'decision-registrations-error',
        title: t('Could not check pending registration requests', '无法检查待审批注册申请'),
        detail: t('Open the registrations queue to confirm there are no waiting applicants.', '请打开注册审批列表确认是否有待处理申请。'),
        actionLabel: t('Open queue', '查看审批队列'),
        to: '/admin/customers?tab=registrations',
      });
    }
    for (const job of overview?.active_onboarding_jobs ?? []) {
      if (job.status === 'waiting_confirmation') {
        const providerSlug = job.provider_slug;
        const keyLabel = formatCredentialName(job, t('API key', 'API 密钥'));
        decisions.push({
          id: `decision-rotate-${job.job_id}`,
          title: format('{0} key replacement awaits confirmation', [job.provider_name ? `${job.provider_name} · ${keyLabel}` : keyLabel]),
          detail: t(
            'The replacement key has different model coverage or account scope. Confirm before switching.',
            '待切换的新密钥在模型覆盖或账户范围上存在变化，需要您确认后才会生效。',
          ),
          actionLabel: t('Review replacement', '核对换钥'),
          to: providerSlug ? replacementHref(providerSlug, job.short_label) : '/admin/providers',
        });
      }
    }
  }

  const today = overview?.today_requests;
  const totalToday = today?.total_requests ?? 0;
  const directToday = today?.direct_completed ?? 0;
  const failoverToday = today?.auto_failover ?? 0;
  const otherToday = (today?.not_executed ?? 0) + (today?.pending_verification ?? 0);
  const directPct = totalToday > 0 ? Math.round((directToday / totalToday) * 100) : 0;
  const failoverPct = totalToday > 0 ? Math.round((failoverToday / totalToday) * 100) : 0;
  const otherPct = totalToday > 0 ? Math.max(0, 100 - directPct - failoverPct) : 0;

  const uniqueIncidentModels = new Set(incidentMonitor.items.map(item => item.model)).size;
  const lastIncidentCheckedLabel = incidentMonitor.checkedAtMs
    ? new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit', second: '2-digit' }).format(
        new Date(incidentMonitor.checkedAtMs),
      )
    : null;

  const automaticJobs = (overview?.active_onboarding_jobs ?? []).filter(
    j => j.status === 'queued' || j.status === 'running',
  );
  const awaitingOfficial = overview?.awaiting_official_pricing_credentials ?? [];
  const pendingReconciliation = overview?.pending_reconciliation_count ?? 0;

  const outcomeLabel = (outcome: OverviewRecentRequest['outcome']) => {
    switch (outcome) {
      case 'direct_completed':
        return { label: t('Direct completed', '直接完成'), variant: 'secondary' as const };
      case 'auto_failover':
        return { label: t('Auto failover', '自动接手'), variant: 'outline' as const };
      case 'not_executed':
        return { label: t('Not executed', '未执行'), variant: 'outline' as const };
      default:
        return { label: t('Pending verification', '待核实'), variant: 'outline' as const };
    }
  };

  return (
    <section className="w-full min-w-0 space-y-8" aria-label={t('Overview', '总览')}>
      {connectOpen && (
        <ProviderConnectDialog
          preset={googlePreset}
          onClose={() => setConnectOpen(false)}
          onSaved={() => {
            invalidateForMutation(token, '/api/v1/admin/providers', 'POST');
            window.dispatchEvent(new Event('niu:provider-profile-updated'));
            triggerOverviewLoad();
            refreshIncidentsRef.current?.();
          }}
        />
      )}

      <PageHeader
        title={t('Overview', '总览')}
        action={
          hasConnectedProviders ? (
            <Button type="button" variant="ghost" size="sm" onClick={refreshAll} disabled={loading}>
              <IconRefresh className="size-4" aria-hidden="true" />
              <span>{t('Refresh', '刷新')}</span>
            </Button>
          ) : undefined
        }
      />

      {loading && providers === null ? (
        <TableSkeleton columns={3} rows={4} label={t('Loading overview…', '正在加载总览…')} />
      ) : providersError ? (
        <Alert variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
            <span>{t('Could not load Provider connections.', '暂时无法读取供应商连接状态。')}</span>
            <Button type="button" variant="outline" size="sm" onClick={refreshAll}>
              {t('Retry', '重试')}
            </Button>
          </AlertDescription>
        </Alert>
      ) : !hasConnectedProviders ? (
        /* First-use entry: ONE focused action to connect Google AI Studio, zero checklist noise. */
        <div className="space-y-6 py-2">
          <div className="space-y-2">
            <h2 className="text-xl font-semibold tracking-tight text-foreground">
              {t('Connect your first provider', '接入第一家供应商')}
            </h2>
            <p className="max-w-xl text-sm leading-relaxed text-muted-foreground">
              {t(
                'Paste an API key to discover models, check official pricing, and start serving traffic.',
                '粘贴 API 密钥即可自动发现模型、核对官方报价并准备好对外服务。',
              )}
            </p>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-4 border-y border-border/75 py-5">
            <div className="flex min-w-0 items-center gap-3.5">
              <ProviderMark preset={googlePreset} />
              <div className="min-w-0 space-y-0.5">
                <div className="text-[15px] font-semibold text-foreground">{googlePreset.name}</div>
                <p className="text-sm text-muted-foreground">
                  {t(
                    'Official Gemini API · Automatic official pricing and bounded verification',
                    '官方 Gemini 接口 · 自动核对官方公开报价与受限实测',
                  )}
                </p>
              </div>
            </div>
            <Button type="button" onClick={() => setConnectOpen(true)}>
              <IconSparkles className="size-4" aria-hidden="true" />
              <span>{t('Connect Google AI Studio', '接入 Google AI Studio')}</span>
            </Button>
          </div>

          <p className="text-sm text-muted-foreground">
            <Link to="/admin/providers" className="underline underline-offset-4 hover:text-foreground">
              {t('Or choose another provider or custom endpoint', '或选择其他供应商及自定义接口')}
            </Link>
          </p>
        </div>
      ) : (
        /* Active platform overview: Today's requests -> Needs your decision -> Platform handling -> Recent requests */
        <div className="space-y-9">
          {/* 1. Today's requests (deduplicated by logical operation_id) */}
          <section className="space-y-4" aria-labelledby="overview-today-heading">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <div className="space-y-1">
                <h2 id="overview-today-heading" className="text-sm font-medium text-muted-foreground">
                  {t("Today's requests", '今日请求')}
                </h2>
                <div className="flex flex-wrap items-baseline gap-3">
                  <span className="text-3xl font-semibold tracking-tight tabular-nums text-foreground">
                    {overviewError ? '—' : totalToday.toLocaleString(locale)}
                  </span>
                  {today && today.raw_attempts > totalToday && (
                    <span className="text-xs text-muted-foreground tabular-nums">
                      {format('{0} upstream attempts deduplicated', [today.raw_attempts])}
                    </span>
                  )}
                </div>
              </div>
              <Link
                to="/admin/requests"
                className="text-sm text-muted-foreground hover:text-foreground"
              >
                {t('View request logs', '查看请求明细')}
              </Link>
            </div>

            {overviewError ? (
              <p className="text-sm text-muted-foreground">
                {t('Could not load today’s request summary right now.', '暂时无法读取今日请求汇总。')}
              </p>
            ) : (
              <div className="space-y-2.5">
                <div
                  className="flex h-2.5 w-full overflow-hidden rounded-full bg-muted"
                  role="img"
                  aria-label={format('Direct completed {0}, auto failover {1}, not executed or pending {2}', [
                    directToday,
                    failoverToday,
                    otherToday,
                  ])}
                >
                  {totalToday > 0 && directPct > 0 && (
                    <div className="h-full bg-primary transition-all" style={{ width: `${directPct}%` }} />
                  )}
                  {totalToday > 0 && failoverPct > 0 && (
                    <div className="h-full bg-amber-500 transition-all" style={{ width: `${failoverPct}%` }} />
                  )}
                  {totalToday > 0 && otherPct > 0 && (
                    <div className="h-full bg-muted-foreground/45 transition-all" style={{ width: `${otherPct}%` }} />
                  )}
                </div>

                <div className="flex flex-wrap items-center gap-x-6 gap-y-2 text-sm">
                  <span className="inline-flex items-center gap-2">
                    <span className="size-2 rounded-full bg-primary" aria-hidden="true" />
                    <span className="text-muted-foreground">{t('Direct completed', '直接完成')}</span>
                    <strong className="font-medium tabular-nums text-foreground">{directToday.toLocaleString(locale)}</strong>
                  </span>
                  <span className="inline-flex items-center gap-2">
                    <span className="size-2 rounded-full bg-amber-500" aria-hidden="true" />
                    <span className="text-muted-foreground">{t('Auto failover', '自动接手')}</span>
                    <strong className="font-medium tabular-nums text-foreground">{failoverToday.toLocaleString(locale)}</strong>
                  </span>
                  <span className="inline-flex items-center gap-2">
                    <span className="size-2 rounded-full bg-muted-foreground/45" aria-hidden="true" />
                    <span className="text-muted-foreground">{t('Not executed / pending', '未执行 / 待核')}</span>
                    <strong className="font-medium tabular-nums text-foreground">{otherToday.toLocaleString(locale)}</strong>
                  </span>
                </div>
              </div>
            )}
          </section>

          {/* 2. Needs your decision (human decisions only) */}
          <section className="space-y-3 border-t border-border/70 pt-6" aria-labelledby="overview-decisions-heading">
            <div className="flex items-center justify-between gap-2">
              <h2 id="overview-decisions-heading" className="text-base font-semibold tracking-tight">
                {t('Needs your decision', '需要你决定')}
              </h2>
              {decisions.length > 0 && (
                <Badge variant="outline" className="tabular-nums">
                  {decisions.length}
                </Badge>
              )}
            </div>

            {decisions.length === 0 ? (
              <p className="flex items-center gap-2 text-sm text-muted-foreground">
                <IconCheck className="size-4 text-primary" aria-hidden="true" />
                <span>{t('Nothing requires your manual decision right now.', '目前没有需要你亲自决定的事项。')}</span>
              </p>
            ) : (
              <ul className="divide-y divide-border/70 border-y border-border/70">
                {decisions.map(item => (
                  <li key={item.id} className="flex flex-wrap items-center justify-between gap-4 py-3.5">
                    <div className="min-w-0 space-y-0.5">
                      <p className="text-sm font-medium text-foreground">{item.title}</p>
                      <p className="text-xs text-muted-foreground">{item.detail}</p>
                    </div>
                    <Button asChild variant="outline" size="sm">
                      <Link to={item.to}>{item.actionLabel}</Link>
                    </Button>
                  </li>
                ))}
              </ul>
            )}
          </section>

          {/* 3. Platform handling automatically */}
          <section className="space-y-3 border-t border-border/70 pt-6" aria-labelledby="overview-auto-heading">
            <h2 id="overview-auto-heading" className="text-base font-semibold tracking-tight">
              {t('Platform handling automatically', '平台正在处理')}
            </h2>

            <div className="divide-y divide-border/70 border-y border-border/70">
              {/* Single unified runtime incident status line */}
              <div className="flex flex-wrap items-center justify-between gap-4 py-3.5 text-sm">
                <div className="flex min-w-0 items-start gap-2.5">
                  {incidentMonitor.error ? (
                    <IconAlertTriangle className="mt-0.5 size-4 shrink-0 text-amber-600 dark:text-amber-400" aria-hidden="true" />
                  ) : incidentMonitor.items.length > 0 ? (
                    <IconAlertTriangle className="mt-0.5 size-4 shrink-0 text-amber-600 dark:text-amber-400" aria-hidden="true" />
                  ) : (
                    <IconCheck className="mt-0.5 size-4 shrink-0 text-primary" aria-hidden="true" />
                  )}
                  <div className="min-w-0 space-y-0.5">
                    {incidentMonitor.error ? (
                      <>
                        <p className="font-medium text-foreground">
                          {incidentMonitor.items.length > 0
                            ? format('Traffic rerouted on {0} models; retrying live check in background', [uniqueIncidentModels])
                            : t('Temporarily reconnecting to live connection status; retrying automatically', '暂时无法读取连接状态，后台正在自动重试')}
                        </p>
                        {lastIncidentCheckedLabel && (
                          <p className="text-xs text-muted-foreground">
                            {format('Last verified at {0}', [lastIncidentCheckedLabel])}
                          </p>
                        )}
                      </>
                    ) : incidentMonitor.items.length > 0 ? (
                      <>
                        <p className="font-medium text-foreground">
                          {format('Handling upstream errors on {0} models with automatic failover and re-check', [uniqueIncidentModels])}
                        </p>
                        <p className="text-xs text-muted-foreground">
                          {t('Healthy keys continue serving traffic automatically.', '其他正常密钥持续接单，故障密钥恢复后将自动复查。')}
                        </p>
                      </>
                    ) : (
                      <p className="text-muted-foreground">
                        {(overview?.missing_agreement_credentials?.length ?? 0) > 0
                          ? t(
                              'No upstream incidents on running keys; resolve the pending procurement terms above to bring remaining connections online.',
                              '当前运行中的密钥无上游异常；上方仍有待补充采购约定的连接，补齐后才会投入接单。',
                            )
                          : awaitingOfficial.length > 0 || automaticJobs.length > 0
                            ? t(
                                'Monitoring active connections; background verification and pricing checks are listed below.',
                                '正在持续监测已启用连接，后台核价与验证任务见下方。',
                              )
                            : t(
                                'Active provider connections are operating normally.',
                                '当前已启用的供应商连接运行正常。',
                              )}
                      </p>
                    )}
                  </div>
                </div>
                {incidentMonitor.items.length > 0 && (
                  <Button asChild variant="ghost" size="sm">
                    <Link to="/admin/providers">{t('View providers', '查看供应商')}</Link>
                  </Button>
                )}
              </div>

              {awaitingOfficial.map(item => (
                <div key={`awaiting-${item.vendor_id}`} className="flex flex-wrap items-center justify-between gap-4 py-3.5 text-sm">
                  <div className="flex min-w-0 items-start gap-2.5">
                    <IconClock className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                    <div className="min-w-0 space-y-0.5">
                      <p className="font-medium text-foreground">
                        {format('{0} ({1}) awaiting official reference pricing for {2} models', [
                          item.provider_name,
                          formatCredentialName(item, t('API key', 'API 密钥')),
                          item.model_count,
                        ])}
                      </p>
                      <p className="text-xs text-muted-foreground">
                        {item.next_check_at
                          ? format('Next automatic check at {0}', [formatLocalTime(item.next_check_at, locale)])
                          : t('Retrying automatically in background; no manual action required.', '后台自动核查中，无需手动重填。')}
                      </p>
                    </div>
                  </div>
                  <Button asChild variant="ghost" size="sm">
                    <Link to={`/admin/providers/${encodeURIComponent(item.provider_slug || item.provider_id)}`}>
                      {t('Details', '详情')}
                    </Link>
                  </Button>
                </div>
              ))}

              {automaticJobs.map(job => (
                <div key={job.job_id} className="flex flex-wrap items-center justify-between gap-4 py-3.5 text-sm">
                  <div className="flex min-w-0 items-start gap-2.5">
                    <IconClock className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                    <div className="min-w-0 space-y-0.5">
                      <p className="font-medium text-foreground">
                        {format('{0} ({1}) verifying in background', [
                          job.provider_name || t('Provider', '供应商'),
                          formatCredentialName(job, t('API key', 'API 密钥')),
                        ])}
                      </p>
                      <p className="text-xs text-muted-foreground">
                        {format('Discovered {0} models · {1} ready', [job.discovered_count, job.ready_count])}
                      </p>
                    </div>
                  </div>
                  {job.provider_slug && (
                    <Button asChild variant="ghost" size="sm">
                      <Link to={job.job_kind === 'rotate_candidate'
                        ? replacementHref(job.provider_slug, job.short_label)
                        : `/admin/providers/${encodeURIComponent(job.provider_slug)}`}>{t('Inspect', '查看')}</Link>
                    </Button>
                  )}
                </div>
              ))}

              {pendingReconciliation > 0 && (
                <div className="flex flex-wrap items-center justify-between gap-4 py-3.5 text-sm">
                  <div className="flex min-w-0 items-start gap-2.5">
                    <IconClock className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                    <div className="min-w-0 space-y-0.5">
                      <p className="font-medium text-foreground">
                        {format('{0} provider cost items pending bill reconciliation', [pendingReconciliation])}
                      </p>
                      <p className="text-xs text-muted-foreground">
                        {t('Flagged separately from verified payables until provider statement confirmation.', '与已核应付分开列示，待对账单确认后核销。')}
                      </p>
                    </div>
                  </div>
                  <Button asChild variant="ghost" size="sm">
                    <Link to="/admin/reports">{t('Open finance', '查看财务')}</Link>
                  </Button>
                </div>
              )}
            </div>
          </section>

          {/* 4. Recent requests with evidence drill-down */}
          <section className="space-y-3 border-t border-border/70 pt-6" aria-labelledby="overview-recent-heading">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2 id="overview-recent-heading" className="text-base font-semibold tracking-tight">
                {t('Recent requests', '最近请求')}
              </h2>
              <Link to="/admin/requests" className="text-sm text-muted-foreground hover:text-foreground">
                {t('All requests', '全部请求')}
              </Link>
            </div>

            {!overview?.recent_requests?.length ? (
              <p className="text-sm text-muted-foreground">
                {t('No customer requests have been recorded yet.', '暂无客户请求记录。')}
              </p>
            ) : (
              <ul className="divide-y divide-border/70 border-y border-border/70">
                {overview.recent_requests.map(req => {
                  const statusInfo = outcomeLabel(req.outcome);
                  const chargeText = req.customer_charge_currency
                    ? formatMoney(req.customer_charge_nanos, req.customer_charge_currency)
                    : '—';
                  const costText = req.provider_cost_currency
                    ? formatMoney(req.provider_cost_nanos, req.provider_cost_currency)
                    : '—';
                  const reqRef = req.reference || req.attempt_id || '';
                  const evidenceHref = reqRef
                    ? `/admin/requests?ref=${encodeURIComponent(reqRef)}${req.workspace_slug ? `&workspace=${encodeURIComponent(req.workspace_slug)}` : ''}`
                    : '/admin/requests';
                  return (
                    <li
                      key={reqRef || req.created_at}
                      className="flex cursor-pointer flex-wrap items-center justify-between gap-x-6 gap-y-2 rounded-md -mx-2 px-2 py-3.5 text-sm transition-colors hover:bg-muted/40"
                      onClick={event => {
                        if (shouldIgnoreRowNavigation(event)) return;
                        void navigate(evidenceHref);
                      }}
                    >
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="font-medium text-foreground">{req.model_alias}</span>
                          <Badge variant={statusInfo.variant}>{statusInfo.label}</Badge>
                          {req.attempt_count > 1 && (
                            <span className="text-xs text-muted-foreground tabular-nums">
                              {format('{0} attempts', [req.attempt_count])}
                            </span>
                          )}
                        </div>
                        <p className="text-xs text-muted-foreground">
                          {[
                            req.customer_name || req.customer_slug,
                            req.workspace_name || req.workspace_slug,
                            req.provider_name,
                            formatLocalTime(req.created_at, locale),
                          ]
                            .filter(Boolean)
                            .join(' · ')}
                        </p>
                      </div>
                      <div className="flex shrink-0 items-center gap-4 text-right tabular-nums">
                        <div className="space-y-0.5">
                          <div className="text-sm font-medium text-foreground">{chargeText}</div>
                          <div className="text-xs text-muted-foreground">
                            {format('Cost {0}', [costText])}
                          </div>
                        </div>
                        <Button asChild variant="ghost" size="sm">
                          <Link to={evidenceHref}>{t('Evidence', '凭证')}</Link>
                        </Button>
                      </div>
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
        </div>
      )}
    </section>
  );
}
