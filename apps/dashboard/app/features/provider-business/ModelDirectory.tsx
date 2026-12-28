import { useEffect, useRef, useState } from 'react';
import { isQueryFresh, isQueryInvalidated, peekQuery, primeQuery } from '@/lib/query-cache';
import { Link, useSearchParams, useLocation, useNavigate } from 'react-router';
import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import { IconLoader2, IconPlus, IconRefresh } from '@tabler/icons-react';
import { Empty, EmptyDescription, EmptyHeader } from '@/components/ui/empty';
import { Card } from '@/components/ui/card';
import { CardGridSkeleton, TableSkeleton } from '@/components/PageSkeletons';
import { loadPublicCatalogModels } from '@/features/models/public-catalog';
import { workspaceModelsHref } from '@/shell/workspace-route';
import PageHeader from '@/components/PageHeader';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Badge } from '@/components/ui/badge';
import { useDashboardContext } from '@/shell/dashboard-context';
import { useLocale } from '@/shell/ui-locale';
import type { ProviderOffer, RetailPriceRecord } from '@niu-io/sdk/admin';
import { fetchAllStandardTextPrices, sellingAlias, type RetailLookup } from '@/features/retail-pricing/api';
import { decimal, fields, meterLabel, RateDifference, type Rates } from './RateDifference';
import { ChannelQuote } from './AddChannelModels';
import type { ProviderCatalogModel, ProviderModel } from '@/features/providers/api';
import { awaitingInitialPrice, comparisonCatalog, isolationReason, inventory, publishedModelId, publishedRoute, type Inventory } from '@/features/providers/model-inventory';

function ConfiguredPrice({ offer, sale, loading, failed }: {
  offer?: ProviderOffer; sale?: RetailPriceRecord; loading: boolean; failed: boolean;
}) {
  const { t } = useLocale();
  if (!offer || offer.rate_kind === 'media') {
    return <span className="text-xs text-muted-foreground">{loading
      ? t('Checking purchase price…', '正在读取采购报价…')
      : failed ? t('Purchase price unavailable. Refresh to retry.', '采购报价读取失败，请刷新重试。')
      : offer ? t('See media rates', '请查看媒体报价') : t('No purchase offer confirmed for this source', '未确认此来源的采购报价')}</span>;
  }
  const selling = sale?.schedule.kind === 'text' ? sale.schedule : null;
  function bands(list: Rates[], fee?: string) {
    return <>
      {list.map(band => <p key={band.minimum_input_tokens ?? 'base'}>
        {band.minimum_input_tokens && band.minimum_input_tokens !== '0' && <>{t(`From ${band.minimum_input_tokens} tokens`, `输入达到 ${band.minimum_input_tokens} Token`)} · </>}
        {fields.flatMap(k => {
          const n = band[k];
          return n != null && /^\d+$/.test(n) ? [`${meterLabel(k,t)} ${decimal(n)}`] : [];
        }).join(' · ')}
      </p>)}
      {fee && /^\d+$/.test(fee) && BigInt(fee)>0n && <p>{t('Per request','每次请求')} {decimal(fee)}</p>}
    </>;
  }
  const cost = [offer, ...(offer.context_tiers ?? [])];
  const retail = selling ? [selling, ...selling.context_tiers] : [];
  const sameCurrency = sale?.currency === offer.currency;
  return <div className="space-y-1 text-xs tabular-nums">
    <p className="text-muted-foreground">{offer.active ? t('Purchase cost','采购成本') : t('Paused purchase price','已停用的采购报价')} · {offer.currency} / {t('1M tokens','百万 Token')}</p>
    {bands(cost,offer.purchase_request_fee_nanos)}
    {selling && sale && <>
      <p className="text-muted-foreground">{t('Standard selling price','标准售价')} · {sale.currency} / {t('1M tokens','百万 Token')}</p>
      {bands(retail,selling.request_fee_nanos)}
      {selling.minimum_charge_nanos && BigInt(selling.minimum_charge_nanos)>0n &&
        <p>{t('Minimum charge','最低收费')} {decimal(selling.minimum_charge_nanos)}</p>}
      {sameCurrency ? <>
        <RateDifference costs={cost} other={retail} currency={offer.currency} selling skipWrite={false} />
        {BigInt(offer.purchase_request_fee_nanos ?? '0') > BigInt(selling.request_fee_nanos ?? '0') &&
          <p className="text-amber-700 dark:text-amber-400">{t('Request cost exceeds the standard request fee','每次请求的成本高于标准请求费')}</p>}
      </> : <p>{t('Different currencies. No automatic conversion.', '币种不同，未自动换算。')}</p>}
    </>}
  </div>;
}

export default function ModelDirectory() {
  const {
    token,
    workspace,
    workspaces,
    providerDirectory,
    providerDirectoryLoading,
    providerDirectoryError,
    reloadProviderDirectory,
  } = useDashboardContext();
  const { t } = useLocale();
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const q = params.get('q') ?? '';
  const query = q.trim().toLowerCase();
  const discover = params.get('source') === 'upstream';
  const comparison = useLocation().state?.comparison;
  const [refresh, setRefresh] = useState(0);
  const [publicIds, setPublicIds] = useState<string[] | null>();
  const [retail, setRetail] = useState<RetailLookup | null>();
  useEffect(() => {
    setRetail(undefined);
    if (!discover) return;
    const controller = new AbortController();
    fetchAllStandardTextPrices(token, controller.signal)
      .then(rows => { if (!controller.signal.aborted) setRetail(rows); })
      .catch(() => { if (!controller.signal.aborted) setRetail(null); });
    return () => controller.abort();
  }, [discover, refresh, token]);
  useEffect(() => {
    const controller = new AbortController();
    setPublicIds(undefined);
    loadPublicCatalogModels({ signal: controller.signal, force: refresh > 0 })
      .then(({ models }) => {
        if (!controller.signal.aborted)
          setPublicIds(models.filter((m) => m.callable === true).map((m) => m.id));
      })
      .catch(() => {
        if (!controller.signal.aborted) setPublicIds(null);
      });
    return () => controller.abort();
  }, [refresh]);
  const cacheKey = `/api/v1/admin/routing#inventory:${discover ? 'upstream' : 'configured'}`;
  const [filter, setFilter] = useState<'all' | 'ready' | 'review' | 'paused'>('all');
  const [limit, setLimit] = useState(40);
  const [data, setData] = useState<Inventory[]>(() => peekQuery<Inventory[]>(token, cacheKey) ?? []);
  const [loading, setLoading] = useState(() => !peekQuery<Inventory[]>(token, cacheKey));
  const [retryKey, setRetryKey] = useState('');
  const [retryFailed, setRetryFailed] = useState('');
  const retryController = useRef<AbortController | null>(null);
  async function retryCatalog(key: string) {
    if (loading || retryController.current) return;
    const controller = new AbortController();
    retryController.current = controller;
    setRetryKey(key);
    setRetryFailed('');
    try {
      const fresh = await comparisonCatalog(token, key, controller.signal);
      if (!controller.signal.aborted) setData(rows => rows.map(row => row.connection.id !== key ? row : {
        ...row, ...fresh, catalogFailed: false, failed: !row.readiness && !!row.models?.length,
      }));
    } catch {
      if (!controller.signal.aborted) setRetryFailed(key);
    } finally {
      if (!controller.signal.aborted) {
        setRetryKey('');
        retryController.current = null;
      }
    }
  }
  const [error, setError] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    retryController.current?.abort();
    retryController.current = null;
    setRetryKey('');
    setRetryFailed('');
    const cached = peekQuery<Inventory[]>(token, cacheKey);
    if (cached && refresh === 0 && !isQueryInvalidated(token, cacheKey) && isQueryFresh(token, cacheKey, 20_000)) {
      setData(cached);
      setLoading(false);
      setError(false);
      return () => controller.abort();
    }
    if (cached) {
      setData(cached);
      setLoading(false);
    } else {
      setData([]);
      setLoading(true);
    }
    setError(false);
    inventory(token, discover, controller.signal, cached ? undefined : setData)
      .then((rows) => {
        if (!controller.signal.aborted) {
          setData(rows);
          if (!rows.some(item => item.failed)) primeQuery(token, cacheKey, rows);
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) setError(true);
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => {
      controller.abort();
      retryController.current?.abort();
    };
  }, [token, discover, refresh, cacheKey]);
  const matches = (...names: (string | null | undefined)[]) =>
    names.some((n) => n && (n.toLowerCase().includes(query) ||
      n.toLowerCase().replace(/[-_/]+/g, ' ').includes(query.replace(/[-_/]+/g, ' '))));
  const items = data.flatMap(({ connection: c, models, catalog, readiness, advertised, offers }) => {
    const provider = c.provider ?? c.supplier;
    const slug = providerDirectory?.find((p) => p.id === provider?.id)?.slug;
    const path = slug ? `/admin/providers/${encodeURIComponent(slug)}` : '';
    const listed = new Map(catalog?.map(m => [m.id, m]));
    const known = new Set(models?.map((m) => m.upstream_model));
    const list: { id: string; name: string; model?: ProviderModel; candidate?: ProviderCatalogModel }[] = [];
    for (const model of models ?? []) {
      if (matches(model.alias, model.public_model_id, model.upstream_model, provider?.name, model.capabilities.catalog?.name, listed.get(model.upstream_model)?.name))
        list.push({ id: model.upstream_model, name: publishedModelId(model, publicIds) || model.public_model_id || model.alias, model });
    }
    for (const m of catalog ?? []) {
      if (!known.has(m.id) && matches(m.name, m.id, provider?.name)) {
        known.add(m.id);
        list.push({ id: m.id, name: m.name || m.id, candidate: m });
      }
    }
    const status = new Map(readiness?.filter((r) => r.vendor_id === c.id).map((r) => [r.model_alias, r]));
    return list.map((item) => {
      const record = item.model && status.get(item.model.alias);
      const evidence = record?.upstream_model === item.id ? record : undefined;
      const imported = item.model && !evidence && !!readiness && (offers || item.model.has_text_offer === false)
        && awaitingInitialPrice(c, item.model, !!offers?.has(item.model.alias));
      return { ...item, path, c, provider, offers, imported, advertised: advertised?.get(item.id), record: evidence };
    });
  });
  function group({ model, record, c, imported, offers }: (typeof items)[number]) {
    if (!model) return 'new';
    if (imported) return 'review';
    if (
      !c.enabled ||
      c.identity?.paused_at ||
      (record?.operator_disabled ?? !(model.configured_enabled ?? model.enabled))
    )
      return 'paused';
    const offer = offers?.get(model.alias);
    const verified = record ? record.callable_ready : publishedRoute(c, model, publicIds);
    return verified && (!offer || (offer.active && offer.route_ready)) ? 'ready' : 'review';
  }
  const rank = { new: 0, ready: 1, review: 2, paused: 3 };
  const compare = discover;
  items.sort((a, b) => (compare ? a.id.localeCompare(b.id) : 0) ||
    rank[group(a)] - rank[group(b)] || a.id.localeCompare(b.id) || a.name.localeCompare(b.name));
  const visible = items.filter((item) =>
    discover ? true : item.model && (filter === 'all' || group(item) === filter),
  );
  const counts = (which: typeof filter) =>
    items.filter((i) => i.model && (which === 'all' || group(i) === which)).length;
  const configured = items.filter((i) => i.model).length;
  const addable = items.filter(i => !i.model).length;
  const configuredNames = new Set(items.filter((i) => i.model).map((i) => i.name));
  const callable = publicIds?.filter((id) => matches(id) || configuredNames.has(id)) ?? [];
  const unavailable = data
    .filter(item => item.failed && !item.catalogFailed)
    .map((item) => (item.connection.provider ?? item.connection.supplier)?.name)
    .filter(Boolean);

  // Retain the last reviewed identifier only. A failed read never restores a price or authorization.
  const interrupted = discover && comparison?.query === q && typeof comparison?.id === 'string' &&
    data.find(({connection, failed, catalog, models}) =>
      failed && !catalog && connection.enabled && !connection.identity?.paused_at &&
      connection.identity?.short_label === comparison.key &&
      !!comparison.slug && providerDirectory?.some(provider => provider.slug === comparison.slug &&
        provider.id === (connection.provider ?? connection.supplier)?.id) &&
      !models?.some(model => model.upstream_model === comparison.id));
  const failed = error || providerDirectoryError || data.some((i) => i.failed);
  return (
    <div className="space-y-5">
      <PageHeader
        title={t('Models', '模型')}
        action={
          <Button asChild variant="outline">
            <Link to="/admin/providers">
              <IconPlus size={16} />
              {t('Connect a provider', '接入供应商')}
            </Link>
          </Button>
        }
      />
      <div className="flex flex-wrap items-center gap-2">
        <Input
          type="search"
          className="min-w-0 flex-1 basis-full sm:basis-56"
          value={q}
          aria-label={t('Find a model', '查找模型')}
          placeholder={t('Model name, ID or provider', '搜索模型名称、ID 或供应商')}
          onChange={(e) => {
            setLimit(40);
            setFilter('all');
            const next = new URLSearchParams(params);
            if (e.target.value) next.set('q', e.target.value);
            else next.delete('q');
            setParams(next, { replace: true });
          }}
        />
        <Button
          variant={discover ? 'secondary' : 'outline'}
          disabled={!discover && (loading || !data.length)}
          onClick={() => {
            setFilter('all');
            const next = new URLSearchParams(params);
            if (discover) next.delete('source');
            else next.set('source','upstream');
            setParams(next, { replace: true });
            setLimit(40);
          }}
        >
          {discover
            ? t('Configured only', '只看已添加')
            : t('Compare connected providers', '比较已接入渠道')}
        </Button>
        <Button
          disabled={loading}
          variant="outline"
          aria-label={t('Refresh', '刷新')}
          onClick={() => {
            reloadProviderDirectory?.();
            setRefresh(n=>n+1);
          }}
        >
          <IconRefresh size={16} />
        </Button>
      </div>
      {!discover && publicIds === null && (
        <p role="alert" className="text-sm text-destructive">
          {t('Catalog unavailable. Refresh to retry.', '未能读取公开目录，请刷新重试。')}
        </p>
      )}
      {!loading && !providerDirectoryLoading && (
        <div role="status" className="text-sm text-muted-foreground">
          {discover
            ? compare
              ? t(`${configured} configured sources · ${addable} available to add`, `已添加 ${configured} 条渠道 · 可添加 ${addable} 条渠道`)
              : t(`${addable} new models available`, `可添加 ${addable} 个新模型`)
            : t(
              `${configuredNames.size} ${configuredNames.size === 1 ? 'model' : 'models'} · ${configured} ${configured === 1 ? 'source' : 'sources'}`,
              `${configuredNames.size} 个模型 · ${configured} 条渠道`,
            )}
        </div>
      )}
      {(loading || providerDirectoryLoading) && !data.length && (
        compare ? (
          <TableSkeleton
            columns={3}
            rows={5}
            label={discover
              ? t('Finding new models…', '正在查询已接入供应商的新模型…')
              : t('Reading models and checking availability…', '正在读取模型并核对可用状态…')}
          />
        ) : (
          <CardGridSkeleton
            count={6}
            label={discover
              ? t('Finding new models…', '正在查询已接入供应商的新模型…')
              : t('Reading models and checking availability…', '正在读取模型并核对可用状态…')}
          />
        )
      )}
      {!loading && !discover && (configured > 3 || filter !== 'all') && (
        <div className="flex flex-wrap gap-1">
          {(['all', 'ready', 'review', 'paused'] as const)
            .filter((which) => which === 'all' || counts(which) > 0 || filter === which)
            .map((which) => (
            <Button
              key={which}
              size="sm"
              variant="outline"
              aria-pressed={filter === which}
              onClick={() => {
                setFilter(which);
                setLimit(40);
              }}
            >
              {which === 'all'
                ? t('All', '全部')
                : which === 'ready'
                  ? t('Available routes', '可调用渠道')
                  : which === 'review'
                    ? t('Needs attention', '待处理')
                    : t('Paused', '已停用')}{' '}
              ({counts(which)})
            </Button>
          ))}
        </div>
      )}
      {!loading && !discover && filter !== 'all' && !visible.length && configured > 0 && (
        <Empty className="min-h-32 bg-transparent py-8">
          <EmptyHeader>
            <EmptyDescription>
              {filter === 'ready'
                ? t('No ready models here yet. Check Needs attention.', '暂无可调用模型，可在「待处理」中查看。')
                : t('No models in this group.', '此分类下暂无模型。')}
            </EmptyDescription>
          </EmptyHeader>
          <Button size="sm" variant="outline" onClick={() => setFilter('all')}>
            {t('Clear filter', '清除筛选')}
          </Button>
        </Empty>
      )}
      {discover && data.filter(row => row.catalogFailed).map(({connection}) =>
        <div key={connection.id} role="alert" className="flex flex-wrap items-center gap-2 text-sm">
          <div>
            <p>{(connection.provider ?? connection.supplier)?.name} · {connection.identity?.short_label || connection.name} · {retryFailed === connection.id
              ? t('Still unable to load this catalog. Other results are unchanged.', '重试后仍无法读取该目录，其他结果已保留。')
              : t('New models from this source could not be checked.', '暂时无法查询此渠道可添加的模型。')}</p>
            {interrupted && interrupted.connection.id === connection.id &&
              <p className="break-all text-muted-foreground">{t('Last reviewed · availability unconfirmed', '刚才查看的模型 · 暂时无法确认是否可用')} · {comparison.id}</p>}
          </div>
          <Button size="sm" variant="outline" disabled={loading || !!retryKey} onClick={() => void retryCatalog(connection.id)}>
            {retryKey === connection.id ? <><IconLoader2 size={14} className="animate-spin" aria-hidden="true" /><span>{t('Loading…','正在读取…')}</span></> : t('Retry this source','重试此渠道')}
          </Button>
        </div>
      )}
      {(error || providerDirectoryError || unavailable.length > 0) && (
        <p role="alert" className="text-sm text-destructive">
          {t(
            'Some providers could not be read. Refresh to try again.',
            '部分供应商读取失败，结果可能不完整，请刷新重试。',
          )}{' '}
          {[...new Set(unavailable)].join(' / ')}
        </p>
      )}
      {!loading && !interrupted && (discover ? !visible.length : !configured && !callable.length) && (
        <Empty className="min-h-40 bg-transparent py-10">
          <EmptyHeader>
            <EmptyDescription>
              {failed
                ? t(
                    'Retry failed connections or enter a model ID from the provider page.',
                    '请重试读取失败的渠道，或进入供应商详情手动添加。',
                  )
                : !data.length
                  ? t(
                      'Connect a provider with its API key to find models.',
                      '先用 API 密钥接入供应商，再查找模型。',
                    )
                  : discover
                    ? t(
                        'No match. Enter the model ID from the provider page.',
                        '未找到匹配项，可在供应商详情中手动填写。',
                      )
                    : t(
                        'No configured match. Compare connected providers to find new models.',
                        '已添加模型中无匹配项，可点击「比较已接入渠道」查找。',
                      )}
            </EmptyDescription>
          </EmptyHeader>
          <Button asChild variant="outline" size="sm">
            <Link to="/admin/providers">{t('View providers', '查看供应商')}</Link>
          </Button>
        </Empty>
      )}
      {compare && !!configured && retail === null && (
        <p role="alert" className="text-sm">{t('Could not check standard selling prices. Refresh to retry.', '暂时无法核对标准售价，请刷新重试。')}</p>
      )}
      {interrupted && !interrupted.catalogFailed && (
        <div className="space-y-1 border-l-2 pl-3 text-sm" role="status">
          <p>{t('Last reviewed · availability unconfirmed', '刚才查看的模型 · 暂时无法确认是否可用')}</p>
          <p className="break-all">{comparison.id}</p>
          <p className="text-muted-foreground">{(interrupted.connection.provider ?? interrupted.connection.supplier)?.name} · {interrupted.connection.identity?.short_label}</p>
          <Button size="sm" variant="outline" disabled={loading} onClick={() => setRefresh(n=>n+1)}>
            {t('Retry lookup', '重新查询')}
          </Button>
        </div>
      )}
      {discover && items.some(i => /:batch$/i.test(i.id)) && !!visible.length && (
        <p className="text-sm text-muted-foreground">
          {t('Batch processing and live calls are billed separately.', '批处理和实时调用分别报价。')}
        </p>
      )}
      <div className={compare ? 'divide-y' : 'grid gap-3.5 sm:grid-cols-2 xl:grid-cols-3 min-[1800px]:grid-cols-4'}>
        {visible.slice(0, limit).map((item) => {
          const { id, name, c, provider, path, model, record } = item;
          const display = model?.capabilities.catalog?.name?.trim();
          const paused = group(item) === 'paused';
          const key = c.identity?.short_label;
          const search = new URLSearchParams({ q: model?.alias || id });
          if (!model) {
            search.set('add', '1');
            search.set('compare', q);
          }
          if (key) {
            search.set('key', key);
            if (model) {
              search.set('scope', '1');
              search.set('model', model.alias);
              search.delete('q');
            }
          }
          const rowHref = path ? `${path}?${search}` : '';
          const rowState = model ? undefined : {
            comparison: { query: q, id, key, slug: providerDirectory?.find(p => p.id === provider?.id)?.slug },
          };
          const rowCardContent = (
            <>
              <div className={compare ? 'min-w-0 flex-1 basis-64 space-y-1' : 'min-w-0 space-y-1'}>
                <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  {/:batch$/i.test(id) && <Badge variant="secondary">{t('Batch processing','批处理')}</Badge>}
                  <h2 className="break-words text-sm font-semibold">{display || name}</h2>
                  {model && <Badge variant="secondary" className="font-normal">
                    {item.imported ? t('Imported · review cost', '已导入，待核价') : paused
                        ? t('Disabled', '已停用')
                        : group(item) === 'ready'
                          ? record
                            ? t('Verified routes', '已验证渠道')
                            : t('Callable model', '模型可调用')
                          : model.upstream_isolated || record?.health_isolated
                            ? isolationReason(record?.health_issue ?? model.health_issue, t)
                            : record?.pricing_status === 'missing_agreement'
                              ? t('Needs a cost', '待填写成本')
                              : record
                                ? t('Check cost or verification', '待核价或验证')
                                : loading
                                  ? t('Checking status…', '正在核对状态…')
                                  : t('Configured', '已添加')}
                  </Badge>}
                </div>
                {model && display && display !== name && name !== id && <p className="break-all text-xs text-muted-foreground">{t('API model ID', '调用 ID')} · {name}</p>}
                {model && name !== id
                  ? <p className="break-all text-xs text-muted-foreground">{t('Upstream', '上游')} · {id}</p>
                  : (display || name) !== id && <p className="break-all text-xs text-muted-foreground">{id}</p>}
                <p className="text-sm text-muted-foreground">
                  {provider?.name} · {key || c.name}
                  {record?.route_served_by_sibling && t(' · Another route is serving', ' · 另有渠道接单')}
                </p>
              </div>
              {model && compare && (
                <div className="min-w-0 flex-1 basis-64">
                  <ConfiguredPrice offer={item.offers?.get(model.alias)} sale={retail?.get(sellingAlias(model, publishedModelId(model, publicIds)))}
                    loading={loading && item.offers === undefined} failed={item.offers === null} />
                </div>
              )}
              {!model && (
                <div className="min-w-0 flex-1 basis-64 text-sm tabular-nums">
                  <ChannelQuote model={item.candidate} price={item.advertised} />
                </div>
              )}
              <div className={compare ? 'flex flex-wrap items-center gap-2 md:justify-end' : 'mt-auto flex flex-wrap items-center justify-end gap-2 pt-1'}>
              {model && group(item) === 'ready' && (
                <Button asChild size="sm" variant="ghost">
                  <Link to={`${workspaceModelsHref(workspace, workspaces)}?q=${encodeURIComponent(name)}`}>
                    {t('Try', '试用')}
                  </Link>
                </Button>
              )}
              {path && (
                <Button asChild size="sm" variant="outline">
                  <Link to={`${path}?${search}`} state={model ? undefined : {
                    comparison: { query: q, id, key, slug: providerDirectory?.find(p => p.id === provider?.id)?.slug },
                  }}>
                    {!model
                      ? t('Review and add', '核对并添加')
                      : paused
                        ? t('Manage model', '管理模型')
                        : group(item) === 'ready'
                          ? t('Manage cost', '查看成本')
                          : model.upstream_isolated || record?.health_isolated
                            ? t('Check connection', '查看连接')
                            : t('Review & verify', '核价与验证')}
                  </Link>
                </Button>
              )}
              </div>
            </>
          );
          const rowKey = JSON.stringify([c.id, model?.alias, id]);
          const handleRowClick = rowHref
            ? (event: React.MouseEvent<HTMLElement>) => {
                if (shouldIgnoreRowNavigation(event)) return;
                void navigate(rowHref, { state: rowState });
              }
            : undefined;
          return compare ? (
            <article
              key={rowKey}
              onClick={handleRowClick}
              className={`grid min-w-0 items-center gap-3 rounded-md px-2 -mx-2 py-4 transition-colors md:grid-cols-[minmax(0,1fr)_minmax(0,1.25fr)_auto] lg:grid-cols-[minmax(0,1fr)_minmax(0,1.25fr)_13rem]${rowHref ? ' cursor-pointer hover:bg-muted/40' : ''}`}
            >
              {rowCardContent}
            </article>
          ) : (
            <Card
              key={rowKey}
              onClick={handleRowClick}
              className={`min-w-0 flex-col gap-3 p-4 transition-[border-color,box-shadow]${rowHref ? ' cursor-pointer hover:border-foreground/25 hover:shadow-sm' : ''}`}
            >
              {rowCardContent}
            </Card>
          );
        })}
      </div>
      {visible.length > limit && (
        <Button variant="outline" onClick={() => setLimit((n) => n + 40)}>
          {t(`Show more (${visible.length - limit} left)`, `显示更多（剩余 ${visible.length - limit} 个）`)}
        </Button>
      )}
    </div>
  );
}
