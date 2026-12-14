import { useCallback, useEffect, useRef, useState } from 'react';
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
import { formatKeyIdentity } from '@/features/providers/components/key-display';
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
  error_code?: string | null;
  last_checked_at?: string | null;
  last_verified_at?: string | null;
  next_check_at?: string | null;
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
  ready_on_scope: boolean;
  served_elsewhere: boolean;
  ready_providers_globally: number;
  provider_count: number;
  ready_provider_count: number;
  billing_summary: string;
  currency?: string | null;
  capabilities?: Record<string, unknown>;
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

function billingSummaryText(
  summary: string,
  t: (en: string, zh?: string) => string,
): string {
  switch (summary) {
    case 'pay_as_you_go':
      return t('Pay as you go', '按量计费');
    case 'per_request':
      return t('Per request', '按次计费');
    case 'free':
      return t('Free', '免费');
    case 'own_key':
      return t('Own API key', '自有密钥');
    case 'structured_decision':
      return t('Structured decision', '结构化判断');
    default:
      return t('Pricing pending', '待核对价格');
  }
}

function modelStageSubtitle(
  entry: AdminModelEntry,
  t: (en: string, zh?: string) => string,
): string {
  if (entry.ready_on_scope) {
    return `${t('Available', '可用')} · ${billingSummaryText(entry.billing_summary, t)}`;
  }
  const base = (() => {
    switch (entry.stage) {
      case 'checking_pricing':
        return t('Checking pricing', '正在核对价格');
      case 'verifying':
        return t('Verifying availability', '正在验证可用性');
      case 'discovered':
        return t('Preparing', '准备中');
      case 'pricing_required':
        return t('Waiting for pricing confirmation', '等待价格确认');
      case 'restricted':
        return t('Unavailable in current region', '当前区域暂不可访问');
      case 'mismatch_suspended':
        return t('Suspended · version mismatch', '已暂停 · 版本不一致');
      case 'verification_failed':
        return t('Verification did not pass', '验证未通过');
      case 'paused':
        return t('Paused', '已暂停');
      default:
        return t('Preparing', '准备中');
    }
  })();
  if (entry.served_elsewhere) {
    const elsewhereLabel = t('Available via another provider', '其他供应商当前可用');
    return `${base} · ${elsewhereLabel}`;
  }
  return base;
}

function localizeSourceError(
  code: string | null | undefined,
  t: (en: string, zh?: string) => string,
): string | null {
  if (!code) return null;
  switch (code) {
    case 'missing_procurement_basis':
      return t('Checking procurement pricing terms', '正在核对采购价格依据');
    case 'missing_retail_price':
      return t('Waiting for published selling rate', '等待发布标准售价');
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
  const [progressTarget, setProgressTarget] = useState<AdminModelEntry | null>(null);
  const progressTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [discoveryTarget, setDiscoveryTarget] = useState<AdminModelsProviderItem | null>(null);
  const discoveryTriggerRef = useRef<HTMLButtonElement | null>(null);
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
            throw new Error(translateUI('That provider was not found.', currentLocale));
          }
          throw new Error(translateUI('Could not load platform models.', currentLocale));
        }
        const json = (await response.json()) as AdminModelsPayload;
        if (signal?.aborted) return;
        setPayload(json);
      } catch (err) {
        if (signal?.aborted) return;
        const currentLocale = localeRef.current;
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
    const controller = new AbortController();
    void loadModels(controller.signal);
    return () => controller.abort();
  }, [loadModels]);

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
      new: '1',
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

  return (
    <div className="space-y-5 pb-6">
      <PageHeader
        title={uiT('Models', '模型')}
        action={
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
        }
      />

      {scopedProvider && (
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0 space-y-0.5">
            <h2 className="text-lg font-semibold leading-snug text-foreground break-words">
              {scopedProvider.name}
            </h2>
            {scopedSummaryParts.length > 0 && (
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

      {error && (
        <Alert variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
            <span>{error}</span>
            <Button type="button" variant="outline" size="sm" onClick={() => void loadModels()}>
              {uiT('Retry', '重试')}
            </Button>
          </AlertDescription>
        </Alert>
      )}

      {loading && !payload ? (
        <TableSkeleton rows={4} columns={2} label={uiT('Loading platform models…', '正在加载模型列表…')} />
      ) : payload && payload.data.length > 0 ? (
        <ul
          className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border"
          aria-label={uiT('Platform models', '平台模型列表')}
        >
          {payload.data.map(entry => {
            const useHref = entry.ready_on_scope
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
                        setProgressTarget(entry);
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
                    {modelStageSubtitle(entry, uiT)}
                  </p>
                </div>

                <div className="flex shrink-0 items-center gap-2">
                  {entry.ready_on_scope && useHref ? (
                    <Button asChild variant="outline" size="sm">
                      <Link to={useHref}>{uiT('Use', '使用')}</Link>
                    </Button>
                  ) : (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={event => {
                        progressTriggerRef.current = event.currentTarget;
                        setProgressTarget(entry);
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
                      setDiscoveryTarget(item);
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
          const upcomingRetryLabel = formatDiscoveryTimestamp(upcomingRetryIso, locale, uiT);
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
                {upcomingRetryLabel && (
                  <p className="text-xs text-muted-foreground">
                    {uiF('Automatic retry {0}', [upcomingRetryLabel])}
                  </p>
                )}
              </div>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={event => {
                  discoveryTriggerRef.current = event.currentTarget;
                  setDiscoveryTarget(scopedProvider);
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
        onClose={() => setDiscoveryTarget(null)}
        onCloseAutoFocus={event => {
          if (!discoveryTriggerRef.current?.isConnected) return;
          event.preventDefault();
          discoveryTriggerRef.current.focus();
        }}
      />

      <Dialog
        open={Boolean(progressTarget)}
        onOpenChange={next => {
          if (!next) setProgressTarget(null);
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
            <DialogTitle>{progressTarget?.display_name}</DialogTitle>
            <DialogDescription className="font-mono text-xs break-all">
              {progressTarget?.canonical_model_id}
            </DialogDescription>
          </DialogHeader>

          {progressTarget && (
            <div className="space-y-4">
              {progressTarget.served_elsewhere && !progressTarget.ready_on_scope && (
                <p className="text-xs text-muted-foreground">
                  {uiT(
                    'This model is currently available through another configured provider, while this connection is not serving it yet.',
                    '该模型目前可由其他已配置供应商提供服务，但当前连接尚未就绪。',
                  )}
                </p>
              )}

              <ul className="divide-y divide-border rounded-lg border border-border">
                {progressTarget.sources.map(src => {
                  const keyLabel = formatKeyIdentity(
                    {
                      has_credential: true,
                      key_ordinal: src.key_ordinal,
                      credential_hint: src.credential_hint,
                    },
                    locale,
                    1,
                  );
                  const checkedAt = formatDiscoveryTimestamp(src.last_checked_at, locale, uiT);
                  const verifiedAt = formatDiscoveryTimestamp(src.last_verified_at, locale, uiT);
                  const nextCheckAt = formatDiscoveryTimestamp(src.next_check_at, locale, uiT);
                  const reason = localizeSourceError(src.error_code, uiT);
                  return (
                    <li key={`${src.vendor_id}:${src.upstream_model}`} className="space-y-2 p-3 text-sm">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="min-w-0">
                          <div className="font-medium text-foreground">{src.provider_name}</div>
                          <div className="text-xs text-muted-foreground">{keyLabel}</div>
                        </div>
                        <Badge variant={src.stage === 'ready' ? 'secondary' : 'outline'}>
                          {src.stage === 'ready'
                            ? uiT('Available', '可用')
                            : src.stage === 'checking_pricing'
                              ? uiT('Checking pricing', '正在核对价格')
                              : src.stage === 'verifying'
                                ? uiT('Verifying', '验证中')
                                : src.stage === 'restricted'
                                  ? uiT('Region restricted', '区域受限')
                                  : src.stage === 'paused'
                                    ? uiT('Paused', '已暂停')
                                    : uiT('Preparing', '准备中')}
                        </Badge>
                      </div>

                      <dl className="grid gap-1 text-xs">
                        {reason && (
                          <div className="flex justify-between gap-3">
                            <dt className="text-muted-foreground">{uiT('Status detail', '状态说明')}</dt>
                            <dd className="text-right text-foreground">{reason}</dd>
                          </div>
                        )}
                        {src.observed_model_version && (
                          <div className="flex justify-between gap-3">
                            <dt className="text-muted-foreground">{uiT('Observed version', '实测版本')}</dt>
                            <dd className="text-right font-mono text-foreground break-all">
                              {src.observed_model_version}
                            </dd>
                          </div>
                        )}
                        {verifiedAt && (
                          <div className="flex justify-between gap-3">
                            <dt className="text-muted-foreground">{uiT('Last verified', '最近验证')}</dt>
                            <dd className="text-right text-foreground">{verifiedAt}</dd>
                          </div>
                        )}
                        {checkedAt && (
                          <div className="flex justify-between gap-3">
                            <dt className="text-muted-foreground">{uiT('Last checked', '最近核对')}</dt>
                            <dd className="text-right text-foreground">{checkedAt}</dd>
                          </div>
                        )}
                        {nextCheckAt && (
                          <div className="flex justify-between gap-3">
                            <dt className="text-muted-foreground">{uiT('Next automatic check', '下次自动查询')}</dt>
                            <dd className="text-right text-foreground">{nextCheckAt}</dd>
                          </div>
                        )}
                      </dl>
                    </li>
                  );
                })}
              </ul>
            </div>
          )}

          <DialogFooter className="gap-2 sm:justify-end">
            {progressTarget?.ready_on_scope &&
              buildWorkspaceUseHref(progressTarget.canonical_model_id) && (
                <Button asChild variant="outline" onClick={() => setProgressTarget(null)}>
                  <Link to={buildWorkspaceUseHref(progressTarget.canonical_model_id)!}>
                    {uiT('Use', '使用')}
                  </Link>
                </Button>
              )}
            <Button type="button" onClick={() => setProgressTarget(null)}>
              {uiT('Close', '关闭')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
