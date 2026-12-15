import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import {
  IconCube,
  IconRefresh as RefreshCw,
  IconSearch,
  IconShieldCheck as ShieldCheck,
} from '@tabler/icons-react';
import PageHeader from '@/components/PageHeader';
import { TableSkeleton } from '@/components/PageSkeletons';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { useDashboardContext } from '@/shell/dashboard-context';
import { translateUI, useLocale as useUILocale } from '@/shell/ui-locale';
import { workspacePathSegment } from '@/shell/workspace-route';
import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { formatUserFacingError } from '@/lib/user-facing-error';
import ProviderDiscoveryDialog, {
  formatDiscoveryTimestamp,
  resolveProviderDiscoveryPresentation,
  type ProviderDiscoverySummary,
} from '@/features/providers/components/ProviderDiscoveryDialog';
import {
  isScheduledTimeDue,
  useScheduledDueRefresh,
} from '@/features/providers/useScheduledDueRefresh';
import { formatKeyIdentity } from '@/features/providers/components/key-display';
import {
  ProcurementTermsDialog,
  StandaloneSellingAuthorizationDialog,
} from '@/features/provider-business/ProcurementTermsDialog';
import {
  isAwaitingOfficialReferenceModel,
  isMissingProcurementAgreementModel,
} from '@/features/provider-business/agreement-scope';
import type { RouteHandle } from '@/shell/router-context';

export const handle: RouteHandle = {
  destination: 'Administration',
  navTo: '/admin/models',
  title: { en: 'Models', zh: '模型' },
};

export type AdminModelSource = {
  provider_id: string;
  provider_slug: string;
  provider_name: string;
  vendor_id: string;
  key_ordinal?: number | null;
  credential_hint?: string | null;
  upstream_model: string;
  route_alias?: string | null;
  observed_model_version?: string | null;
  stage: string;
  pricing_status?: string | null;
  error_code?: string | null;
  last_checked_at?: string | null;
  last_verified_at?: string | null;
  next_check_at?: string | null;
  last_revalidation_at?: string | null;
  last_revalidation_outcome?: string | null;
  revalidation_checking?: boolean;
  selection_reason?: string | null;
  previous_attempts?: Array<{
    at?: string;
    stage?: string;
    outcome?: string;
    error_code?: string | null;
  }>;
};

export type AdminModelEntry = {
  canonical_model_id: string;
  display_name: string;
  stage: string;
  combined_stage?: string;
  scoped_stage?: string | null;
  ready_on_scope: boolean;
  served_elsewhere: boolean;
  ready_providers_globally: number;
  provider_count: number;
  ready_provider_count: number;
  billing_summary: string;
  currency?: string | null;
  capabilities?: Record<string, unknown>;
  observed_active_provider?: {
    provider_id: string;
    provider_name: string;
    provider_slug: string;
    vendor_id: string;
    observed_at?: string | null;
  } | null;
  sources: AdminModelSource[];
};

type AdminModelsProviderItem = {
  id: string;
  slug: string;
  name: string;
  discovery: ProviderDiscoverySummary;
};

type AdminModelsPayload = {
  provider: AdminModelsProviderItem | null;
  configured_sources?: {
    configured_providers: number;
    configured_keys: number;
    active_keys: number;
    affected_keys: number;
    preparing_keys: number;
    empty_keys: number;
  };
  providers?: AdminModelsProviderItem[];
  summary: {
    total: number;
    ready: number;
    preparing: number;
    checking_pricing: number;
    verifying: number;
    unavailable: number;
  };
  data: AdminModelEntry[];
};

function stageDisplayLabel(
  stage: string,
  t: (en: string, zh?: string) => string,
): string {
  switch (stage) {
    case 'checking_pricing':
      return t('Checking pricing', '正在核对价格');
    case 'verifying':
      return t('Verifying availability', '正在验证可用性');
    case 'discovered':
      return t('Preparing', '准备中');
    case 'awaiting_pricing':
      return t('Purchase price needed', '缺少采购价');
    case 'pricing_required':
      return t('Purchase price saved · Authorization needed', '采购价已保存 · 待授权使用');
    case 'restricted':
      return t('Unavailable in current region', '当前区域暂不可访问');
    case 'mismatch_suspended':
      return t('Suspended · version conflict', '已暂停 · 版本不一致');
    case 'verification_failed':
      return t('Verification did not pass', '验证未通过');
    case 'paused':
      return t('Paused', '已暂停');
    default:
      return t('Preparing', '准备中');
  }
}

function modelRowAvailability(
  entry: AdminModelEntry,
  scopedProvider: AdminModelsProviderItem | null,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): { primary: string; secondary?: string; serving: boolean } {
  const distinctReadyProviders = new Set(
    entry.sources.filter(s => s.stage === 'ready').map(s => s.provider_id),
  ).size;
  const totalReadyProviders = Math.max(
    distinctReadyProviders,
    entry.ready_providers_globally ?? 0,
    entry.ready_provider_count ?? 0,
  );
  const serving = entry.ready_on_scope || totalReadyProviders > 0;

  if (entry.ready_on_scope) {
    if (totalReadyProviders > 1) {
      return {
        primary: format('{0} sources available · automatic selection', [totalReadyProviders]),
        serving: true,
      };
    }
    return {
      primary: `${t('Serving normally', '服务正常')} · ${t('1 provider available', '1 家供应商可用')}`,
      serving: true,
    };
  }

  // BN1 (429): Scoped provider is not ready, while other authorized compatible source(s) are ready.
  if (scopedProvider && totalReadyProviders > 0) {
    const scopedSources = entry.sources.filter(s => s.provider_id === scopedProvider.id);
    const hasScopedIssue = scopedSources.some(
      s =>
        s.error_code === 'cooling_down' ||
        s.stage === 'verification_failed' ||
        s.stage === 'verifying' ||
        s.stage === 'paused' ||
        s.stage === 'mismatch_suspended',
    );
    const observed = entry.observed_active_provider;
    const observedIsReadyOtherProvider = Boolean(
      observed &&
        observed.provider_id !== scopedProvider.id &&
        entry.sources.some(s => s.provider_id === observed.provider_id && s.stage === 'ready'),
    );
    const latestScopedIssueAt =
      scopedSources
        .map(s => s.last_checked_at)
        .filter((v): v is string => Boolean(v))
        .sort()
        .at(-1) ?? null;
    const observedCoversIssue =
      !latestScopedIssueAt || !observed?.observed_at || observed.observed_at >= latestScopedIssueAt;

    const primary =
      hasScopedIssue && observedIsReadyOtherProvider && observedCoversIssue && observed
        ? format('Serving normally · handled by {0}', [observed.provider_name])
        : totalReadyProviders === 1
          ? t('Available via 1 other source', '另外 1 个来源可用')
          : format('Available via {0} other sources', [totalReadyProviders]);

    const scopedRecovering = scopedSources.some(
      s =>
        s.error_code === 'cooling_down' ||
        s.stage === 'verifying' ||
        Boolean(s.revalidation_checking) ||
        (s.stage === 'verification_failed' && Boolean(s.next_check_at)),
    );
    const secondary = scopedRecovering
      ? format('{0} is recovering', [scopedProvider.name])
      : format('{0}: {1}', [
          scopedProvider.name,
          stageDisplayLabel(entry.scoped_stage || entry.stage, t),
        ]);

    return { primary, secondary, serving: true };
  }

  const base =
    entry.stage === 'awaiting_pricing' &&
    entry.sources.some(s => isAwaitingOfficialReferenceModel(s)) &&
    !entry.sources.some(s => isMissingProcurementAgreementModel(s))
      ? t('Awaiting official list price', '等待官方报价')
      : stageDisplayLabel(entry.stage, t);
  if (entry.served_elsewhere) {
    const elsewhereLabel = t('Available via another provider', '其他供应商当前可用');
    return { primary: `${base} · ${elsewhereLabel}`, serving };
  }
  return { primary: base, serving };
}

function localizeSourceError(
  code: string | null | undefined,
  t: (en: string, zh?: string) => string,
): string | null {
  if (!code) return null;
  switch (code) {
    case 'awaiting_official_reference_price':
      return t('Agreement saved; waiting for official list price', '已保存采购约定，等待官方报价');
    case 'missing_procurement_basis':
    case 'procurement_terms_required':
      return t('Purchase price needed', '缺少采购价');
    case 'missing_retail_price':
      return t('Waiting for selling authorization', '待确认客户售价');
    case 'retail_below_cost':
      return t('Selling price is below purchase cost', '售价低于采购成本');
    case 'identity_version_conflict':
      return t('Observed model revision conflicted with existing source', '实测模型版本与已有来源不一致，已隔离');
    case 'awaiting_execution_verification':
      return t('Waiting for live execution verification on current key', '等待当前密钥实测验证');
    case 'cooling_down':
      return t('Temporarily cooling down after upstream limit', '上游限流冷却中');
    case 'region_restricted':
      return t('Restricted in current region', '当前区域受限');
    case 'version_mismatch':
      return t('Executed model revision differed from expected identity', '实测返回模型版本与预期不一致');
    case 'timeout':
      return t('Previous check timed out', '上次核验超时');
    default:
      return t('Waiting for automatic background verification', '等待后台自动核验');
  }
}

export default function AdminModelsPage() {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const context = useDashboardContext();
  const [searchParams, setSearchParams] = useSearchParams();
  const providerParam = searchParams.get('provider')?.trim() || '';
  const queryParam = searchParams.get('q') ?? '';
  const [searchDraft, setSearchDraft] = useState(queryParam);
  const [payload, setPayload] = useState<AdminModelsPayload | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [errorKind, setErrorKind] = useState<'not_found' | 'transient' | 'forbidden' | null>(null);
  const [progressModelId, setProgressModelId] = useState<string | null>(null);
  const progressTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [discoveryProviderId, setDiscoveryProviderId] = useState<string | null>(null);
  const discoveryTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [termsTarget, setTermsTarget] = useState<{ id: string; name: string } | null>(null);
  const [proposalTarget, setProposalTarget] = useState<{ id: string; name: string } | null>(null);
  const termsTriggerRef = useRef<HTMLButtonElement | null>(null);
  const transientRetryAttemptRef = useRef(0);
  const localeRef = useRef(locale);
  localeRef.current = locale;

  useEffect(() => {
    setSearchDraft(queryParam);
  }, [queryParam]);

  const isAdmin =
    context.session?.kind === 'installation' ||
    Boolean(context.session?.permissions?.platform_admin);

  const loadModels = useCallback(
    async (signal?: AbortSignal) => {
      if (!context.token || !isAdmin) return;
      setLoading(true);
      setError('');
      setErrorKind(null);
      const params = new URLSearchParams();
      if (providerParam) params.set('provider', providerParam);
      if (queryParam.trim()) params.set('q', queryParam.trim());
      const url = params.toString() ? `/api/v1/admin/models?${params}` : '/api/v1/admin/models';
      try {
        const response = await fetch(url, {
          headers: { authorization: `Bearer ${context.token}` },
          signal,
        });
        if (!response.ok) {
          const currentLocale = localeRef.current;
          if (response.status === 404 && providerParam) {
            if (!signal?.aborted) {
              setPayload(null);
              setErrorKind('not_found');
              setError(translateUI('This provider link is unavailable', currentLocale));
            }
            return;
          }
          if (response.status === 401 || response.status === 403) {
            if (!signal?.aborted) {
              setPayload(null);
              setErrorKind('forbidden');
              setError(translateUI('Could not load platform models.', currentLocale));
            }
            return;
          }
          if (!signal?.aborted) {
            setErrorKind('transient');
            setError(translateUI('Could not load platform models.', currentLocale));
          }
          return;
        }
        const json = (await response.json()) as AdminModelsPayload;
        if (signal?.aborted) return;
        transientRetryAttemptRef.current = 0;
        setErrorKind(null);
        setPayload(json);
      } catch (err) {
        if (signal?.aborted) return;
        const currentLocale = localeRef.current;
        setErrorKind('transient');
        setError(
          formatUserFacingError(
            err,
            translateUI('Could not load platform models.', currentLocale),
            currentLocale,
          ),
        );
      } finally {
        if (!signal?.aborted) setLoading(false);
      }
    },
    [context.token, isAdmin, providerParam, queryParam],
  );

  useEffect(() => {
    setPayload(current => {
      if (!current) return null;
      const curSlug = current.provider?.slug ?? '';
      const curId = current.provider?.id ?? '';
      if (!providerParam) return current.provider ? null : current;
      return curSlug === providerParam || curId === providerParam ? current : null;
    });
  }, [providerParam]);

  useEffect(() => {
    const controller = new AbortController();
    void loadModels(controller.signal);
    return () => controller.abort();
  }, [loadModels]);

  // BQ1 (434): Bounded automatic retry + online reconnection on transient scoped/index read failure.
  useEffect(() => {
    if (errorKind !== 'transient') {
      transientRetryAttemptRef.current = 0;
      return;
    }
    const delays = [1500, 4000, 8000];
    let timer: number | null = null;
    if (transientRetryAttemptRef.current < delays.length) {
      const delay = delays[transientRetryAttemptRef.current];
      transientRetryAttemptRef.current += 1;
      timer = window.setTimeout(() => {
        void loadModels();
      }, delay);
    }
    const onOnline = () => {
      transientRetryAttemptRef.current = 0;
      void loadModels();
    };
    window.addEventListener('online', onOnline);
    return () => {
      if (timer !== null) window.clearTimeout(timer);
      window.removeEventListener('online', onOnline);
    };
  }, [errorKind, loadModels]);

  // O1 (.63) / Q1 (.65): coalesced due-time & visibility refresh preserving open dialogs & filters.
  const dueTimestamps = useMemo(() => {
    const out: string[] = [];
    if (payload?.provider?.discovery) {
      const d = payload.provider.discovery;
      for (const r of d.receipts ?? []) {
        if (r.enabled && r.next_check_at) out.push(r.next_check_at);
      }
      if (d.next_upcoming_check_at) out.push(d.next_upcoming_check_at);
    }
    for (const p of payload?.providers ?? []) {
      for (const r of p.discovery.receipts ?? []) {
        if (r.enabled && r.next_check_at) out.push(r.next_check_at);
      }
      if (p.discovery.next_upcoming_check_at) out.push(p.discovery.next_upcoming_check_at);
    }
    for (const entry of payload?.data ?? []) {
      for (const s of entry.sources) {
        if (s.next_check_at) out.push(s.next_check_at);
      }
    }
    return out;
  }, [payload]);

  const hasActiveWork = useMemo(
    () =>
      (payload?.summary.preparing ?? 0) > 0 ||
      (payload?.configured_sources?.preparing_keys ?? 0) > 0,
    [payload],
  );

  const { nowMs, refreshIfStale } = useScheduledDueRefresh({
    dueTimestamps,
    hasActiveWork,
    enabled: Boolean(context.token && isAdmin),
    onRefresh: useCallback(() => {
      void loadModels();
    }, [loadModels]),
  });

  const progressTarget = useMemo(
    () =>
      progressModelId
        ? payload?.data.find(m => m.canonical_model_id === progressModelId) ?? null
        : null,
    [payload?.data, progressModelId],
  );
  const discoveryTarget = useMemo(() => {
    if (!discoveryProviderId) return null;
    if (payload?.provider?.id === discoveryProviderId) return payload.provider;
    return payload?.providers?.find(p => p.id === discoveryProviderId) ?? null;
  }, [discoveryProviderId, payload?.provider, payload?.providers]);

  if (!isAdmin) {
    return (
      <>
        <PageHeader title={uiT('Models', '模型')} />
        <section className="panel provider-access-message">
          <ShieldCheck />
          <h2>{uiT('Platform administration required', '需要平台管理权限')}</h2>
          <p>
            {uiT(
              'Platform model availability and source progress are managed by platform administrators.',
              '平台模型可用状态与来源进度由平台管理员查看与维护。',
            )}
          </p>
        </section>
      </>
    );
  }

  const authorizedWorkspace = context.workspace ?? context.workspaces?.[0] ?? null;
  const authorizedWorkspaceSegment = authorizedWorkspace
    ? workspacePathSegment(authorizedWorkspace, context.workspaces ?? [authorizedWorkspace])
    : null;

  function buildWorkspaceUseHref(canonicalModelId: string): string | null {
    if (!authorizedWorkspaceSegment) return null;
    const sp = new URLSearchParams({
      model: canonicalModelId,
      workspace: authorizedWorkspaceSegment,
    });
    return `/generations?${sp.toString()}`;
  }

  function updateSearch(nextValue: string) {
    setSearchDraft(nextValue);
    const next = new URLSearchParams(searchParams);
    if (nextValue.trim()) next.set('q', nextValue);
    else next.delete('q');
    setSearchParams(next, { replace: true });
  }

  function clearProviderScope() {
    const next = new URLSearchParams(searchParams);
    next.delete('provider');
    setSearchParams(next);
  }

  const scopedProvider = payload?.provider ?? null;
  const scopedPresentation = scopedProvider
    ? resolveProviderDiscoveryPresentation({
        providerSlugOrId: scopedProvider.slug || scopedProvider.id,
        discovery: scopedProvider.discovery,
        configuredKeysFallback:
          scopedProvider.discovery.receipts?.length ?? scopedProvider.discovery.active_keys,
        keys: [],
        t: uiT,
        format: uiF,
      })
    : null;
  const summary = payload?.summary;
  const scopedSummaryParts: string[] = [];
  if (summary) {
    if (summary.ready > 0) {
      scopedSummaryParts.push(
        summary.ready === 1
          ? uiT('1 ready', '1 个可用')
          : uiF('{0} ready', [summary.ready]),
      );
    }
    if (summary.checking_pricing > 0) {
      scopedSummaryParts.push(uiF('{0} checking pricing', [summary.checking_pricing]));
    } else if (summary.verifying > 0) {
      scopedSummaryParts.push(uiF('{0} verifying', [summary.verifying]));
    } else if (summary.preparing > 0) {
      scopedSummaryParts.push(uiF('{0} preparing', [summary.preparing]));
    }
    if (summary.unavailable > 0) {
      scopedSummaryParts.push(uiF('{0} unavailable', [summary.unavailable]));
    }
  }

  const hideHeaderActionsForScopedStatus = Boolean(
    providerParam && !payload && (errorKind === 'not_found' || errorKind === 'transient'),
  );

  return (
    <div className="space-y-5 pb-6">
      <PageHeader
        title={uiT('Models', '模型')}
        action={
          hideHeaderActionsForScopedStatus ? undefined : (
            <div className="flex items-center gap-2">
              <Button asChild variant="outline" size="sm">
                <Link to="/admin/providers">{uiT('Manage providers', '管理供应商')}</Link>
              </Button>
              <Button
                variant="ghost"
                size="icon-sm"
                type="button"
                aria-label={loading ? uiT('Refreshing…', '正在刷新…') : uiT('Refresh', '刷新')}
                title={loading ? uiT('Refreshing…', '正在刷新…') : uiT('Refresh', '刷新')}
                disabled={loading}
                onClick={() => void loadModels()}
              >
                <RefreshCw size={15} className={loading ? 'animate-spin' : undefined} />
              </Button>
            </div>
          )
        }
      />

      {scopedProvider && (
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0 space-y-0.5">
            <h2 className="text-lg font-semibold leading-snug text-foreground break-words">
              {uiF('Models provided by {0}', [scopedProvider.name])}
            </h2>
            {scopedSummaryParts.length > 0 && (payload?.data.length ?? 0) === 0 && (
              <p className="text-xs text-muted-foreground">
                {scopedSummaryParts.join(' · ')}
              </p>
            )}
          </div>
          <Button type="button" variant="outline" size="sm" onClick={clearProviderScope}>
            {uiT('All models', '全部模型')}
          </Button>
        </div>
      )}

      {!scopedProvider && ((payload?.data.length ?? 0) > 0 || Boolean(queryParam.trim())) && (
        <div className="relative">
          <IconSearch
            size={16}
            aria-hidden="true"
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            type="search"
            value={searchDraft}
            onChange={event => updateSearch(event.target.value)}
            aria-label={uiT('Search models', '搜索模型')}
            placeholder={uiT('Search models by name, ID, or provider', '查找模型名称、ID 或供应商')}
            className="pl-9"
          />
        </div>
      )}

      {errorKind === 'not_found' && providerParam ? (
        <section
          role="status"
          className="max-w-md space-y-4 rounded-2xl border border-border bg-card p-6"
        >
          <p className="text-base font-semibold text-foreground">
            {uiT('This provider link is unavailable', '此供应商链接不可用')}
          </p>
          <Button asChild>
            <Link to="/admin/providers">{uiT('Back to providers', '返回供应商列表')}</Link>
          </Button>
        </section>
      ) : errorKind === 'transient' && providerParam && !payload ? (
        <section
          role="status"
          className="max-w-md space-y-4 rounded-2xl border border-border bg-card p-6"
        >
          <div className="space-y-1.5">
            <p className="text-base font-semibold text-foreground">
              {uiT('Temporarily unable to connect', '暂时无法连接')}
            </p>
            <p className="text-sm text-muted-foreground">
              {uiT(
                'Models will appear automatically once reconnected.',
                '恢复连接后将自动显示模型。',
              )}
            </p>
          </div>
          <Button asChild variant="outline">
            <Link to="/admin/providers">{uiT('Back to providers', '返回供应商列表')}</Link>
          </Button>
        </section>
      ) : error ? (
        <Alert variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
            <span>{error}</span>
            <Button type="button" variant="outline" size="sm" onClick={() => void loadModels()}>
              {uiT('Retry', '重试')}
            </Button>
          </AlertDescription>
        </Alert>
      ) : null}

      {loading && !payload ? (
        <TableSkeleton rows={4} columns={2} label={uiT('Loading platform models…', '正在加载模型列表…')} />
      ) : payload && payload.data.length > 0 ? (
        <ul
          className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border"
          aria-label={uiT('Platform models', '平台模型列表')}
        >
          {payload.data.map(entry => {
            const availability = modelRowAvailability(entry, scopedProvider, uiT, uiF);
            const useHref = availability.serving
              ? buildWorkspaceUseHref(entry.canonical_model_id)
              : null;
            const showCanonicalSubtitle =
              entry.display_name.trim().toLowerCase() !==
              entry.canonical_model_id.trim().toLowerCase();
            return (
              <li
                key={entry.canonical_model_id}
                className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      type="button"
                      variant="link"
                      className="h-auto p-0 text-left text-sm font-semibold leading-snug text-foreground break-all"
                      onClick={event => {
                        progressTriggerRef.current = event.currentTarget;
                        setProgressModelId(entry.canonical_model_id);
                        refreshIfStale();
                      }}
                    >
                      {entry.display_name}
                    </Button>
                    {showCanonicalSubtitle && (
                      <span className="font-mono text-xs text-muted-foreground break-all">
                        {entry.canonical_model_id}
                      </span>
                    )}
                  </div>
                  <p className="text-xs text-muted-foreground break-words">
                    {availability.primary}
                  </p>
                  {availability.secondary && (
                    <p className="text-xs text-muted-foreground break-words">
                      {availability.secondary}
                    </p>
                  )}
                </div>

                <div className="flex shrink-0 items-center gap-2">
                  {availability.serving ? (
                    <>
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        onClick={event => {
                          progressTriggerRef.current = event.currentTarget;
                          setProgressModelId(entry.canonical_model_id);
                          refreshIfStale();
                        }}
                      >
                        {uiT('View sources', '查看来源')}
                      </Button>
                      {useHref && (
                        <Button asChild variant="outline" size="sm">
                          <Link to={useHref}>{uiT('Use', '使用')}</Link>
                        </Button>
                      )}
                    </>
                  ) : entry.stage === 'awaiting_pricing' &&
                    entry.sources.some(s => isMissingProcurementAgreementModel(s)) ? (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={event => {
                        const missingSrc =
                          entry.sources.find(s => isMissingProcurementAgreementModel(s)) ??
                          entry.sources[0];
                        termsTriggerRef.current = event.currentTarget;
                        setTermsTarget({
                          id: missingSrc.provider_id,
                          name: missingSrc.provider_name,
                        });
                      }}
                    >
                      {uiT('Add purchase price', '补充采购价')}
                    </Button>
                  ) : entry.stage === 'pricing_required' && entry.sources[0] ? (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={event => {
                        termsTriggerRef.current = event.currentTarget;
                        setProposalTarget({
                          id: entry.sources[0].provider_id,
                          name: entry.sources[0].provider_name,
                        });
                      }}
                    >
                      {uiT('Review proposal', '查看方案')}
                    </Button>
                  ) : (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={event => {
                        progressTriggerRef.current = event.currentTarget;
                        setProgressModelId(entry.canonical_model_id);
                        refreshIfStale();
                      }}
                    >
                      {uiT('View progress', '查看进度')}
                    </Button>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      ) : !error && !scopedProvider && !queryParam.trim() && (payload?.configured_sources?.configured_keys ?? 0) > 0 ? (
        <section className="space-y-3" aria-label={uiT('Provider discovery progress', '供应商发现进度')}>
          <p className="text-sm text-muted-foreground">
            {(payload?.configured_sources?.preparing_keys ?? 0) > 0
              ? uiT(
                  'Models from your saved provider keys are being checked automatically in the background.',
                  '系统正在后台自动查询并核验已保存供应商密钥下的模型。',
                )
              : (payload?.configured_sources?.affected_keys ?? 0) > 0
                ? uiT(
                    'No models are ready yet. Review the latest lookup result per provider below.',
                    '暂无已就绪模型，可在下方查看各供应商的最新查询结果。',
                  )
                : uiT(
                    'No models have been returned from your saved provider keys yet. Niu will recheck automatically.',
                    '已保存的供应商密钥暂未返回可用模型，系统将自动复查。',
                  )}
          </p>
          <ul className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border">
            {(payload?.providers ?? []).map(item => {
              const presentation = resolveProviderDiscoveryPresentation({
                providerSlugOrId: item.slug || item.id,
                discovery: item.discovery,
                configuredKeysFallback:
                  item.discovery.receipts?.length ?? item.discovery.active_keys,
                keys: [],
                t: uiT,
                format: uiF,
              });
              return (
                <li
                  key={item.id}
                  className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5"
                >
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <Link
                      to={`/admin/providers/${encodeURIComponent(item.slug || item.id)}`}
                      className="block truncate text-sm font-semibold text-foreground hover:underline"
                    >
                      {item.name}
                    </Link>
                    <p className="text-xs text-muted-foreground break-words">
                      {presentation.subtitle}
                    </p>
                  </div>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={event => {
                      discoveryTriggerRef.current = event.currentTarget;
                      setDiscoveryProviderId(item.id);
                      refreshIfStale();
                    }}
                  >
                    {presentation.actionKind === 'progress'
                      ? uiT('View progress', '查看进度')
                      : uiT('View result', '查看结果')}
                  </Button>
                </li>
              );
            })}
          </ul>
        </section>
      ) : !error && scopedProvider && !queryParam.trim() ? (
        (() => {
          const upcomingRetryIso =
            scopedProvider.discovery.next_upcoming_check_at ??
            (scopedProvider.discovery.receipts ?? [])
              .filter(r => r.enabled && Boolean(r.next_check_at))
              .map(r => r.next_check_at!)
              .sort()[0] ??
            scopedProvider.discovery.next_check_at ??
            null;
          const upcomingRetryDue = isScheduledTimeDue(upcomingRetryIso, nowMs);
          const upcomingRetryLabel = upcomingRetryDue
            ? null
            : formatDiscoveryTimestamp(upcomingRetryIso, locale, uiT);
          return (
            <section
              className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card px-4 py-3.5"
              aria-label={scopedProvider.name}
            >
              <div className="min-w-0 flex-1 space-y-0.5">
                <p className="text-sm font-medium text-foreground">
                  {scopedPresentation?.subtitle ??
                    uiT('No models available yet', '暂时没有可用模型')}
                </p>
                {upcomingRetryDue ? (
                  <p className="text-xs text-muted-foreground">
                    {uiT('Checking for update', '等待更新')}
                  </p>
                ) : upcomingRetryLabel ? (
                  <p className="text-xs text-muted-foreground">
                    {uiF('Automatic retry {0}', [upcomingRetryLabel])}
                  </p>
                ) : null}
              </div>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={event => {
                  discoveryTriggerRef.current = event.currentTarget;
                  setDiscoveryProviderId(scopedProvider.id);
                  refreshIfStale();
                }}
              >
                {uiT('View details', '查看详情')}
              </Button>
            </section>
          );
        })()
      ) : !error ? (
        <Empty className="py-12">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <IconCube size={20} />
            </EmptyMedia>
            <EmptyTitle>
              {queryParam.trim()
                ? uiT('No matching models', '未找到匹配的模型')
                : uiT('No models yet', '暂无模型')}
            </EmptyTitle>
            <EmptyDescription>
              {queryParam.trim()
                ? uiT('Try a different model name or clear the search filter.', '尝试其他模型名称或清空筛选条件。')
                : uiT(
                    'Connect a provider key to discover and verify models automatically.',
                    '接入供应商密钥后，系统将自动发现并验证可用模型。',
                  )}
            </EmptyDescription>
          </EmptyHeader>
          {queryParam.trim() ? (
            <Button type="button" variant="outline" size="sm" onClick={() => updateSearch('')}>
              {uiT('Clear search', '清空搜索')}
            </Button>
          ) : null}
        </Empty>
      ) : null}

      <ProviderDiscoveryDialog
        open={Boolean(discoveryTarget)}
        providerName={discoveryTarget?.name ?? ''}
        providerSlugOrId={discoveryTarget?.slug || discoveryTarget?.id || ''}
        discovery={discoveryTarget?.discovery}
        nowMs={nowMs}
        onClose={() => setDiscoveryProviderId(null)}
        onCloseAutoFocus={event => {
          if (!discoveryTriggerRef.current?.isConnected) return;
          event.preventDefault();
          discoveryTriggerRef.current.focus();
        }}
      />

      <Dialog
        open={Boolean(progressTarget)}
        onOpenChange={next => {
          if (!next) setProgressModelId(null);
        }}
      >
        <DialogContent
          className="sm:max-w-lg"
          onCloseAutoFocus={event => {
            if (!progressTriggerRef.current?.isConnected) return;
            event.preventDefault();
            progressTriggerRef.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiT('Model sources', '模型来源')}</DialogTitle>
            <DialogDescription className="sr-only">
              {uiT('Model source status and verification details.', '模型来源状态与核验详情。')}
            </DialogDescription>
          </DialogHeader>

          {progressTarget && (
            <div className="space-y-4">
              <div className="space-y-0.5">
                <p className="font-semibold text-foreground break-words">
                  {progressTarget.display_name}
                </p>
                {progressTarget.display_name.trim().toLowerCase() !==
                  progressTarget.canonical_model_id.trim().toLowerCase() && (
                  <p className="font-mono text-xs text-muted-foreground break-all">
                    {progressTarget.canonical_model_id}
                  </p>
                )}
                {progressTarget.observed_active_provider && (
                  <p className="text-xs text-muted-foreground">
                    {uiF('Latest call handled by {0}', [
                      progressTarget.observed_active_provider.provider_name,
                    ])}
                    {progressTarget.observed_active_provider.observed_at
                      ? ` · ${formatDiscoveryTimestamp(progressTarget.observed_active_provider.observed_at, locale, uiT) ?? ''}`
                      : ''}
                  </p>
                )}
              </div>

              {/* BN1 (428) + AQ1 (308–309): Show ALL authorized sources of this model, current filtered provider first */}
              {(() => {
                const byProvider = new Map<
                  string,
                  {
                    provider_id: string;
                    provider_slug: string;
                    provider_name: string;
                    sources: AdminModelSource[];
                  }
                >();
                for (const src of progressTarget.sources) {
                  const existing = byProvider.get(src.provider_id);
                  if (existing) {
                    existing.sources.push(src);
                  } else {
                    byProvider.set(src.provider_id, {
                      provider_id: src.provider_id,
                      provider_slug: src.provider_slug,
                      provider_name: src.provider_name,
                      sources: [src],
                    });
                  }
                }
                const providerGroups = Array.from(byProvider.values()).sort((a, b) => {
                  const aScoped = Boolean(scopedProvider && a.provider_id === scopedProvider.id);
                  const bScoped = Boolean(scopedProvider && b.provider_id === scopedProvider.id);
                  if (aScoped !== bScoped) return aScoped ? -1 : 1;
                  const aReady = a.sources.filter(s => s.stage === 'ready').length;
                  const bReady = b.sources.filter(s => s.stage === 'ready').length;
                  return bReady - aReady || a.provider_name.localeCompare(b.provider_name);
                });
                const anyOtherProviderServing = providerGroups.some(g =>
                  g.sources.some(s => s.stage === 'ready'),
                );
                return (
                  <ul className="divide-y divide-border rounded-lg border border-border">
                    {providerGroups.map(group => {
                      const readyKeys = group.sources.filter(s => s.stage === 'ready').length;
                      const totalKeys = group.sources.length;
                      const hasFailedOrCooling = group.sources.some(
                        s =>
                          s.stage === 'verification_failed' ||
                          s.error_code === 'cooling_down' ||
                          s.stage === 'mismatch_suspended',
                      );
                      const providerStatusLine =
                        readyKeys > 0
                          ? readyKeys === totalKeys
                            ? readyKeys === 1
                              ? uiT('1 key available', '1 把密钥可用')
                              : uiF('{0} keys available', [readyKeys])
                            : uiF('{0} of {1} keys available', [readyKeys, totalKeys])
                          : hasFailedOrCooling && anyOtherProviderServing
                            ? totalKeys === 1
                              ? uiT('1 key unavailable · recovering', '1 把密钥暂不可用 · 正在恢复')
                              : uiF('{0} keys unavailable · recovering', [totalKeys])
                            : totalKeys === 1
                              ? uiT('1 key configured · not serving', '1 把密钥已配置 · 暂未提供服务')
                              : uiF('{0} keys configured · not serving', [totalKeys]);
                      const providerHref = `/admin/providers/${encodeURIComponent(group.provider_slug || group.provider_id)}`;
                      const providerActionLabel = uiT('View keys', '查看密钥');
                      return (
                        <li key={group.provider_id} className="space-y-2.5 p-3 text-sm">
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <div className="min-w-0">
                              <div className="font-medium text-foreground">{group.provider_name}</div>
                              <div className="text-xs text-muted-foreground">{providerStatusLine}</div>
                            </div>
                            <Button asChild variant="outline" size="sm">
                              <Link to={providerHref} onClick={() => setProgressModelId(null)}>
                                {providerActionLabel}
                              </Link>
                            </Button>
                          </div>
                          <ul className="space-y-1.5 border-t border-border/60 pt-2">
                            {group.sources.map(src => {
                              const keyLabel = formatKeyIdentity(
                                {
                                  has_credential: true,
                                  key_ordinal: src.key_ordinal,
                                  credential_hint: src.credential_hint,
                                },
                                locale,
                                1,
                              );
                              const verifiedAt = formatDiscoveryTimestamp(src.last_verified_at, locale, uiT);
                              const revalPassedAt =
                                src.last_revalidation_outcome === 'recovered'
                                  ? formatDiscoveryTimestamp(src.last_revalidation_at, locale, uiT)
                                  : null;
                              const checkedAt = formatDiscoveryTimestamp(src.last_checked_at, locale, uiT);
                              const nextCheckDue = Boolean(src.revalidation_checking) || isScheduledTimeDue(src.next_check_at, nowMs);
                              const nextCheckAt = nextCheckDue
                                ? null
                                : formatDiscoveryTimestamp(src.next_check_at, locale, uiT);
                              const reason = localizeSourceError(src.error_code, uiT);
                              const stageBadge =
                                src.stage === 'ready'
                                  ? uiT('Available', '可用')
                                  : src.stage === 'checking_pricing'
                                    ? uiT('Checking pricing', '正在核对价格')
                                    : src.stage === 'verifying'
                                      ? uiT('Verifying', '验证中')
                                      : src.stage === 'awaiting_pricing'
                                        ? isAwaitingOfficialReferenceModel(src)
                                          ? uiT('Awaiting official list price', '等待官方报价')
                                          : uiT('Purchase price needed', '缺少采购价')
                                        : src.stage === 'pricing_required'
                                          ? uiT('Authorization needed', '待授权使用')
                                          : src.stage === 'mismatch_suspended'
                                            ? uiT('Version conflict', '版本冲突')
                                            : src.stage === 'verification_failed'
                                              ? uiT('Verification failed', '验证未通过')
                                              : src.stage === 'restricted'
                                                ? uiT('Region restricted', '区域受限')
                                                : src.stage === 'paused'
                                                  ? uiT('Paused', '已暂停')
                                                  : uiT('Preparing', '准备中');
                              return (
                                <li key={`${src.vendor_id}:${src.upstream_model}`} className="space-y-1 text-xs">
                                  <div className="flex flex-wrap items-center justify-between gap-2">
                                    <span className="text-muted-foreground">{keyLabel}</span>
                                    <Badge variant={src.stage === 'ready' ? 'secondary' : 'outline'}>
                                      {stageBadge}
                                    </Badge>
                                  </div>
                                  {(reason || revalPassedAt || verifiedAt || (checkedAt && checkedAt !== verifiedAt && checkedAt !== revalPassedAt) || nextCheckAt || nextCheckDue) && (
                                    <dl className="grid gap-0.5 pl-2 text-xs text-muted-foreground">
                                      {reason && (
                                        <div className="flex justify-between gap-3">
                                          <dt>{uiT('Status detail', '状态说明')}</dt>
                                          <dd className="text-right text-foreground">{reason}</dd>
                                        </div>
                                      )}
                                      {revalPassedAt && (
                                        <div className="flex justify-between gap-3">
                                          <dt>{uiT('Automatic re-check passed', '自动复查通过')}</dt>
                                          <dd className="text-right text-foreground">{revalPassedAt}</dd>
                                        </div>
                                      )}
                                      {verifiedAt && verifiedAt !== revalPassedAt && (
                                        <div className="flex justify-between gap-3">
                                          <dt>{uiT('Last verified', '最近验证')}</dt>
                                          <dd className="text-right text-foreground">{verifiedAt}</dd>
                                        </div>
                                      )}
                                      {checkedAt && checkedAt !== verifiedAt && checkedAt !== revalPassedAt && (
                                        <div className="flex justify-between gap-3">
                                          <dt>{uiT('Last checked', '最近核对')}</dt>
                                          <dd className="text-right text-foreground">{checkedAt}</dd>
                                        </div>
                                      )}
                                      {(nextCheckAt || nextCheckDue) && (
                                        <div className="flex justify-between gap-3">
                                          <dt>{uiT('Next automatic check', '下次自动复查')}</dt>
                                          <dd className="text-right text-foreground">
                                            {nextCheckDue ? uiT('Re-checking automatically now', '正在自动复查') : nextCheckAt}
                                          </dd>
                                        </div>
                                      )}
                                    </dl>
                                  )}
                                </li>
                              );
                            })}
                          </ul>
                        </li>
                      );
                    })}
                  </ul>
                );
              })()}
            </div>
          )}

          <DialogFooter className="gap-2 sm:justify-end">
            {progressTarget &&
              ((progressTarget.stage === 'awaiting_pricing' &&
                progressTarget.sources.some(s => isMissingProcurementAgreementModel(s))) ||
                progressTarget.stage === 'pricing_required') &&
              progressTarget.sources[0] && (
                <Button
                  type="button"
                  variant="outline"
                  onClick={() => {
                    const src =
                      progressTarget.stage === 'awaiting_pricing'
                        ? (progressTarget.sources.find(s => isMissingProcurementAgreementModel(s)) ??
                          progressTarget.sources[0])
                        : progressTarget.sources[0];
                    setProgressModelId(null);
                    if (progressTarget.stage === 'awaiting_pricing') {
                      setTermsTarget({ id: src.provider_id, name: src.provider_name });
                    } else {
                      setProposalTarget({ id: src.provider_id, name: src.provider_name });
                    }
                  }}
                >
                  {progressTarget.stage === 'awaiting_pricing'
                    ? uiT('Add purchase price', '补充采购价')
                    : uiT('Review proposal', '查看方案')}
                </Button>
              )}
            <Button type="button" variant="outline" onClick={() => setProgressModelId(null)}>
              {uiT('Close', '关闭')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {termsTarget && (
        <ProcurementTermsDialog
          open
          token={context.token}
          providerId={termsTarget.id}
          providerName={termsTarget.name}
          onClose={() => setTermsTarget(null)}
          onCloseAutoFocus={event => {
            if (!termsTriggerRef.current?.isConnected) return;
            event.preventDefault();
            termsTriggerRef.current.focus();
          }}
          onSaved={() => void loadModels()}
        />
      )}

      {proposalTarget && (
        <StandaloneSellingAuthorizationDialog
          open
          token={context.token}
          providerId={proposalTarget.id}
          providerName={proposalTarget.name}
          onClose={() => setProposalTarget(null)}
          onCloseAutoFocus={event => {
            if (!termsTriggerRef.current?.isConnected) return;
            event.preventDefault();
            termsTriggerRef.current.focus();
          }}
          onAuthorized={() => void loadModels()}
        />
      )}
    </div>
  );
}
