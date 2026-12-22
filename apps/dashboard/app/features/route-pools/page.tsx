import { Empty, EmptyHeader, EmptyMedia, EmptyTitle, EmptyContent } from '@/components/ui/empty';
import { translateUI, useLocale, useLocale as useUILocale } from '@/shell/ui-locale';
import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import {
  IconArrowDown,
  IconArrowUp,
  IconChartBar,
  IconChevronDown,
  IconDots,
  IconHistory,
  IconPlayerPlay,
  IconPlus,
  IconRefresh,
  IconRoute,
  IconSparkles,
  IconTrash,
} from '@tabler/icons-react';
import ModelDirectory from '../provider-business/ModelDirectory';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { Link, useSearchParams, type LoaderFunctionArgs } from 'react-router';
import { loadCriticalRouteEndpoint, routeShouldRevalidate, useOptionalRouteLoaderData } from '@/lib/route-data';
import { canManagePlatform, useDashboardContext, type Organization } from '@/shell/dashboard-context';
import PageHeader from '@/components/PageHeader';
import { ListRowsSkeleton, MetricStripSkeleton, TableSkeleton } from '@/components/PageSkeletons';
import { fetchQuery, invalidateQueries, peekQuery } from '@/lib/query-cache';
import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Textarea } from '@/components/ui/textarea';
import { request, ProviderRequestError, writeMayHaveCommitted, type ProviderConnection, type ProviderModel } from '@/features/providers/api';
import {
  comparablePool,
  computeWinningTierShares,
  encodePoolReference,
  formatDate,
  formatNanos,
  formatRatePerMillion,
  poolScopeLabel,
  type DiscoveredRoute,
  type ProtocolOption,
  type ScopeFilter,
} from './pool-utils';
import type {
  ModelRoutePool,
  ModelRoutePoolAudit,
  ModelRoutePoolBillingMode,
  ModelRoutePoolCandidate,
  ModelRoutePoolDefaultAction,
  ModelRoutePoolPreviewInput,
  ModelRoutePoolPreviewResult,
  ModelRoutePoolRevision,
  ModelRoutePoolRule,
  ModelRoutePoolRuleConditions,
} from '@niu-io/sdk/admin';

const POOLS_INDEX_PATH = '/api/v1/admin/routing/index?limit=50';

export function clientLoader(args: LoaderFunctionArgs) {
  return loadCriticalRouteEndpoint(args, ({ snapshot }) => ({
    authorized: canManagePlatform(snapshot.session),
    endpoint: POOLS_INDEX_PATH,
  }));
}

export const shouldRevalidate = routeShouldRevalidate;

export default function RoutePoolsPage() {
  useOptionalRouteLoaderData();
  const { token, organizations } = useDashboardContext();
  const [params,setParams]=useSearchParams();
  const {t}=useLocale();
  return <Tabs value={params.get('view')==='custom'?'custom':'models'} onValueChange={value=>{
    const next=new URLSearchParams(params);
    if(value==='custom') next.set('view','custom'); else next.delete('view');
    setParams(next);
  }}>
    <TabsList variant="line" aria-label={t('Models','模型')}>
      <TabsTrigger value="models">{t('Provider models','供应商模型')}</TabsTrigger>
      <TabsTrigger value="custom">{t('Custom models','自定义模型')}</TabsTrigger>
    </TabsList>
    <TabsContent value="models"><ModelDirectory key={token}/></TabsContent>
    <TabsContent value="custom"><RoutePoolsView key={token} token={token} organizations={organizations}/></TabsContent>
  </Tabs>;
}
type PoolsIndexPage = { data: ModelRoutePool[]; has_more: boolean; next_after: string | null };

function RoutePoolsView({ token, organizations }: { token: string; organizations: Organization[] }) {
  const { t: uiT, format: uiF } = useUILocale();
  const { t } = useLocale();
  const scope = token || 'public';
  const initialPage = token ? peekQuery<PoolsIndexPage>(scope, POOLS_INDEX_PATH) : undefined;
  const initialValid = initialPage && Array.isArray(initialPage.data) ? initialPage : undefined;
  const [pools, setPools] = useState<ModelRoutePool[]>(() => initialValid?.data.filter(pool => !pool.provider_managed) ?? []);
  const [cursor, setCursor] = useState<string | null>(() => initialValid?.has_more ? initialValid.next_after : null);
  const [loading, setLoading] = useState(() => Boolean(token && !initialValid));
  const [error, setError] = useState('');
  const [failedCursor, setFailedCursor] = useState<string | undefined>(undefined);
  const [filter, setFilter] = useState('');
  const [scopeFilter, setScopeFilter] = useState<ScopeFilter>('all');
  const [notice, setNotice] = useState('');
  const [editing, setEditing] = useState<ModelRoutePool | 'new' | null>(null);
  const [historyPool, setHistoryPool] = useState<ModelRoutePool | null>(null);
  const [previewPool, setPreviewPool] = useState<ModelRoutePool | null>(null);
  const [auditPool, setAuditPool] = useState<ModelRoutePool | null>(null);
  const filterInput = useRef<HTMLInputElement>(null);
  const activeRequest = useRef<AbortController | null>(null);
  const dialogTriggerRef = useRef<HTMLButtonElement | null>(null);

  const scopeLabels: Record<ScopeFilter, string> = {
    all: t('All scopes', '全部范围'),
    shared: t('Shared custom models', '平台共享自定义模型'),
    organization: t('Organization custom models', '组织专属自定义模型'),
  };

  async function loadPools(after?: string, force = true) {
    activeRequest.current?.abort();
    const controller = new AbortController();
    activeRequest.current = controller;
    if (after || force || !initialValid) setLoading(true);
    setError('');
    setFailedCursor(undefined);
    let nextAfter = after;
    let collected: ModelRoutePool[] = [];
    let hasMore = false;
    let finalCursor: string | null = null;
    try {
      // Drain leading pages that contain only provider-managed pools in one
      // continuous loading cycle (bounded) instead of flickering via effects.
      for (let pageIndex = 0; pageIndex < 20; pageIndex += 1) {
        const query = new URLSearchParams({ limit: '50' });
        if (nextAfter) query.set('after', nextAfter);
        const path = '/api/v1/admin/routing/index?' + query.toString();
        const result = nextAfter
          ? await request<PoolsIndexPage>(token, path, 'GET', undefined, controller.signal)
          : await fetchQuery<PoolsIndexPage>(
              scope,
              path,
              signal => request<PoolsIndexPage>(token, path, 'GET', undefined, signal),
              { signal: controller.signal, force, awaitRevalidate: true },
            );
        if (controller.signal.aborted) return;
        if (!Array.isArray(result.data) || (nextAfter && result.next_after === nextAfter)) {
          throw new Error(t('Custom model page did not advance. Refresh the list.', '自定义模型分页未推进，请刷新列表。'));
        }
        const custom = result.data.filter(pool => !pool.provider_managed);
        for (const row of custom) {
          if (!collected.some(item => item.alias === row.alias)) collected.push(row);
        }
        hasMore = Boolean(result.has_more && result.next_after);
        finalCursor = hasMore ? result.next_after : null;
        if (after || collected.length > 0 || !hasMore) break;
        nextAfter = finalCursor ?? undefined;
      }
      setPools(current => {
        if (!after) return collected;
        return [...current, ...collected.filter(row => !current.some(item => item.alias === row.alias))];
      });
      setCursor(finalCursor);
    } catch (reason) {
      if (!after) invalidateQueries(POOLS_INDEX_PATH);
      if (!controller.signal.aborted) {
        setFailedCursor(after);
        setError(reason instanceof Error ? reason.message : t('Custom models could not be loaded.', '无法加载自定义模型列表。'));
      }
    } finally {
      if (!controller.signal.aborted) setLoading(false);
    }
  }

  useEffect(() => {
    void loadPools(undefined, false);
    return () => activeRequest.current?.abort();
  }, [token]);

  useEffect(() => {
    if (cursor && !loading && !error && (filter.trim() || scopeFilter !== 'all')) void loadPools(cursor);
  }, [cursor, loading, error, filter, scopeFilter]);

  const visiblePools = useMemo(() => {
    const query = filter.trim().toLowerCase();
    return pools.filter(pool => {
      if (scopeFilter === 'shared' && pool.organization_id !== null) return false;
      if (scopeFilter === 'organization' && pool.organization_id === null) return false;
      if (!query) return true;
      const scopeName = poolScopeLabel(pool.organization_id, organizations, t).toLowerCase();
      const candidateAliases = pool.candidates.map(candidate => candidate.alias.toLowerCase()).join(' ');
      const displayName = (pool.display_name ?? '').toLowerCase();
      return (
        pool.alias.toLowerCase().includes(query) ||
        displayName.includes(query) ||
        scopeName.includes(query) ||
        candidateAliases.includes(query)
      );
    });
  }, [pools, filter, scopeFilter, organizations, t]);

  return (
    <div className="empty-region space-y-6">
      <PageHeader
        title={t('Custom models', '自定义模型')}
        action={
          <Button
            disabled={loading}
            aria-label={uiT("Create custom model", "创建自定义模型")}
            onClick={event => {
              dialogTriggerRef.current = event.currentTarget;
              setNotice('');
              setEditing('new');
            }}
          >
            <IconPlus className="size-4" />
            {t('Create custom model', '创建自定义模型')}
          </Button>
        }
      />
      {(pools.length > 0 || Boolean(filter.trim()) || scopeFilter !== 'all') && <div className="flex flex-wrap items-center gap-3">
        <Popover>
          <PopoverTrigger asChild>
            <Button variant="ghost" size="sm">
              {t('How routing & billing work', '路由与计费说明')}
            </Button>
          </PopoverTrigger>
          <PopoverContent align="start" className="w-80 space-y-3 text-sm">
            <h2 className="font-semibold">{t('Routing rules, billing modes & audit', '条件路由、计费模式与策略审计')}</h2>
            <p>
              {t(
                'Callers invoke the custom model alias directly as the model field in /v1/chat/completions, /v1/responses, /v1/messages, or /v1/embeddings.',
                '调用方可在 /v1/chat/completions、/v1/responses、/v1/messages 或 /v1/embeddings 中直接将该自定义模型别名作为 model 参数调用。',
              )}
            </p>
            <p>
              {t(
                'Ordered routing rules match request attributes (vision, tools, structured output, reasoning, token bounds) first; unmatched traffic uses the default candidates. Highest priority wins and weights split traffic.',
                '系统按顺序匹配条件分流规则（视觉输入、工具调用、结构化输出、推理、Token 区间），未命中的请求回退到默认候选模型。最高优先级层级胜出并按权重分配流量。',
              )}
            </p>
            <p>
              {t(
                'Choose Unified custom model price to sell this model at one retail tariff, or Per-candidate price to bill customers at whichever candidate model handled the request.',
                '可选择“按自定义模型统一定价”将其作为自定义模型售卖，或选择“按命中候选模型分别计费”按实际命中的底层模型扣费。',
              )}
            </p>
          </PopoverContent>
        </Popover>
        <Input
              ref={filterInput}
              className="w-full sm:w-64"
              type="search"
              aria-label={uiT("Filter custom models", "筛选自定义模型")}
              placeholder={t('Filter by custom model or candidate alias', '按自定义模型名称或候选模型筛选')}
              value={filter}
              onChange={event => setFilter(event.target.value)}
            />

        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="outline" aria-label={uiT("Custom model scope filter", "筛选自定义模型范围")}>
              {scopeLabels[scopeFilter]}
              <IconChevronDown size={16} />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start">
            <DropdownMenuLabel>{t('Custom model scope', '自定义模型范围')}</DropdownMenuLabel>
            <DropdownMenuRadioGroup value={scopeFilter} onValueChange={value => setScopeFilter(value as ScopeFilter)}>
              {(Object.entries(scopeLabels) as Array<[ScopeFilter, string]>).map(([value, label]) => (
                <DropdownMenuRadioItem key={value} value={value}>
                  {label}
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
          </DropdownMenuContent>
        </DropdownMenu>

        <Button variant="outline" disabled={loading} onClick={() => void loadPools()}>
          <IconRefresh size={16} />
          {t('Refresh custom models', '刷新列表')}
        </Button>
      </div>}

      {notice && (
        <Alert>
          <AlertDescription>{notice}</AlertDescription>
        </Alert>
      )}

      {error && (
        <Alert variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
            <span>{uiT(error)}</span>
            <Button variant="outline" size="sm" disabled={loading} onClick={() => void loadPools(failedCursor)}>
              {t('Retry custom models', '重试')}
            </Button>
          </AlertDescription>
        </Alert>
      )}

      {loading && pools.length === 0 ? (
        <TableSkeleton columns={5} rows={5} label={t('Loading custom models…', '正在加载自定义模型…')} />
      ) : visiblePools.length > 0 ? (
        <div className="@container"><Table className="@max-[64rem]:block" aria-label={uiT("Custom models", "自定义模型")}>
          <TableHeader className="@max-[64rem]:sr-only">
            <TableRow>
              <TableHead>{t('Custom model alias & identity', '自定义模型别名与标识')}</TableHead>
              <TableHead className="hidden @[64rem]:table-cell">{t('Scope & billing', '范围与计费策略')}</TableHead>
              <TableHead>{t('Routing & candidate routes', '分流规则与候选模型')}</TableHead>
              <TableHead className="hidden @[64rem]:table-cell">{t('Status', '状态')}</TableHead>
              <TableHead className="@[64rem]:w-32 @[64rem]:text-right">{t('Actions', '操作')}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody className="@max-[64rem]:block @max-[64rem]:divide-y">
            {visiblePools.map(pool => {
              const sortedCandidates = [...pool.candidates].sort(
                (a, b) => b.priority - a.priority || b.weight - a.weight || a.alias.localeCompare(b.alias),
              );
              const winningShares = computeWinningTierShares(pool.candidates);
              const enabledCandidates = pool.candidates.filter(candidate => candidate.enabled).length;
              const enabledRules = (pool.rules ?? []).filter(rule => rule.enabled).length;
              const scopeName = poolScopeLabel(pool.organization_id, organizations, t);
              const missingSellingPrice =
                pool.enabled &&
                enabledCandidates > 0 &&
                (pool.callable_status === 'missing_selling_price' || pool.selling_price_ready === false);
              const statusLabel = !pool.enabled
                ? t('Disabled', '已停用')
                : enabledCandidates === 0
                  ? t('No active candidates', '无启用候选')
                  : missingSellingPrice
                    ? t('Missing selling price', '缺少统一售价')
                    : t('Enabled', '已启用');
              const statusVariant =
                !pool.enabled || enabledCandidates === 0
                  ? 'outline'
                  : missingSellingPrice
                    ? 'destructive'
                    : 'secondary';
              const billingLabel =
                pool.billing_mode === 'candidate_tariff'
                  ? t('Per-candidate billing', '按命中模型分别计费')
                  : t('Unified custom model price', '按自定义模型统一定价');
              return (
                <TableRow
                  key={pool.alias}
                  className="cursor-pointer hover:bg-muted/45 @max-[64rem]:block @max-[64rem]:space-y-2.5 @max-[64rem]:py-3.5"
                  onClick={event => {
                    if (shouldIgnoreRowNavigation(event) || loading) return;
                    dialogTriggerRef.current = event.currentTarget.querySelector('button');
                    setNotice('');
                    setEditing(pool);
                  }}
                >
                  <TableCell className="align-top whitespace-normal @max-[64rem]:block @max-[64rem]:border-b-0 @max-[64rem]:p-0">
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <IconRoute size={16} className="shrink-0 text-muted-foreground" aria-hidden="true" />
                        <strong className="break-words font-medium">{pool.alias}</strong>
                      </div>
                      <Badge
                        variant={statusVariant}
                        className="@[64rem]:hidden"
                      >
                        {statusLabel}
                      </Badge>
                    </div>
                    {pool.display_name && (
                      <p className="mt-0.5 text-xs font-medium text-foreground/80">{pool.display_name}</p>
                    )}
                    <div className="mt-1 flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
                      <span className="@[64rem]:hidden">{scopeName} · {billingLabel}</span>
                      {!pool.organization_id && pool.public_catalog && (
                        <Badge variant="secondary" className="text-[11px] font-normal">
                          {t('Public catalog', '公开目录')}
                        </Badge>
                      )}
                    </div>
                  </TableCell>
                  <TableCell className="hidden align-top whitespace-normal @[64rem]:table-cell">
                    <div className="flex flex-wrap gap-1.5">
                      <Badge variant="outline">{scopeName}</Badge>
                      <Badge variant="secondary" className="font-normal">
                        {billingLabel}
                      </Badge>
                    </div>

                  </TableCell>
                  <TableCell className="align-top whitespace-normal @max-[64rem]:block @max-[64rem]:border-b-0 @max-[64rem]:p-0">
                    <div className="flex flex-wrap gap-1.5">
                      {enabledRules > 0 && (
                        <Badge variant="secondary" className="font-normal">
                          <IconSparkles size={12} className="mr-1" />
                          {t(`${enabledRules} routing rule${enabledRules === 1 ? '' : 's'}`, `${enabledRules} 条条件分流规则`)}
                        </Badge>
                      )}
                      {sortedCandidates.map(candidate => {
                        const share = winningShares.get(candidate.alias);
                        return (
                          <Badge
                            key={candidate.alias}
                            variant={candidate.enabled ? 'secondary' : 'outline'}
                            className="max-w-full font-normal"
                          >
                            <span className="truncate">{candidate.alias}</span>
                            <span className="ml-1 shrink-0 text-xs text-muted-foreground">
                              P{candidate.priority} · W{candidate.weight}
                              {share !== undefined ? ` (${share}%)` : ''}
                              {!candidate.enabled ? uiT("· off") : ''}
                            </span>
                          </Badge>
                        );
                      })}
                    </div>
                    <p className="mt-1.5 text-xs text-muted-foreground">
                      {t(
                        `${enabledCandidates} of ${pool.candidates.length} candidate${pool.candidates.length === 1 ? '' : 's'} enabled`,
                        `已启用 ${enabledCandidates} / ${pool.candidates.length} 个候选模型`,
                      )}
                      {pool.default_action === 'reject' &&
                        ` · ${t('Rejects requests when no rule matches', '未命中规则时拒绝请求')}`}
                    </p>
                  </TableCell>
                  <TableCell className="hidden align-top whitespace-normal @[64rem]:table-cell">
                    <div className="space-y-1">
                      <Badge variant={statusVariant}>
                        {statusLabel}
                      </Badge>
                      {missingSellingPrice && (
                        <p className="text-xs text-destructive">
                          <Link className="underline" to="/admin/pricing">
                            {t('Publish selling price', '去发布售价')}
                          </Link>
                        </p>
                      )}
                    </div>
                  </TableCell>
                  <TableCell className="align-top @max-[64rem]:block @max-[64rem]:p-0">
                    <div className="flex items-center justify-end gap-1.5">
                      <Button
                        variant="outline"
                        size="sm"
                        disabled={loading}
                        aria-label={uiT("Edit custom model", "编辑自定义模型")}
                        onClick={event => {
                          dialogTriggerRef.current = event.currentTarget;
                          setNotice('');
                          setEditing(pool);
                        }}
                      >
                        {t('Edit custom model', '编辑')}
                      </Button>
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button
                            variant="ghost"
                            size="icon-sm"
                            disabled={loading}
                            aria-label={uiF("More actions for {0}", [pool.alias])}
                            onClick={event => { dialogTriggerRef.current = event.currentTarget; }}
                          >
                            <IconDots size={16} aria-hidden="true" />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end">
                          <DropdownMenuItem
                            aria-label={uiF("Audit {0}", [pool.alias])}
                            onSelect={() => setAuditPool(pool)}
                          >
                            <IconChartBar size={15} />
                            {t('Audit', '策略审计')}
                          </DropdownMenuItem>
                          <DropdownMenuItem
                            aria-label={uiF("Preview {0}", [pool.alias])}
                            onSelect={() => setPreviewPool(pool)}
                          >
                            <IconPlayerPlay size={15} />
                            {t('Preview', '预览')}
                          </DropdownMenuItem>
                          <DropdownMenuItem
                            aria-label={uiF("History {0}", [pool.alias])}
                            onSelect={() => setHistoryPool(pool)}
                          >
                            <IconHistory size={15} />
                            {t('History', '历史')}
                          </DropdownMenuItem>
                        </DropdownMenuContent>
                      </DropdownMenu>
                    </div>
                  </TableCell>
                </TableRow>
              );
            })}
          </TableBody>
        </Table></div>
      ) : (
        !error && !cursor && (
          <Empty>
            <EmptyHeader><EmptyMedia variant="icon"><IconRoute size={20} aria-hidden="true" /></EmptyMedia><EmptyTitle>
              {pools.length > 0
                ? t('No custom models match the current filter.', '没有符合当前筛选条件的自定义模型。')
                : t('No custom models configured yet.', '尚未配置任何自定义模型。')}
            </EmptyTitle>
            </EmptyHeader>
            {pools.length > 0 && <EmptyContent>
              <Button variant="outline" onClick={() => {
                setFilter('');
                setScopeFilter('all');
                filterInput.current?.focus();
              }}>
                {t('Clear filters', '清空筛选')}
              </Button>
            </EmptyContent>}
          </Empty>
        )
      )}

      {cursor && (
        <Button variant="outline" disabled={loading} onClick={() => void loadPools(cursor)}>
          {t('More custom models', '加载更多自定义模型')}
        </Button>
      )}

      {editing !== null && (
        <RoutePoolEditorDialog
          token={token}
          organizations={organizations}
          initial={editing === 'new' ? null : editing}
          triggerRef={dialogTriggerRef}
          onClose={() => setEditing(null)}
          onSaved={message => {
            setEditing(null);
            setNotice(message);
            invalidateQueries('/api/v1/admin/routing');
            invalidateQueries('/api/v1/models');
            invalidateQueries('/api/v1/admin/pricing');
            void loadPools();
          }}
        />
      )}

      {historyPool !== null && (
        <RoutePoolHistoryDialog
          token={token}
          pool={historyPool}
          organizations={organizations}
          triggerRef={dialogTriggerRef}
          onClose={() => setHistoryPool(null)}
          onRestore={snapshot => {
            setHistoryPool(null);
            setEditing({
              ...snapshot,
              revision: historyPool.revision,
            });
          }}
        />
      )}

      {previewPool !== null && (
        <RoutePoolPreviewDialog
          token={token}
          pool={previewPool}
          triggerRef={dialogTriggerRef}
          onClose={() => setPreviewPool(null)}
        />
      )}

      {auditPool !== null && (
        <RoutePoolAuditDialog
          token={token}
          pool={auditPool}
          triggerRef={dialogTriggerRef}
          onClose={() => setAuditPool(null)}
        />
      )}
    </div>
  );
}

function RoutePoolEditorDialog({
  token,
  organizations,
  initial,
  triggerRef,
  onClose,
  onSaved,
}: {
  token: string;
  organizations: Organization[];
  initial: ModelRoutePool | null;
  triggerRef: React.RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onSaved: (message: string) => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const { t } = useLocale();
  const [base, setBase] = useState(initial);
  const isNew = base === null;
  const [alias, setAlias] = useState(base?.alias ?? '');
  const [displayName, setDisplayName] = useState(base?.display_name ?? '');
  const [description, setDescription] = useState(base?.description ?? '');
  const [organizationId, setOrganizationId] = useState<string | null>(base?.organization_id ?? null);
  const [publicCatalog, setPublicCatalog] = useState(base ? Boolean(base.public_catalog) : false);
  const [billingMode, setBillingMode] = useState<ModelRoutePoolBillingMode>(base?.billing_mode ?? 'pool_tariff');
  const [enabled, setEnabled] = useState(base?.enabled ?? true);
  const [candidates, setCandidates] = useState<ModelRoutePoolCandidate[]>(
    base?.candidates.length
      ? base.candidates.map(candidate => ({ ...candidate }))
      : [{ alias: '', priority: 100, weight: 1000, enabled: true }],
  );
  const [rules, setRules] = useState<ModelRoutePoolRule[]>(
    (base?.rules ?? []).map(rule => ({
      ...rule,
      conditions: { ...rule.conditions },
      candidates: rule.candidates.map(c => ({ ...c })),
    })),
  );
  const [defaultAction, setDefaultAction] = useState<ModelRoutePoolDefaultAction>(base?.default_action ?? 'candidates');
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState('');
  const [writeUncertain, setWriteUncertain] = useState(false);
  const [identityLocked, setIdentityLocked] = useState(false);
  const [recoveryNotice, setRecoveryNotice] = useState('');
  const [savedConflict, setSavedConflict] = useState<ModelRoutePool | null>(null);
  const conflictHeading = useRef<HTMLHeadingElement | null>(null);
  useEffect(() => { if (savedConflict) conflictHeading.current?.focus(); }, [savedConflict]);
  const pendingAlias = useRef('');
  const attemptedPayload = useRef<Record<string, unknown> | null>(null);
  const [candidateQuery, setCandidateQuery] = useState('');
  const [discoveredRoutes, setDiscoveredRoutes] = useState<DiscoveredRoute[]>([]);
  const [discoveryIncomplete, setDiscoveryIncomplete] = useState(false);
  const [discoveryAttempt, setDiscoveryAttempt] = useState(0);
  const [discovering, setDiscovering] = useState(true);
  const rejectedCandidates = useRef<string[]>([]);
  const [missingPriceAlias, setMissingPriceAlias] = useState('');

  useEffect(() => {
    if (!missingPriceAlias) return;
    const control = document.querySelector<HTMLElement>('[aria-describedby="candidate-price-error"]');
    control?.focus({ preventScroll: true });
    control?.scrollIntoView({ block: 'center', behavior: 'instant' });
  }, [missingPriceAlias]);

  useEffect(() => {
    const controller = new AbortController();
    setDiscovering(true);
    void (async () => {
      try {
        const providerResult = await request<{ data: ProviderConnection[] }>(token, '/api/v1/admin/providers/connections', 'GET', undefined, controller.signal);
        if (controller.signal.aborted) return;
        if (!Array.isArray(providerResult.data)) throw new Error('Invalid Provider list');
        const modelLists: DiscoveredRoute[][] = [];
        let incomplete = false;
        // Discover every connection while bounding concurrent upstream requests.
        for (let offset = 0; offset < providerResult.data.length; offset += 12) {
          const batch = await Promise.all(
          providerResult.data.slice(offset, offset + 12).map(async provider => {
            try {
              const models = await request<{ data: ProviderModel[] }>(
                token,
                `/api/v1/admin/providers/connections/${encodeURIComponent(provider.id)}/models`,
                'GET',
                undefined,
                controller.signal,
              );
              return (models.data ?? [])
                .filter(model => !model.capabilities?.video_schema)
                .map(model => ({
                  alias: model.alias,
                  providerName: provider.name,
                  upstreamModel: model.upstream_model,
                  ownerFunded: Boolean(model.owner_funded ?? provider.owner_funded),
                  priced: model.pricing != null || model.has_text_offer,
                }));
            } catch {
              return null;
            }
          }),
          );
          if (controller.signal.aborted) return;
          incomplete ||= batch.some(models => models === null);
          modelLists.push(...batch.filter((models): models is DiscoveredRoute[] => models !== null));
        }
        const byAlias = new Map<string, DiscoveredRoute>();
        for (const row of modelLists.flat()) {
          if (!byAlias.has(row.alias)) byAlias.set(row.alias, row);
        }
        setDiscoveredRoutes([...byAlias.values()].sort((a, b) => a.alias.localeCompare(b.alias)));
        const missing = rejectedCandidates.current.find(alias => {
          const route = byAlias.get(alias);
          return route && !route.ownerFunded && route.priced === false;
        });
        rejectedCandidates.current = [];
        if (missing) {
          setMissingPriceAlias(missing);
          setFormError('');
        }
        setDiscoveryIncomplete(incomplete);
      } catch {
        if (!controller.signal.aborted) setDiscoveryIncomplete(true);
      } finally {
        if (!controller.signal.aborted) setDiscovering(false);
      }
    })();
    return () => controller.abort();
  }, [token, discoveryAttempt]);

  const winningShares = useMemo(() => computeWinningTierShares(candidates), [candidates]);

  function updateCandidate(index: number, patch: Partial<ModelRoutePoolCandidate>) {
    if (patch.alias && candidates[index]?.alias === missingPriceAlias) setMissingPriceAlias('');
    setCandidates(current => current.map((row, rowIndex) => (rowIndex === index ? { ...row, ...patch } : row)));
  }

  function addCandidate() {
    if (candidates.length >= 64) return;
    setCandidates(current => [...current, { alias: '', priority: 50, weight: 1000, enabled: true }]);
  }

  function removeCandidate(index: number) {
    if (candidates.length <= 1) return;
    setCandidates(current => current.filter((_, rowIndex) => rowIndex !== index));
  }

  function addRule(preset?: 'vision' | 'tools' | 'long_context' | 'reasoning') {
    if (rules.length >= 32) return;
    const defaultCandidateAlias = candidates.find(c => c.alias.trim())?.alias.trim() ?? '';
    const nextIndex = rules.length + 1;
    let id = `rule-${nextIndex}`;
    while (rules.some(r => r.id === id)) {
      id = `rule-${nextIndex}-${Math.floor(Math.random() * 900 + 100)}`;
    }
    let name = t(`Rule ${nextIndex}`, `规则 ${nextIndex}`);
    let conditions: ModelRoutePoolRuleConditions = {};
    if (preset === 'vision') {
      name = t('Vision & multimodal requests', '视觉与多模态输入分流');
      conditions = { vision: true };
    } else if (preset === 'tools') {
      name = t('Tool calling & structured JSON', '工具调用与结构化输出分流');
      conditions = { tools: true };
    } else if (preset === 'long_context') {
      name = t('Long-context tier (>= 32k input tokens)', '长上下文分流 (>= 32k 输入 Token)');
      conditions = { min_input_tokens: 32000 };
    } else if (preset === 'reasoning') {
      name = t('Deep reasoning requests', '深度推理请求分流');
      conditions = { reasoning: true };
    }
    setRules(current => [
      ...current,
      {
        id,
        name,
        enabled: true,
        conditions,
        candidates: [{ alias: defaultCandidateAlias, priority: 100, weight: 1000, enabled: true }],
      },
    ]);
  }

  function updateRule(ruleIndex: number, patch: Partial<ModelRoutePoolRule>) {
    setRules(current => current.map((r, idx) => (idx === ruleIndex ? { ...r, ...patch } : r)));
  }

  function updateRuleConditions(ruleIndex: number, patch: Partial<ModelRoutePoolRuleConditions>) {
    setRules(current =>
      current.map((r, idx) => (idx === ruleIndex ? { ...r, conditions: { ...r.conditions, ...patch } } : r)),
    );
  }

  function moveRule(ruleIndex: number, direction: -1 | 1) {
    const target = ruleIndex + direction;
    if (target < 0 || target >= rules.length) return;
    setRules(current => {
      const copy = [...current];
      const [item] = copy.splice(ruleIndex, 1);
      copy.splice(target, 0, item);
      return copy;
    });
  }

  function removeRule(ruleIndex: number) {
    setRules(current => current.filter((_, idx) => idx !== ruleIndex));
  }

  function updateRuleCandidate(ruleIndex: number, candIndex: number, patch: Partial<ModelRoutePoolCandidate>) {
    setRules(current =>
      current.map((r, idx) =>
        idx === ruleIndex
          ? {
              ...r,
              candidates: r.candidates.map((c, cIdx) => (cIdx === candIndex ? { ...c, ...patch } : c)),
            }
          : r,
      ),
    );
  }

  function addRuleCandidate(ruleIndex: number) {
    setRules(current =>
      current.map((r, idx) =>
        idx === ruleIndex && r.candidates.length < 64
          ? {
              ...r,
              candidates: [...r.candidates, { alias: '', priority: 50, weight: 1000, enabled: true }],
            }
          : r,
      ),
    );
  }

  function removeRuleCandidate(ruleIndex: number, candIndex: number) {
    setRules(current =>
      current.map((r, idx) =>
        idx === ruleIndex && r.candidates.length > 1
          ? {
              ...r,
              candidates: r.candidates.filter((_, cIdx) => cIdx !== candIndex),
            }
          : r,
      ),
    );
  }

  async function handleSubmit(event: FormEvent) {
    event.preventDefault();
    if (busy || writeUncertain) return;
    const trimmedAlias = alias.trim();
    if (!trimmedAlias || trimmedAlias.length > 200 || !/^[!-~]+$/.test(trimmedAlias)) {
      setFormError(t('Enter an ASCII model alias between 1 and 200 characters without spaces.', '请输入 1 到 200 个字符且不含空格的 ASCII 自定义模型别名。'));
      return;
    }
    if (trimmedAlias.startsWith('codex/')) {
      setFormError(t('Model aliases cannot start with codex/.', '自定义模型别名不能以 codex/ 开头。'));
      return;
    }
    const normalizedCandidates: ModelRoutePoolCandidate[] = [];
    const seenAliases = new Set<string>();
    for (const candidate of candidates) {
      const candidateAlias = candidate.alias.trim();
      if (!candidateAlias || candidateAlias.length > 200) {
        setFormError(t('Every candidate model must specify a valid model mapping alias.', '每个候选模型都必须指定有效的模型映射别名。'));
        return;
      }
      const route = discoveredRoutes.find(item => item.alias === candidateAlias);
      if (route && !route.ownerFunded && route.priced === false) {
        setMissingPriceAlias(candidateAlias);
        setFormError('');
        return;
      }
      if (seenAliases.has(candidateAlias)) {
        setFormError(t(`Duplicate candidate alias "${candidateAlias}". Each candidate in a custom model must be unique.`, `候选模型别名 "${candidateAlias}" 重复。同一自定义模型中的候选模型必须唯一。`));
        return;
      }
      seenAliases.add(candidateAlias);
      if (!Number.isInteger(candidate.priority) || candidate.priority < -1000 || candidate.priority > 1000) {
        setFormError(t('Candidate priority must be an integer between -1000 and 1000.', '候选优先级必须是 -1000 到 1000 之间的整数。'));
        return;
      }
      if (!Number.isInteger(candidate.weight) || candidate.weight < 1 || candidate.weight > 10000) {
        setFormError(t('Candidate weight must be an integer between 1 and 10000.', '候选权重必须是 1 到 10000 之间的整数。'));
        return;
      }
      normalizedCandidates.push({
        alias: candidateAlias,
        priority: candidate.priority,
        weight: candidate.weight,
        enabled: candidate.enabled,
      });
    }

    const normalizedRules: ModelRoutePoolRule[] = [];
    for (const rule of rules) {
      const trimmedName = rule.name.trim();
      if (!trimmedName || trimmedName.length > 120) {
        setFormError(t('Each routing rule requires a name up to 120 characters.', '每条分流规则都需要填写 120 字符以内的名称。'));
        return;
      }
      const ruleCands: ModelRoutePoolCandidate[] = [];
      const seenRuleAliases = new Set<string>();
      for (const rc of rule.candidates) {
        const rcAlias = rc.alias.trim();
        if (!rcAlias || !seenAliases.has(rcAlias)) {
          setFormError(
            t(
              `Rule "${trimmedName}" candidate "${rcAlias || '(empty)'}" must also be listed in the custom model's candidates.`,
              `规则“${trimmedName}”中的候选模型“${rcAlias || '(空)'}”必须包含在自定义模型的候选列表中。`,
            ),
          );
          return;
        }
        if (seenRuleAliases.has(rcAlias)) {
          setFormError(t(`Duplicate candidate "${rcAlias}" in rule "${trimmedName}".`, `规则“${trimmedName}”中包含重复候选模型“${rcAlias}”。`));
          return;
        }
        seenRuleAliases.add(rcAlias);
        ruleCands.push({
          alias: rcAlias,
          priority: rc.priority,
          weight: rc.weight,
          enabled: rc.enabled,
        });
      }
      normalizedRules.push({
        id: rule.id.trim() || `rule-${normalizedRules.length + 1}`,
        name: trimmedName,
        enabled: rule.enabled,
        conditions: rule.conditions,
        candidates: ruleCands,
      });
    }

    const payload: Record<string, unknown> = {
      alias: trimmedAlias,
      organization_id: organizationId,
      enabled,
      expected_revision: base ? base.revision : 0,
      candidates: normalizedCandidates,
    };
    if (base?.display_name != null || displayName.trim() !== '') {
      payload.display_name = displayName.trim() || null;
    }
    if (base?.description != null || description.trim() !== '') {
      payload.description = description.trim() || null;
    }
    payload.public_catalog = organizationId === null ? publicCatalog : false;
    if (base?.billing_mode !== undefined || billingMode !== 'pool_tariff') {
      payload.billing_mode = billingMode;
    }
    if (base?.rules !== undefined || normalizedRules.length > 0) {
      payload.rules = normalizedRules;
    }
    if (base?.default_action !== undefined || defaultAction !== 'candidates') {
      payload.default_action = defaultAction;
    }

    setBusy(true);
    setFormError('');
    setRecoveryNotice('');
    setSavedConflict(null);
    pendingAlias.current = trimmedAlias;
    attemptedPayload.current = payload;
    try {
      await request<{ data: { revision: number } }>(token, '/api/v1/admin/routing', 'PUT', payload);
      onSaved(
        t(
          `Saved custom model "${trimmedAlias}".`,
          `已保存并发布自定义模型“${trimmedAlias}”。`,
        ),
      );
    } catch (reason) {
      if (writeMayHaveCommitted(reason)) {
        setIdentityLocked(true);
        setWriteUncertain(true);
        setFormError(
          t(
            `Custom model "${trimmedAlias}" write could not be confirmed. Your draft is preserved. Check the saved state before trying again.`,
            `无法确认自定义模型“${trimmedAlias}”是否已保存。草稿仍在，请先检查已保存的状态再重试。`,
          ),
        );
        return;
      }
      if (reason instanceof ProviderRequestError && reason.status === 409) {
        setIdentityLocked(true);
        setWriteUncertain(true);
        setFormError(
          t(
            'This custom model changed in another session or already exists. Your draft is preserved; check the saved state.',
            '该自定义模型已在其他会话中更改或已存在。草稿仍在，请检查已保存的状态。',
          ),
        );
      } else {
        if (reason instanceof ProviderRequestError && reason.errorType === 'candidate_price_missing') {
          rejectedCandidates.current = normalizedCandidates.map(candidate => candidate.alias);
          setDiscoveryAttempt(previous => previous + 1);
        }
        setFormError(reason instanceof Error ? reason.message : t('Could not save custom model.', '无法保存自定义模型。'));
      }
    } finally {
      setBusy(false);
    }
  }

  async function checkSavedState() {
    if (busy || !writeUncertain || !pendingAlias.current) return;
    setBusy(true);
    setSavedConflict(null);
    try {
      let current: ModelRoutePool | null;
      try {
        const result = await request<{data: ModelRoutePool}>(token, `/api/v1/admin/routing/${encodePoolReference(pendingAlias.current)}`, 'GET');
        current = result.data;
        if (!current || current.alias !== pendingAlias.current || !Number.isSafeInteger(current.revision) || !Array.isArray(current.candidates) || (current.rules !== undefined && !Array.isArray(current.rules))) throw new Error('Invalid saved state');
      } catch (reason) {
        if (reason instanceof ProviderRequestError && reason.status === 404) current = null;
        else throw reason;
      }
      if (current && attemptedPayload.current && current.revision > (base?.revision ?? 0) && comparablePool(current as unknown as Record<string, unknown>) === comparablePool(attemptedPayload.current)) {
        setBase(current);
        setWriteUncertain(false);
        setFormError('');
        setRecoveryNotice(t('The previous save matches the saved custom model. Any later edits remain in this editor.', '前一次保存与已保存的自定义模型一致。之后的编辑仍保留在此处。'));
      } else if ((current?.revision ?? 0) === (base?.revision ?? 0)) {
        setWriteUncertain(false);
        setFormError('');
        setRecoveryNotice(t('No newer saved changes were found. You can save the retained draft with the same alias and scope; if another request finishes first, the save will be rejected safely.', '未发现更新的已保存内容。您可以用原有别名和归属范围保存保留的草稿；如果其他请求先完成，本次保存会被安全拒绝。'));
      } else {
        setSavedConflict(current);
        setFormError(current
          ? t('The saved custom model has changed. Compare it with your draft before choosing how to continue.', '已保存的自定义模型发生了变化。请将下方已保存配置与草稿比较，再决定如何继续。')
          : t('The saved custom model no longer exists. Your draft is still here.', '已保存的自定义模型已不存在，草稿仍保留在此处。'));
      }
    } catch {
      setFormError(t('The saved state could not be checked. Your draft is still here; try checking again.', '无法检查已保存的状态。草稿仍在，请重试检查。'));
    } finally { setBusy(false); }
  }

  const billingModeLabels: Record<ModelRoutePoolBillingMode, string> = {
    pool_tariff: t('Unified custom model price', '作为自定义模型统一定价'),
    candidate_tariff: t('Per-candidate model price (pass-through)', '按命中的候选模型分别计费'),
  };

  const defaultActionLabels: Record<ModelRoutePoolDefaultAction, string> = {
    candidates: t('Fall back to default candidates', '回退到默认候选模型'),
    reject: t('Reject request when no rule matches', '无规则命中时直接拒绝请求'),
  };

  const conditionLabels: Record<keyof ModelRoutePoolRuleConditions, string> = {
    protocol: t('Protocol', '协议'), streaming: t('Streaming', '流式输出'), tools: t('Tools', '工具调用'),
    structured_output: t('Structured output', '结构化输出'), vision: t('Vision', '视觉'), reasoning: t('Reasoning', '推理'),
    min_input_tokens: t('Minimum input tokens', '最少输入 token'), max_input_tokens: t('Maximum input tokens', '最多输入 token'),
    min_output_tokens: t('Minimum output tokens', '最少输出 token'), max_output_tokens: t('Maximum output tokens', '最多输出 token'),
  };

  const protocolLabels: Record<ProtocolOption, string> = {
    any: t('Any protocol', '任意协议'),
    chat: 'Chat Completions (/v1/chat/completions)',
    responses: 'Responses (/v1/responses)',
    messages: 'Anthropic Messages (/v1/messages)',
    embeddings: 'Embeddings (/v1/embeddings)',
    generate_content: 'Gemini GenerateContent',
  };

  return (
    <Dialog
      open
      onOpenChange={open => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent className="grid-cols-1 w-[calc(100vw-2rem)] sm:max-w-4xl overflow-x-hidden"
        onCloseAutoFocus={event => {
          if (triggerRef.current?.isConnected) {
            event.preventDefault();
            triggerRef.current.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{isNew ? t('Create custom model', '创建自定义模型') : uiF("Edit {0}", [base!.alias])}</DialogTitle>
          <DialogDescription>
            {isNew
              ? t(
                  'Publish one model alias backed by multiple Provider routes, with conditional routing rules, priority/weight failover, and unified or per-candidate billing.',
                  '创建一个由多个供应商模型路由支撑的模型别名，支持条件分流、优先级与权重容灾，以及统一售价或按命中模型分别计费。',
                )
              : `${poolScopeLabel(base!.organization_id, organizations, t)}. ${t('Saving publishes your changes.', '保存后将发布更改。')}`}
          </DialogDescription>
        </DialogHeader>

        <form onSubmit={event => void handleSubmit(event)} className="space-y-5">
          <div className="grid gap-4 sm:grid-cols-2">
            <div className="space-y-2">
              <Label htmlFor="route-pool-alias">{t('Model alias', '模型别名')}</Label>
              <Input
                id="route-pool-alias"
                autoFocus={isNew}
                required
                maxLength={200}
                disabled={!isNew || busy || identityLocked}
                placeholder={uiT("e.g. claude-sonnet-4")}
                value={alias}
                onChange={event => setAlias(event.target.value)}
              />
              <p className="text-xs text-muted-foreground">
                {t(
                  'Callers pass this alias directly as the model field in API requests. Cannot start with codex/.',
                  '调用方可在 API 请求中直接将该别名作为 model 参数传入。不能以 codex/ 开头。',
                )}
              </p>
            </div>

            <div className="space-y-2">
              <Label>{t('Ownership scope', '归属范围')}</Label>
              {isNew ? (
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button type="button" variant="outline" className="w-full justify-between" disabled={busy || identityLocked} aria-label={uiT("Ownership scope")}>
                      <span className="truncate">{poolScopeLabel(organizationId, organizations, t)}</span>
                      <IconChevronDown size={16} />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start" className="w-72">
                    <DropdownMenuLabel>{t('Select custom model ownership', '选择自定义模型归属')}</DropdownMenuLabel>
                    <DropdownMenuRadioGroup
                      value={organizationId ?? '__shared__'}
                      onValueChange={value => setOrganizationId(value === '__shared__' ? null : value)}
                    >
                      <DropdownMenuRadioItem value="__shared__">
                        {t('Shared custom model (all workspaces)', '平台共享自定义模型（所有工作空间）')}
                      </DropdownMenuRadioItem>
                      {organizations.length > 0 && <DropdownMenuSeparator />}
                      {organizations.map(org => (
                        <DropdownMenuRadioItem key={org.id} value={org.id}>
                          {org.name}
                        </DropdownMenuRadioItem>
                      ))}
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              ) : (
                <div className="flex h-9 items-center rounded-md border bg-muted/40 px-3 text-sm">
                  {poolScopeLabel(organizationId, organizations, t)}
                </div>
              )}
              <p className="text-xs text-muted-foreground">
                {organizationId
                  ? t('Organization-scoped custom models require candidates owned by the same organization.', '组织专属自定义模型要求候选模型归属于同一企业。')
                  : t('Shared custom models require non-personal priced candidate model mappings.', '平台共享自定义模型要求使用已定价的平台模型映射。')}
              </p>
            </div>
          </div>

          <div className="grid gap-4 sm:grid-cols-2">
            <div className="space-y-2">
              <Label htmlFor="route-pool-display-name">{t('Display name (optional)', '展示名称（可选）')}</Label>
              <Input
                id="route-pool-display-name"
                maxLength={200}
                disabled={busy}
                placeholder={t('e.g. Niu Smart Router Pro', '例如：Niu 智能路由模型')}
                value={displayName}
                onChange={event => setDisplayName(event.target.value)}
              />
              <p className="text-xs text-muted-foreground">
                {t('Human-friendly custom model title shown in /v1/models and catalog views.', '在 /v1/models 与模型目录中展示的友好名称。')}
              </p>
            </div>

            <div className="space-y-2">
              <Label>{t('Customer billing mode', '客户计费模式')}</Label>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button type="button" variant="outline" className="w-full justify-between" disabled={busy} aria-label={uiT("Billing mode")}>
                    <span className="truncate">{billingModeLabels[billingMode]}</span>
                    <IconChevronDown size={16} />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start" className="w-80">
                  <DropdownMenuLabel>{t('Select customer billing strategy', '选择客户计费方式')}</DropdownMenuLabel>
                  <DropdownMenuRadioGroup value={billingMode} onValueChange={v => setBillingMode(v as ModelRoutePoolBillingMode)}>
                    <DropdownMenuRadioItem value="pool_tariff">
                      <div>
                        <div className="font-medium">{billingModeLabels.pool_tariff}</div>
                        <div className="text-xs text-muted-foreground">
                          {t('Charge customers at the custom model retail tariff', '以自定义模型自身的零售价格向客户统一计费')}
                        </div>
                      </div>
                    </DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="candidate_tariff">
                      <div>
                        <div className="font-medium">{billingModeLabels.candidate_tariff}</div>
                        <div className="text-xs text-muted-foreground">
                          {t('Charge customers at the selected candidate model tariff', '按每次请求实际命中的候选模型售价分别计费')}
                        </div>
                      </div>
                    </DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
              <p className="text-xs text-muted-foreground">
                {billingMode === 'candidate_tariff'
                  ? t('Pure routing mode: each request binds the customer tariff of the candidate route that served it.', '纯技术分流模式：每次请求按实际命中的候选模型自身售价计费。')
                  : t('Custom model mode: configure a retail price on this model alias to charge one unified rate.', '自定义模型模式：为该自定义模型别名配置统一售价，底层按命中渠道结算成本。')}
              </p>
            </div>
          </div>

          <div className="space-y-2">
            <Label htmlFor="route-pool-description">{t('Description (optional)', '模型描述（可选）')}</Label>
            <Textarea
              id="route-pool-description"
              rows={2}
              maxLength={4000}
              disabled={busy}
              placeholder={t('Describe what this custom model optimizes for (e.g., multimodal routing, high availability, cost-tiered context).', '描述该自定义模型的用途或分流策略（例如：图文多模态分流、高可用容灾、长短上下文阶梯路由）。')}
              value={description}
              onChange={event => setDescription(event.target.value)}
            />
          </div>

          <div className="flex flex-wrap gap-6">
            <Label className="flex items-center gap-2.5">
              <Checkbox checked={enabled} disabled={busy} onCheckedChange={value => setEnabled(value === true)} />
              <span>{t('Enable custom model for request dispatch', '启用该自定义模型接收请求')}</span>
            </Label>

            {organizationId === null && (
              <Label className="flex items-center gap-2.5">
                <Checkbox
                  checked={publicCatalog}
                  disabled={busy}
                  onCheckedChange={value => setPublicCatalog(value === true)}
                />
                <span>{t('Publish in public model catalog', '发布到公开模型目录')}</span>
              </Label>
            )}
          </div>

          <div className="space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <h3 className="text-sm font-medium">
                  {t(`Candidate models (${candidates.length}/64)`, `候选模型列表 (${candidates.length}/64)`)}
                </h3>
                <p className="text-xs text-muted-foreground">
                  {t(
                    'Highest enabled priority (-1000 to 1000) is selected first; weight (1 to 10000) balances traffic within the winning priority tier.',
                    '最高优先级（-1000 至 1000）优先命中；同一最高优先级层级内按权重（1 至 10000）分配流量比例。',
                  )}
                </p>
              </div>
              <Button type="button" variant="outline" size="sm" disabled={busy || candidates.length >= 64} onClick={addCandidate}>
                <IconPlus size={15} />
                {t('Add candidate', '添加候选模型')}
              </Button>
            </div>

            <div className="space-y-3">
              {candidates.map((candidate, index) => {
                const share = winningShares.get(candidate.alias.trim());
                return (
                  <div key={index} className="grid gap-3 rounded-lg border p-3 sm:grid-cols-[1fr_6.5rem_6.5rem_auto_auto] sm:items-end">
                    <div className="space-y-1.5">
                      <div className="flex items-center justify-between gap-2">
                        <Label htmlFor={`candidate-model-${index}`}>{uiT("Candidate model #")}{index + 1}</Label>
                        {share !== undefined && (
                          <Badge variant="secondary" className="text-[11px] font-normal">
                            {t(`Active tier · ${share}% share`, `主层级 · ${share}% 流量`)}
                          </Badge>
                        )}
                      </div>
                      <DropdownMenu onOpenChange={open => { if (open) setCandidateQuery(''); }}>
                        <DropdownMenuTrigger asChild>
                          <Button
                            id={`candidate-model-${index}`}
                            aria-invalid={!!missingPriceAlias && candidate.alias === missingPriceAlias}
                            aria-describedby={missingPriceAlias && candidate.alias === missingPriceAlias ? 'candidate-price-error' : undefined}
                            type="button"
                            variant="outline"
                            className="w-full min-w-0 justify-between"
                            disabled={busy}
                          >
                            <span className={`truncate ${candidate.alias ? '' : 'text-muted-foreground'}`}>
                              {candidate.alias || t('Choose model', '选择模型')}
                            </span>
                            <IconChevronDown size={16} className="shrink-0" />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="start" className="w-[var(--radix-dropdown-menu-trigger-width)] min-w-64 max-w-[calc(100vw-2rem)]">
                          <div className="p-1" onKeyDown={event => {
                            if (!['Escape', 'Tab', 'ArrowDown', 'ArrowUp'].includes(event.key)) event.stopPropagation();
                          }}>
                            <Input
                              autoFocus
                              onKeyDown={event => {
                                if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                                  event.preventDefault();
                                  const items = event.currentTarget.closest('[role="menu"]')?.querySelectorAll<HTMLElement>('[role="menuitemradio"]:not([data-disabled]), [role="menuitem"]:not([data-disabled])');
                                  if (items?.length) items[event.key === 'ArrowDown' ? 0 : items.length - 1].focus();
                                }
                              }}
                              aria-label={uiF("Search candidate models {0}", [index + 1])}
                              placeholder={t('Search models or existing alias', '搜索模型或输入已有别名')}
                              maxLength={200}
                              value={candidateQuery}
                              onChange={event => setCandidateQuery(event.target.value)}
                            />
                          </div>
                          <DropdownMenuLabel>{t('Configured Provider models', '已配置的供应商模型')}</DropdownMenuLabel>
                          <DropdownMenuRadioGroup value={candidate.alias} className="max-h-52 overflow-y-auto">
                            {discoveredRoutes.filter(route =>
                              `${route.alias} ${route.providerName} ${route.upstreamModel}`.toLowerCase().includes(candidateQuery.trim().toLowerCase()),
                            ).map(route => (
                              <DropdownMenuRadioItem
                                key={route.alias}
                                value={route.alias}
                                disabled={!route.ownerFunded && route.priced === false}
                                onSelect={() => updateCandidate(index, { alias: route.alias })}
                              >
                                <span className="min-w-0">
                                  <span className="block truncate font-medium">{route.alias}</span>
                                  <span className="block truncate text-xs text-muted-foreground">{!route.ownerFunded && route.priced === false ? t('Purchase price not configured', '采购价未配置') : `${route.providerName} · ${route.upstreamModel}`}</span>
                                </span>
                              </DropdownMenuRadioItem>
                            ))}
                          </DropdownMenuRadioGroup>
                          {candidateQuery.trim() && !discoveredRoutes.some(route => route.alias === candidateQuery.trim()) && (
                            <>
                              <DropdownMenuSeparator />
                              <DropdownMenuItem onSelect={() => updateCandidate(index, { alias: candidateQuery.trim() })}>
                                <span className="min-w-0 truncate">{uiT("Use existing alias “")}{candidateQuery.trim()}”</span>
                              </DropdownMenuItem>
                            </>
                          )}
                          {discoveredRoutes.length === 0 && !candidateQuery.trim() && (
                            <p className="px-2 py-2 text-xs text-muted-foreground">
                              {t('No models discovered. Enter an existing model alias above.', '未发现模型，请在上方输入已有模型别名。')}
                            </p>
                          )}
                        </DropdownMenuContent>
                      </DropdownMenu>
                      {missingPriceAlias && candidate.alias === missingPriceAlias && (
                        <p id="candidate-price-error" role="alert" className="text-sm text-destructive">{t('Purchase price not configured', '采购价未配置')}</p>
                      )}
                    </div>

                    <div className="space-y-1.5">
                      <div className="flex h-5 items-center">
                        <Label htmlFor={`candidate-priority-${index}`}>{t('Priority', '优先级')}</Label>
                      </div>
                      <Input
                        id={`candidate-priority-${index}`}
                        type="number"
                        min={-1000}
                        max={1000}
                        required
                        disabled={busy}
                        value={candidate.priority}
                        onChange={event => updateCandidate(index, { priority: Number(event.target.value) })}
                      />
                    </div>

                    <div className="space-y-1.5">
                      <div className="flex h-5 items-center">
                        <Label htmlFor={`candidate-weight-${index}`}>{t('Weight', '权重')}</Label>
                      </div>
                      <Input
                        id={`candidate-weight-${index}`}
                        type="number"
                        min={1}
                        max={10000}
                        required
                        disabled={busy}
                        value={candidate.weight}
                        onChange={event => updateCandidate(index, { weight: Number(event.target.value) })}
                      />
                    </div>

                    <div className="flex h-9 items-center">
                      <Label className="flex items-center gap-2 text-sm">
                        <Checkbox
                          checked={candidate.enabled}
                          disabled={busy}
                          onCheckedChange={value => updateCandidate(index, { enabled: value === true })}
                        />
                        {t('Enabled', '启用')}
                      </Label>
                    </div>

                    <div className="flex h-9 items-center">
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        disabled={busy || candidates.length <= 1}
                        aria-label={uiF("Remove candidate {0}", [index + 1])}
                        onClick={() => removeCandidate(index)}
                      >
                        <IconTrash size={16} />
                      </Button>
                    </div>
                  </div>
                );
              })}
            </div>
          </div>

          <div className="space-y-3 rounded-lg border bg-muted/20 p-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <h3 className="text-sm font-medium">
                  {t(`Conditional routing rules (${rules.length}/32)`, `条件分流规则 (${rules.length}/32)`)}
                </h3>
                <p className="text-xs text-muted-foreground">
                  {t(
                    'Optional first-match rules that route specific request capabilities or token tiers to dedicated subsets of candidate models.',
                    '可选的按序匹配规则：根据请求的视觉/工具/推理能力或 Token 长度，将请求分流至指定的候选模型子集。',
                  )}
                </p>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button type="button" variant="outline" size="sm" disabled={busy || rules.length >= 32} aria-label={uiT("Add preset rule")}>
                      <IconSparkles size={15} />
                      {t('Add preset rule', '插入预设分流规则')}
                      <IconChevronDown size={15} />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end" className="w-72">
                    <DropdownMenuLabel>{t('Preset routing strategies', '预设路由策略模板')}</DropdownMenuLabel>
                    <DropdownMenuItem onSelect={() => addRule('vision')}>
                      {t('Vision & multimodal split', '视觉与多模态请求分流')}
                    </DropdownMenuItem>
                    <DropdownMenuItem onSelect={() => addRule('tools')}>
                      {t('Tool-calling & JSON split', '工具调用与函数分流')}
                    </DropdownMenuItem>
                    <DropdownMenuItem onSelect={() => addRule('long_context')}>
                      {t('Long-context tiering (>= 32k tokens)', '长上下文阶梯分流 (>= 32k Token)')}
                    </DropdownMenuItem>
                    <DropdownMenuItem onSelect={() => addRule('reasoning')}>
                      {t('Deep reasoning split', '深度思考/推理请求分流')}
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>

                <Button type="button" variant="outline" size="sm" disabled={busy || rules.length >= 32} onClick={() => addRule()}>
                  <IconPlus size={15} />
                  {t('Add custom rule', '添加自定义规则')}
                </Button>
              </div>
            </div>

            {rules.length > 0 && (
              <div className="space-y-3">
                {rules.map((rule, ruleIndex) => {
                  const currentProto: ProtocolOption = (rule.conditions.protocol ?? 'any') as ProtocolOption;
                  return (
                    <div key={rule.id} className="space-y-3 rounded-lg border bg-background p-3">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex flex-1 items-center gap-2">
                          <Badge variant="outline">#{ruleIndex + 1}</Badge>
                          <Input
                            aria-label={uiF("Rule name {0}", [ruleIndex + 1])}
                            maxLength={120}
                            disabled={busy}
                            placeholder={t('Rule name', '规则名称')}
                            value={rule.name}
                            onChange={e => updateRule(ruleIndex, { name: e.target.value })}
                            className="max-w-xs"
                          />
                        </div>
                        <div className="flex items-center gap-1.5">
                          <Label className="mr-2 flex items-center gap-1.5 text-xs">
                            <Checkbox
                              checked={rule.enabled}
                              disabled={busy}
                              onCheckedChange={v => updateRule(ruleIndex, { enabled: v === true })}
                            />
                            {t('Enabled', '启用')}
                          </Label>
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            disabled={busy || ruleIndex === 0}
                            aria-label={uiF("Move rule {0} up", [ruleIndex + 1])}
                            onClick={() => moveRule(ruleIndex, -1)}
                          >
                            <IconArrowUp size={15} />
                          </Button>
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            disabled={busy || ruleIndex === rules.length - 1}
                            aria-label={uiF("Move rule {0} down", [ruleIndex + 1])}
                            onClick={() => moveRule(ruleIndex, 1)}
                          >
                            <IconArrowDown size={15} />
                          </Button>
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            disabled={busy}
                            aria-label={uiF("Remove rule {0}", [ruleIndex + 1])}
                            onClick={() => removeRule(ruleIndex)}
                          >
                            <IconTrash size={15} />
                          </Button>
                        </div>
                      </div>

                      <div className="grid gap-3 sm:grid-cols-3">
                        <div className="space-y-1">
                          <Label className="text-xs">{t('Protocol match', '匹配协议')}</Label>
                          <DropdownMenu>
                            <DropdownMenuTrigger asChild>
                              <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                className="w-full justify-between"
                                disabled={busy}
                                aria-label={uiF("Rule {0} protocol", [ruleIndex + 1])}
                              >
                                <span className="truncate">{translateUI(protocolLabels[currentProto])}</span>
                                <IconChevronDown size={14} />
                              </Button>
                            </DropdownMenuTrigger>
                            <DropdownMenuContent align="start" className="w-64">
                              <DropdownMenuRadioGroup
                                value={currentProto}
                                onValueChange={v =>
                                  updateRuleConditions(ruleIndex, {
                                    protocol: v === 'any' ? null : (v as ModelRoutePoolRuleConditions['protocol']),
                                  })
                                }
                              >
                                {(Object.entries(protocolLabels) as Array<[ProtocolOption, string]>).map(([val, label]) => (
                                  <DropdownMenuRadioItem key={val} value={val}>
                                    {label}
                                  </DropdownMenuRadioItem>
                                ))}
                              </DropdownMenuRadioGroup>
                            </DropdownMenuContent>
                          </DropdownMenu>
                        </div>

                        <div className="space-y-1">
                          <Label className="text-xs">{t('Min input tokens', '最小输入 Token')}</Label>
                          <Input
                            type="number"
                            min={1}
                            placeholder={t('Any', '不限')}
                            disabled={busy}
                            value={rule.conditions.min_input_tokens ?? ''}
                            onChange={e =>
                              updateRuleConditions(ruleIndex, {
                                min_input_tokens: e.target.value ? Number(e.target.value) : null,
                              })
                            }
                          />
                        </div>

                        <div className="space-y-1">
                          <Label className="text-xs">{t('Max input tokens', '最大输入 Token')}</Label>
                          <Input
                            type="number"
                            min={1}
                            placeholder={t('Any', '不限')}
                            disabled={busy}
                            value={rule.conditions.max_input_tokens ?? ''}
                            onChange={e =>
                              updateRuleConditions(ruleIndex, {
                                max_input_tokens: e.target.value ? Number(e.target.value) : null,
                              })
                            }
                          />
                        </div>
                      </div>

                      <div className="flex flex-wrap items-center gap-4 pt-1">
                        {(
                          [
                            ['vision', t('Requires vision / image input', '包含视觉/图片输入')],
                            ['tools', t('Requires tool calling', '包含工具调用')],
                            ['structured_output', t('Requires JSON schema / structured output', '包含结构化输出')],
                            ['reasoning', t('Requires reasoning / thinking', '包含推理参数')],
                            ['streaming', t('Streaming SSE request', '流式请求')],
                          ] as const
                        ).map(([field, label]) => (
                          <Label key={field} className="flex items-center gap-1.5 text-xs">
                            <Checkbox
                              checked={rule.conditions[field] === true}
                              disabled={busy}
                              onCheckedChange={v =>
                                updateRuleConditions(ruleIndex, {
                                  [field]: v === true ? true : null,
                                })
                              }
                            />
                            <span>{uiT(label)}</span>
                          </Label>
                        ))}
                      </div>

                      <div className="space-y-2 border-t pt-2">
                        <div className="flex items-center justify-between">
                          <span className="text-xs font-medium text-muted-foreground">
                            {t('Rule target candidates (must belong to the candidates above)', '命中该规则时使用的候选模型（须属于上方候选模型）')}
                          </span>
                          <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            disabled={busy || rule.candidates.length >= candidates.length}
                            onClick={() => addRuleCandidate(ruleIndex)}
                          >
                            <IconPlus size={14} />
                            {t('Add rule target', '添加规则目标模型')}
                          </Button>
                        </div>
                        {rule.candidates.map((rc, rcIdx) => (
                          <div key={rcIdx} className="grid gap-2 sm:grid-cols-[1fr_5.5rem_5.5rem_auto]">
                            <DropdownMenu>
                              <DropdownMenuTrigger asChild>
                                <Button
                                  type="button"
                                  variant="outline"
                                  size="sm"
                                  className="w-full justify-between"
                                  disabled={busy}
                                  aria-label={uiF("Rule {0} candidate {1}", [ruleIndex + 1, rcIdx + 1])}
                                >
                                  <span className="truncate">{rc.alias || t('Select candidate', '选择候选模型')}</span>
                                  <IconChevronDown size={14} />
                                </Button>
                              </DropdownMenuTrigger>
                              <DropdownMenuContent align="start" className="w-64">
                                <DropdownMenuRadioGroup
                                  value={rc.alias}
                                  onValueChange={val => updateRuleCandidate(ruleIndex, rcIdx, { alias: val })}
                                >
                                  {candidates
                                    .map(c => c.alias.trim())
                                    .filter(Boolean)
                                    .map(candAlias => (
                                      <DropdownMenuRadioItem key={candAlias} value={candAlias}>
                                        {candAlias}
                                      </DropdownMenuRadioItem>
                                    ))}
                                </DropdownMenuRadioGroup>
                              </DropdownMenuContent>
                            </DropdownMenu>
                            <Input
                              type="number"
                              min={-1000}
                              max={1000}
                              disabled={busy}
                              aria-label={uiF("Rule {0} candidate {1} priority", [ruleIndex + 1, rcIdx + 1])}
                              value={rc.priority}
                              onChange={e => updateRuleCandidate(ruleIndex, rcIdx, { priority: Number(e.target.value) })}
                            />
                            <Input
                              type="number"
                              min={1}
                              max={10000}
                              disabled={busy}
                              aria-label={uiF("Rule {0} candidate {1} weight", [ruleIndex + 1, rcIdx + 1])}
                              value={rc.weight}
                              onChange={e => updateRuleCandidate(ruleIndex, rcIdx, { weight: Number(e.target.value) })}
                            />
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon-sm"
                              disabled={busy || rule.candidates.length <= 1}
                              onClick={() => removeRuleCandidate(ruleIndex, rcIdx)}
                            >
                              <IconTrash size={14} />
                            </Button>
                          </div>
                        ))}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}

            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
              <Label className="text-xs text-muted-foreground">
                {t('When no routing rule matches a request:', '当没有任何分流规则命中请求时：')}
              </Label>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button type="button" variant="outline" size="sm" disabled={busy} aria-label={uiT("Default fallback action")}>
                    <span>{defaultActionLabels[defaultAction]}</span>
                    <IconChevronDown size={14} />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="w-72">
                  <DropdownMenuRadioGroup
                    value={defaultAction}
                    onValueChange={v => setDefaultAction(v as ModelRoutePoolDefaultAction)}
                  >
                    <DropdownMenuRadioItem value="candidates">{defaultActionLabels.candidates}</DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="reject">{defaultActionLabels.reject}</DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
          </div>

          {discoveryIncomplete && (
            <Alert><AlertDescription className="flex flex-wrap items-center gap-2"><span>{t('Some Provider models could not be loaded. You can enter an existing model alias or retry.', '部分供应商模型无法加载。您可以输入已有模型别名，或重试加载。')}</span><Button type="button" variant="outline" size="sm" disabled={discovering} onClick={() => setDiscoveryAttempt(value => value + 1)}>{discovering ? t('Loading…', '正在加载…') : t('Retry loading models', '重试加载模型')}</Button></AlertDescription></Alert>
          )}
          {recoveryNotice && <Alert><AlertDescription>{recoveryNotice}</AlertDescription></Alert>}
          {formError && (
            <Alert variant="destructive">
              <AlertDescription className="flex flex-wrap items-center gap-2"><span>{formError}</span>{writeUncertain && <Button type="button" variant="outline" size="sm" disabled={busy} onClick={() => void checkSavedState()}>{t('Check saved state', '检查已保存状态')}</Button>}</AlertDescription>
            </Alert>
          )}
          {savedConflict && (
            <section className="space-y-3 rounded-md border p-4" aria-label={t('Saved custom model', '已保存的自定义模型')}>
              <div><h3 ref={conflictHeading} tabIndex={-1} className="font-semibold">{t('Saved custom model', '已保存的自定义模型')}</h3><p className="text-sm text-muted-foreground">{t('Compare these saved settings with your draft above. Continuing will prepare your draft to replace the saved settings; it does not save yet.', '请将这些已保存的设置与上方草稿比较。选择继续将准备使用草稿替换已保存的设置，此时不会立即保存。')}</p></div>
              <dl className="grid gap-2 text-sm sm:grid-cols-2">
                <div><dt className="text-muted-foreground">{t('Ownership scope', '归属范围')}</dt><dd>{poolScopeLabel(savedConflict.organization_id, organizations, t)}</dd></div>
                <div><dt className="text-muted-foreground">{t('Display name', '显示名称')}</dt><dd>{savedConflict.display_name || '—'}</dd></div>
                <div><dt className="text-muted-foreground">{t('Description', '描述')}</dt><dd>{savedConflict.description || '—'}</dd></div>
                <div><dt className="text-muted-foreground">{t('Status', '状态')}</dt><dd>{savedConflict.enabled ? t('Enabled', '已启用') : t('Disabled', '已停用')}</dd></div>
                <div><dt className="text-muted-foreground">{t('Customer billing mode', '客户计费方式')}</dt><dd>{billingModeLabels[savedConflict.billing_mode ?? 'pool_tariff']}</dd></div>
                {savedConflict.organization_id === null && (
                  <div><dt className="text-muted-foreground">{t('Public catalog', '公开目录')}</dt><dd>{savedConflict.public_catalog ? t('Published', '已发布') : t('Not published', '未发布')}</dd></div>
                )}
                <div><dt className="text-muted-foreground">{t('Default fallback action', '默认回退操作')}</dt><dd>{defaultActionLabels[savedConflict.default_action ?? 'candidates']}</dd></div>
              </dl>
              <div className="text-sm"><h4 className="font-medium">{t('Candidate models', '候选模型')}</h4><ul className="list-disc pl-5">{savedConflict.candidates.map((candidate, index) => <li key={index}>{candidate.alias} · {t('Priority', '优先级')} {candidate.priority} · {t('Weight', '权重')} {candidate.weight} · {candidate.enabled ? t('Enabled', '已启用') : t('Disabled', '已停用')}</li>)}</ul></div>
              <div className="text-sm"><h4 className="font-medium">{t('Conditional routing rules', '条件路由规则')}</h4>{(savedConflict.rules ?? []).length === 0 ? <p>{t('None', '无')}</p> : <ul className="space-y-2">{savedConflict.rules!.map((rule, index) => <li key={index}><p>{rule.name} · {rule.enabled ? t('Enabled', '已启用') : t('Disabled', '已停用')}</p><p className="text-muted-foreground">{Object.entries(rule.conditions).filter(([, value]) => value != null).map(([key, value]) => `${conditionLabels[key as keyof ModelRoutePoolRuleConditions] ?? key}: ${typeof value === 'boolean' ? (value ? t('Yes', '是') : t('No', '否')) : String(value)}`).join(' · ')}</p><ul className="list-disc pl-5">{rule.candidates.map((candidate, candidateIndex) => <li key={candidateIndex}>{candidate.alias} · {t('Priority', '优先级')} {candidate.priority} · {t('Weight', '权重')} {candidate.weight} · {candidate.enabled ? t('Enabled', '已启用') : t('Disabled', '已停用')}</li>)}</ul></li>)}</ul>}</div>
              {savedConflict.organization_id === organizationId && !savedConflict.project_id ? <Button type="button" variant="outline" onClick={() => {setBase(savedConflict);setSavedConflict(null);setWriteUncertain(false);setFormError('');setRecoveryNotice(t('Your draft will replace the saved settings when you save. Another change before saving will be rejected.', '保存时草稿将替换已保存的设置。如果保存前发生其他更改，本次保存会被拒绝。'));}}>{t('Continue with my draft', '继续使用我的草稿')}</Button> : <p className="text-sm">{t('This saved custom model has a different scope and cannot be replaced from this draft.', '已保存自定义模型的归属范围不同，无法使用此草稿替换。')}</p>}
            </section>
          )}

          <DialogFooter>
            <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
              {t('Cancel', '取消')}
            </Button>
            <Button type="submit" disabled={busy || writeUncertain}>
              {busy ? t('Saving…', '正在保存…') : isNew ? uiT("Create custom model", "创建自定义模型") : uiT("Save changes")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function RoutePoolPreviewDialog({
  token,
  pool,
  triggerRef,
  onClose,
}: {
  token: string;
  pool: ModelRoutePool;
  triggerRef: React.RefObject<HTMLButtonElement | null>;
  onClose: () => void;
}) {
  const { t: uiT } = useUILocale();
  const { t } = useLocale();
  const [protocol, setProtocol] = useState<ModelRoutePoolPreviewInput['protocol']>('chat');
  const [streaming, setStreaming] = useState(false);
  const [tools, setTools] = useState(false);
  const [structuredOutput, setStructuredOutput] = useState(false);
  const [vision, setVision] = useState(false);
  const [reasoning, setReasoning] = useState(false);
  const [inputTokens, setInputTokens] = useState('2000');
  const [outputTokens, setOutputTokens] = useState('1024');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [result, setResult] = useState<ModelRoutePoolPreviewResult | null>(null);

  async function runPreview() {
    setLoading(true);
    setError('');
    try {
      const response = await request<{ data: ModelRoutePoolPreviewResult }>(
        token,
        `/api/v1/admin/routing/${encodePoolReference(pool.alias)}/preview`,
        'POST',
        {
          protocol,
          streaming,
          tools,
          structured_output: structuredOutput,
          vision,
          reasoning,
          estimated_input_tokens: inputTokens.trim() ? Number(inputTokens) : null,
          requested_output_tokens: outputTokens.trim() ? Number(outputTokens) : null,
        },
      );
      setResult(response.data);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : t('Preview request failed.', '路由预览请求失败。'));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void runPreview();
  }, [pool.alias]);

  const protocolLabels: Record<ModelRoutePoolPreviewInput['protocol'], string> = {
    chat: 'Chat Completions (/v1/chat/completions)',
    responses: 'Responses (/v1/responses)',
    messages: 'Anthropic Messages (/v1/messages)',
    embeddings: 'Embeddings (/v1/embeddings)',
    generate_content: 'Gemini GenerateContent',
  };

  return (
    <Dialog open onOpenChange={open => { if (!open) onClose(); }}>
      <DialogContent className="grid-cols-1 w-[calc(100vw-2rem)] sm:max-w-3xl overflow-x-hidden"
        onCloseAutoFocus={event => {
          if (triggerRef.current?.isConnected) {
            event.preventDefault();
            triggerRef.current.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{t(`Routing preview · ${pool.alias}`, `路由分流预览 · ${pool.alias}`)}</DialogTitle>
          <DialogDescription>
            {t(
              'Simulate how this custom model evaluates routing rules, candidate eligibility, and traffic shares without dispatching upstream requests.',
              '在不发起真实上游请求的情况下，模拟测试该自定义模型的分流规则命中、候选模型可用性与流量分配比例。',
            )}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4">
          <div className="grid gap-3 sm:grid-cols-3">
            <div className="space-y-1.5">
              <Label>{t('Protocol', '调用协议')}</Label>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button type="button" variant="outline" className="w-full justify-between" aria-label={uiT("Preview protocol")}>
                    <span className="truncate">{translateUI(protocolLabels[protocol])}</span>
                    <IconChevronDown size={15} />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start" className="w-72">
                  <DropdownMenuRadioGroup
                    value={protocol}
                    onValueChange={v => setProtocol(v as ModelRoutePoolPreviewInput['protocol'])}
                  >
                    {(Object.entries(protocolLabels) as Array<[ModelRoutePoolPreviewInput['protocol'], string]>).map(
                      ([val, label]) => (
                        <DropdownMenuRadioItem key={val} value={val}>
                          {label}
                        </DropdownMenuRadioItem>
                      ),
                    )}
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="preview-input-tokens">{t('Estimated input tokens', '预估输入 Token 数')}</Label>
              <Input
                id="preview-input-tokens"
                type="number"
                min={1}
                value={inputTokens}
                onChange={e => setInputTokens(e.target.value)}
              />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="preview-output-tokens">{t('Requested output tokens', '请求最大输出 Token')}</Label>
              <Input
                id="preview-output-tokens"
                type="number"
                min={1}
                value={outputTokens}
                onChange={e => setOutputTokens(e.target.value)}
              />
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-4">
            <Label className="flex items-center gap-2 text-sm">
              <Checkbox checked={vision} onCheckedChange={v => setVision(v === true)} />
              <span>{t('Vision / image input', '包含视觉图片')}</span>
            </Label>
            <Label className="flex items-center gap-2 text-sm">
              <Checkbox checked={tools} onCheckedChange={v => setTools(v === true)} />
              <span>{t('Tool calling', '工具调用')}</span>
            </Label>
            <Label className="flex items-center gap-2 text-sm">
              <Checkbox checked={structuredOutput} onCheckedChange={v => setStructuredOutput(v === true)} />
              <span>{t('Structured JSON output', '结构化输出')}</span>
            </Label>
            <Label className="flex items-center gap-2 text-sm">
              <Checkbox checked={reasoning} onCheckedChange={v => setReasoning(v === true)} />
              <span>{t('Reasoning / thinking', '深度推理')}</span>
            </Label>
            <Label className="flex items-center gap-2 text-sm">
              <Checkbox checked={streaming} onCheckedChange={v => setStreaming(v === true)} />
              <span>{t('Streaming SSE', '流式输出')}</span>
            </Label>
            <Button type="button" size="sm" disabled={loading} onClick={() => void runPreview()}>
              <IconPlayerPlay size={15} />
              {loading ? t('Evaluating…', '正在计算…') : t('Run preview', '执行预览')}
            </Button>
          </div>

          {error && (
            <Alert variant="destructive">
              <AlertDescription>{uiT(error)}</AlertDescription>
            </Alert>
          )}

          {result && (
            <div className="space-y-3 rounded-lg border p-4">
              {result.pricing_ready === false && (
                <Alert variant="destructive">
                  <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
                    <span>
                      {t(
                        'Live calls are currently blocked because this unified-price custom model does not have an active selling price yet.',
                        '当前无法承接真实调用：该统一定价自定义模型尚未发布生效的标准售价。',
                      )}
                    </span>
                    <Button asChild size="sm" variant="outline">
                      <Link to="/admin/pricing">{t('Publish selling price', '去发布售价')}</Link>
                    </Button>
                  </AlertDescription>
                </Alert>
              )}
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="space-y-0.5">
                  <p className="text-sm font-medium">
                    {result.matched_rule
                      ? t(`Matched rule: ${result.matched_rule.name}`, `命中分流规则：${result.matched_rule.name}`)
                      : result.used_default_action === 'reject'
                        ? t('No rule matched · Rejected by default action', '未命中规则 · 按默认策略拒绝请求')
                        : t('Using default candidates', '使用默认候选模型')}
                  </p>
                  <p className="text-xs text-muted-foreground">
                    {result.billing_mode === 'candidate_tariff'
                      ? t('Billing mode: Per-candidate model tariff', '计费模式：按实际命中的候选模型售价分别计费')
                      : t('Billing mode: Unified custom model tariff', '计费模式：按自定义模型统一售价计费')}
                  </p>
                </div>
                <Badge
                  variant={
                    result.pricing_ready === false
                      ? 'destructive'
                      : result.eligible_candidates.length > 0
                        ? 'secondary'
                        : 'outline'
                  }
                >
                  {result.pricing_ready === false
                    ? t('Blocked · Missing selling price', '不可调用 · 缺少统一售价')
                    : t(
                        `${result.eligible_candidates.length} eligible candidate(s)`,
                        `${result.eligible_candidates.length} 个可用候选模型`,
                      )}
                </Badge>
              </div>

              {result.eligible_candidates.length > 0 && (
                <div className="space-y-1.5">
                  <p className="text-xs font-medium text-muted-foreground">
                    {t('Eligible candidates & traffic share', '可用候选模型与预计流量占比')}
                  </p>
                  <div className="flex flex-wrap gap-2">
                    {result.eligible_candidates.map(cand => (
                      <Badge key={cand.alias} variant={cand.winning_tier ? 'secondary' : 'outline'} className="font-normal">
                        <span className="font-medium">{cand.alias}</span>
                        <span className="ml-1.5 text-xs text-muted-foreground">
                          P{cand.priority} · W{cand.weight} · {cand.traffic_share_percent}%
                        </span>
                      </Badge>
                    ))}
                  </div>
                </div>
              )}

              {result.ineligible_candidates.length > 0 && (
                <div className="space-y-1.5 pt-1">
                  <p className="text-xs font-medium text-muted-foreground">
                    {t('Filtered out candidates', '被过滤排除的候选模型')}
                  </p>
                  <div className="flex flex-wrap gap-2">
                    {result.ineligible_candidates.map(cand => (
                      <Badge key={cand.alias} variant="outline" className="font-normal text-muted-foreground">
                        <span>{cand.alias}</span>
                        <span className="ml-1.5 text-xs">({uiT(cand.reason)})</span>
                      </Badge>
                    ))}
                  </div>
                </div>
              )}
            </div>
          )}
        </div>

        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {t('Close', '关闭')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function RoutePoolAuditDialog({
  token,
  pool,
  triggerRef,
  onClose,
}: {
  token: string;
  pool: ModelRoutePool;
  triggerRef: React.RefObject<HTMLButtonElement | null>;
  onClose: () => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const { t } = useLocale();
  const [days, setDays] = useState<7 | 30 | 90>(30);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [audit, setAudit] = useState<ModelRoutePoolAudit | null>(null);

  async function loadAudit(windowDays: number) {
    setLoading(true);
    setError('');
    try {
      const response = await request<{ data: ModelRoutePoolAudit }>(
        token,
        `/api/v1/admin/routing/${encodePoolReference(pool.alias)}/audit?days=${windowDays}`,
        'GET',
      );
      setAudit(response.data);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : t('Routing audit could not be loaded.', '无法加载自定义模型策略审计数据。'));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void loadAudit(days);
  }, [pool.alias, days]);

  const dayLabels: Record<7 | 30 | 90, string> = {
    7: t('Last 7 days', '最近 7 天'),
    30: t('Last 30 days', '最近 30 天'),
    90: t('Last 90 days', '最近 90 天'),
  };

  return (
    <Dialog open onOpenChange={open => { if (!open) onClose(); }}>
      <DialogContent className="grid-cols-1 w-[calc(100vw-2rem)] sm:max-w-4xl overflow-x-hidden"
        onCloseAutoFocus={event => {
          if (triggerRef.current?.isConnected) {
            event.preventDefault();
            triggerRef.current.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{t(`Strategy & billing audit · ${pool.alias}`, `路由策略与计费审计 · ${pool.alias}`)}</DialogTitle>
          <DialogDescription>
            {t(
              'Audit whether this routing strategy is commercially and operationally sound: tariff readiness, candidate margin health, configured weight % vs. observed traffic %, latency, and net margin.',
              '审计该自定义模型策略的合理性：售价配置完备度、候选渠道毛利倒挂检测、配置权重占比与实际命中流量对比、延迟表现及净毛利贡献。',
            )}
          </DialogDescription>
        </DialogHeader>

        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button variant="outline" size="sm" aria-label={uiT("Audit period")}>
                  {dayLabels[days]}
                  <IconChevronDown size={15} />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                <DropdownMenuRadioGroup value={String(days)} onValueChange={v => setDays(Number(v) as 7 | 30 | 90)}>
                  <DropdownMenuRadioItem value="7">{dayLabels[7]}</DropdownMenuRadioItem>
                  <DropdownMenuRadioItem value="30">{dayLabels[30]}</DropdownMenuRadioItem>
                  <DropdownMenuRadioItem value="90">{dayLabels[90]}</DropdownMenuRadioItem>
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
          <Button variant="outline" size="sm" disabled={loading} onClick={() => void loadAudit(days)}>
            <IconRefresh size={15} />
            {t('Refresh audit', '刷新审计')}
          </Button>
        </div>

        {loading && !audit && <MetricStripSkeleton count={3} label={t('Loading strategy audit…', '正在加载策略审计…')} />}

        {error && (
          <Alert variant="destructive">
            <AlertDescription>{uiT(error)}</AlertDescription>
          </Alert>
        )}

        {audit && (
          <div className="min-w-0 space-y-4">
            <div className="grid gap-3 sm:grid-cols-3">
              <div className="min-w-0 rounded-lg border p-3">
                <p className="text-xs text-muted-foreground">{t('Billing strategy', '计费策略')}</p>
                <p className="mt-1 font-medium">
                  {audit.billing_mode === 'candidate_tariff'
                    ? t('Per-candidate model price', '按命中候选模型分别计费')
                    : t('Unified custom model price', '作为自定义模型统一定价')}
                </p>
                <p className="mt-1 text-xs text-muted-foreground">
                  {audit.billing_mode === 'pool_tariff'
                    ? audit.pool_tariff.has_retail_tariff
                      ? `${t('Custom model rate:', '自定义模型售价：')} ${formatRatePerMillion(audit.pool_tariff.prompt_rate, audit.pool_tariff.currency)} / ${formatRatePerMillion(audit.pool_tariff.completion_rate, audit.pool_tariff.currency)}`
                      : audit.pool_tariff.has_credits_tariff
                        ? t('Credits tariff configured on custom model', '已配置积分售价')
                        : t('No retail tariff configured on custom model yet', '尚未为该自定义模型配置统一售价')
                    : t('Uses each candidate route retail/Credits tariff', '直接沿用所命中候选模型的售价')}
                </p>
              </div>

              <div className="min-w-0 rounded-lg border p-3">
                <p className="text-xs text-muted-foreground">{t(`Observed traffic (${audit.days}d)`, `实际流量统计 (${audit.days} 天)`)}</p>
                <p className="mt-1 font-medium">
                  {t(`${audit.totals.observed_attempts} requests`, `${audit.totals.observed_attempts} 次请求`)}
                </p>
                <p className="mt-1 text-xs text-muted-foreground">
                  {t(
                    `${audit.totals.completed_attempts} completed · ${audit.totals.failed_attempts} failed`,
                    `${audit.totals.completed_attempts} 次成功 · ${audit.totals.failed_attempts} 次失败`,
                  )}
                </p>
              </div>

              <div className="min-w-0 rounded-lg border p-3">
                <p className="text-xs text-muted-foreground">{t('Revenue, cost & net margin', '客户收入、上游成本与净毛利')}</p>
                <p className="mt-1 font-medium">
                  {formatNanos(audit.totals.net_margin_nanos, audit.pool_tariff.currency ?? 'USD')}
                </p>
                <p className="mt-1 text-xs text-muted-foreground">
                  {t('Charge:', '收入：')} {formatNanos(audit.totals.customer_charge_nanos, audit.pool_tariff.currency ?? 'USD')} ·{' '}
                  {t('Cost:', '成本：')} {formatNanos(audit.totals.supplier_cost_nanos, audit.pool_tariff.currency ?? 'USD')}
                </p>
              </div>
            </div>

            <div className="min-w-0 space-y-2">
              <h4 className="text-sm font-medium">{t('Strategy findings & recommendations', '策略审计结论与建议')}</h4>
              {audit.findings.map((finding, idx) => (
                <Alert key={idx} variant={finding.severity === 'critical' ? 'destructive' : 'default'}>
                  <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
                    <span className="min-w-0 break-words">{finding.message}</span>
                    <Badge variant={finding.severity === 'healthy' ? 'secondary' : 'outline'}>
                      {uiT(finding.severity)}
                    </Badge>
                  </AlertDescription>
                </Alert>
              ))}
            </div>

            <div className="min-w-0 space-y-2 overflow-x-auto">
              <h4 className="text-sm font-medium">{t('Candidate routing & margin breakdown', '候选模型分流占比与毛利明细')}</h4>
              <Table aria-label={uiT("Candidate strategy audit")}>
                <TableHeader>
                  <TableRow>
                    <TableHead>{t('Candidate', '候选模型')}</TableHead>
                    <TableHead>{t('Config vs. observed share', '配置权重 vs 实际流量')}</TableHead>
                    <TableHead>{t('Customer vs. upstream rate', '客户售价 vs 上游底价')}</TableHead>
                    <TableHead>{t('Latency & status', '延迟与成功率')}</TableHead>
                    <TableHead>{t('Net margin', '净毛利')}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {audit.candidates.map(cand => (
                    <TableRow key={cand.alias}>
                      <TableCell className="whitespace-normal">
                        <div className="font-medium break-words">{cand.alias}</div>
                        <div className="text-xs text-muted-foreground">
                          P{cand.priority} · W{cand.weight} {!cand.enabled ? uiT("· off") : ''}
                        </div>
                      </TableCell>
                      <TableCell className="whitespace-normal">
                        <div className="text-sm">
                          {t(`Config: ${cand.configured_share_percent}%`, `配置：${cand.configured_share_percent}%`)}
                        </div>
                        <div className="text-xs text-muted-foreground">
                          {t(
                            `Observed: ${cand.observed_share_percent}% (${cand.observed_attempts})`,
                            `实际：${cand.observed_share_percent}% (${cand.observed_attempts} 次)`,
                          )}
                        </div>
                      </TableCell>
                      <TableCell className="whitespace-normal">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <Badge
                            variant={
                              cand.margin_status === 'healthy'
                                ? 'secondary'
                                : cand.margin_status === 'inverted_margin'
                                  ? 'destructive'
                                  : 'outline'
                            }
                          >
                            {cand.margin_status === 'healthy'
                              ? t('Healthy margin', '毛利正常')
                              : cand.margin_status === 'inverted_margin'
                                ? t('Inverted margin', '售价低于成本')
                                : cand.margin_status === 'unpriced_customer'
                                  ? t('Missing customer tariff', '缺少客户售价')
                                  : t('No qualified supply', '无合格供应商报价')}
                          </Badge>
                        </div>
                        <div className="mt-1 text-xs text-muted-foreground">
                          {t('Provider min:', '上游最低：')}{' '}
                          {formatRatePerMillion(cand.min_supplier_prompt_rate, cand.retail_currency ?? audit.pool_tariff.currency)} /{' '}
                          {formatRatePerMillion(cand.min_supplier_completion_rate, cand.retail_currency ?? audit.pool_tariff.currency)}
                        </div>
                      </TableCell>
                      <TableCell className="whitespace-normal">
                        <div className="text-sm">
                          {cand.avg_duration_ms !== null
                            ? uiF("{0} ms avg{1}", [cand.avg_duration_ms, cand.p95_duration_ms !== null ? uiF(" · {0} ms p95", [cand.p95_duration_ms]) : ''])
                            : '—'}
                        </div>
                        <div className="text-xs text-muted-foreground">
                          {cand.completed_attempts}{" "}{uiT("ok /")}{" "}{cand.failed_attempts}{" "}{uiT("err")}</div>
                      </TableCell>
                      <TableCell className="whitespace-normal">
                        <div className="text-sm font-medium">
                          {formatNanos(cand.net_margin_nanos, cand.retail_currency ?? audit.pool_tariff.currency ?? 'USD')}
                        </div>
                        <div className="text-xs text-muted-foreground">
                          +{formatNanos(cand.customer_charge_nanos, '')} / -{formatNanos(cand.supplier_cost_nanos, '')}
                        </div>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </div>
          </div>
        )}

        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {t('Close', '关闭')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function RoutePoolHistoryDialog({
  token,
  pool,
  organizations,
  triggerRef,
  onClose,
  onRestore,
}: {
  token: string;
  pool: ModelRoutePool;
  organizations: Organization[];
  triggerRef: React.RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onRestore: (revision: ModelRoutePoolRevision) => void;
}) {
  const { t: uiT } = useUILocale();
  const { t } = useLocale();
  const [revisions, setRevisions] = useState<ModelRoutePoolRevision[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [hasMore, setHasMore] = useState(false);
  const activeRequest = useRef<AbortController | null>(null);

  async function loadHistory(beforeRevision?: number) {
    activeRequest.current?.abort();
    const controller = new AbortController();
    activeRequest.current = controller;
    setLoading(true);
    setError('');
    try {
      const query = new URLSearchParams({ alias: pool.alias });
      if (beforeRevision !== undefined) query.set('before_revision', String(beforeRevision));
      const result = await request<{ data: ModelRoutePoolRevision[] }>(
        token,
        '/api/v1/admin/routing/history?' + query.toString(),
        'GET',
        undefined,
        controller.signal,
      );
      if (controller.signal.aborted) return;
      if (!Array.isArray(result.data)) throw new Error(t('Custom model history could not be read.', '无法读取自定义模型历史版本。'));
      setRevisions(current =>
        beforeRevision ? [...current, ...result.data.filter(row => !current.some(item => item.revision === row.revision))] : result.data,
      );
      setHasMore(result.data.length === 100 && (result.data.at(-1)?.revision ?? 0) > 1);
    } catch (reason) {
      if (!controller.signal.aborted) {
        setError(reason instanceof Error ? reason.message : t('Custom model history unavailable.', '自定义模型历史版本不可用。'));
      }
    } finally {
      if (!controller.signal.aborted) setLoading(false);
    }
  }

  useEffect(() => {
    void loadHistory();
    return () => activeRequest.current?.abort();
  }, [token, pool.alias]);

  const oldestRevision = revisions.at(-1)?.revision;

  return (
    <Dialog open onOpenChange={open => { if (!open) onClose(); }}>
      <DialogContent className="grid-cols-1 w-[calc(100vw-2rem)] sm:max-w-3xl overflow-x-hidden"
        onCloseAutoFocus={event => {
          if (triggerRef.current?.isConnected) {
            event.preventDefault();
            triggerRef.current.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{t(`Revision history · ${pool.alias}`, `版本历史 · ${pool.alias}`)}</DialogTitle>
          <DialogDescription>
            {poolScopeLabel(pool.organization_id, organizations, t)} ·{' '}
            {t('Immutable configuration revisions in descending order.', '按时间倒序排列的不可变发布记录。')}
          </DialogDescription>
        </DialogHeader>

        <div className="flex items-center justify-between gap-2">
          <Button variant="outline" size="sm" disabled={loading} onClick={() => void loadHistory()}>
            <IconRefresh size={15} />
            {t('Refresh history', '刷新历史')}
          </Button>
        </div>

        {loading && revisions.length === 0 && <ListRowsSkeleton rows={3} label={t('Loading revision history…', '正在加载历史版本…')} />}

        {error && (
          <Alert variant="destructive">
            <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
              <span>{uiT(error)}</span>
              <Button variant="outline" size="sm" disabled={loading} onClick={() => void loadHistory()}>
                {t('Retry', '重试')}
              </Button>
            </AlertDescription>
          </Alert>
        )}

        <div className="divide-y">
          {revisions.map(entry => (
            <section key={entry.revision} className="space-y-2 py-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-2">
                  <Badge variant={entry.enabled ? 'secondary' : 'outline'}>
                    {entry.enabled ? t('Enabled', '已启用') : t('Disabled', '已停用')}
                  </Badge>
                  {entry.billing_mode && (
                    <Badge variant="outline" className="font-normal">
                      {entry.billing_mode === 'candidate_tariff'
                        ? t('Per-candidate billing', '按命中模型分别计费')
                        : t('Unified custom model price', '按自定义模型统一定价')}
                    </Badge>
                  )}
                </div>
                <div className="flex items-center gap-2">
                  <span className="text-xs text-muted-foreground">
                    {formatDate(entry.recorded_at, t('Date unavailable', '时间未知'))}
                  </span>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => onRestore(entry)}
                  >
                    {t('Restore in editor', '在编辑器中恢复')}
                  </Button>
                </div>
              </div>
              <div className="flex flex-wrap gap-1.5">
                {entry.candidates.map(candidate => (
                  <Badge key={candidate.alias} variant={candidate.enabled ? 'secondary' : 'outline'} className="font-normal">
                    <span>{candidate.alias}</span>
                    <span className="ml-1 text-xs text-muted-foreground">
                      {uiT("Priority")}{" "}{candidate.priority}{" "}{uiT("· Weight")}{" "}{candidate.weight} · {candidate.enabled ? uiT("Enabled") : uiT("Disabled")}
                    </span>
                  </Badge>
                ))}
              </div>
            </section>
          ))}
        </div>

        {hasMore && oldestRevision && oldestRevision > 1 && (
          <Button variant="outline" disabled={loading} onClick={() => void loadHistory(oldestRevision)}>
            {t('Older revisions', '加载更早版本')}
          </Button>
        )}

        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {t('Close', '关闭')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
