import { useEffect, useState } from 'react';
import { Link, useSearchParams, useLocation } from 'react-router';
import { IconPlus, IconRefresh } from '@tabler/icons-react';
import { loadPublicCatalogModels } from '@/features/models/public-catalog';
import { workspaceModelsHref } from '@/shell/workspace-route';
import PageHeader from '@/components/PageHeader';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Badge } from '@/components/ui/badge';
import { useDashboardContext } from '@/shell/dashboard-context';
import { useLocale } from '@/shell/ui-locale';
import { ChannelQuote } from './AddChannelModels';
import type { ProviderCatalogModel, ProviderModel } from '@/features/providers/api';
import { isolationReason, inventory, publishedRoute, type Inventory } from '@/features/providers/model-inventory';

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
  const [params, setParams] = useSearchParams();
  const q = params.get('q') ?? '';
  const query = q.trim().toLowerCase();
  const discover = params.get('source') === 'upstream';
  const comparison = useLocation().state?.comparison;
  const [refresh, setRefresh] = useState(0);
  const [publicIds, setPublicIds] = useState<string[] | null>();
  const [showAllPublic, setShowAllPublic] = useState(false);
  useEffect(() => {
    if (discover) return;
    const controller = new AbortController();
    setPublicIds(undefined);
    loadPublicCatalogModels({ signal: controller.signal, force: true })
      .then(({ models }) => {
        if (!controller.signal.aborted)
          setPublicIds(models.filter((m) => m.callable === true).map((m) => m.id));
      })
      .catch(() => {
        if (!controller.signal.aborted) setPublicIds(null);
      });
    return () => controller.abort();
  }, [discover, refresh]);
  const [filter, setFilter] = useState<'all' | 'ready' | 'review' | 'paused'>('all');
  const [limit, setLimit] = useState(40);
  const [data, setData] = useState<Inventory[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    setData([]);
    setError(false);
    inventory(token, discover, controller.signal, setData)
      .then((rows) => {
        if (!controller.signal.aborted) setData(rows);
      })
      .catch(() => {
        if (!controller.signal.aborted) setError(true);
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [token, discover, refresh]);
  const matches = (...names: (string | null | undefined)[]) =>
    names.some((n) => n?.toLowerCase().includes(query));
  const items = data.flatMap(({ connection: c, models, catalog, readiness, advertised }) => {
    const provider = c.provider ?? c.supplier;
    const slug = providerDirectory?.find((p) => p.id === provider?.id)?.slug;
    const path = slug ? `/admin/providers/${encodeURIComponent(slug)}` : '';
    const known = new Set(models?.map((m) => m.upstream_model));
    const list: { id: string; name: string; model?: ProviderModel; candidate?: ProviderCatalogModel }[] = [];
    for (const model of models ?? []) {
      if (matches(model.alias, model.public_model_id, model.upstream_model, provider?.name))
        list.push({ id: model.upstream_model, name: model.public_model_id || model.alias, model });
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
      return { ...item, path, c, provider, advertised: advertised?.get(item.id), record: record?.upstream_model === item.id ? record : undefined };
    });
  });
  function group({ model, record, c }: (typeof items)[number]) {
    if (!model) return 'new';
    if (
      !c.enabled ||
      c.identity?.paused_at ||
      (record?.operator_disabled ?? !(model.configured_enabled ?? model.enabled))
    )
      return 'paused';
    return (record ? record.callable_ready : publishedRoute(c, model, publicIds)) ? 'ready' : 'review';
  }
  const rank = { new: 0, ready: 1, review: 2, paused: 3 };
  items.sort((a, b) => rank[group(a)] - rank[group(b)] || a.id.localeCompare(b.id) || a.name.localeCompare(b.name));
  const visible = items.filter((item) =>
    discover ? !item.model : item.model && (filter === 'all' || group(item) === filter),
  );
  const counts = (which: typeof filter) =>
    items.filter((i) => i.model && (which === 'all' || group(i) === which)).length;
  const configured = items.filter((i) => i.model).length;
  const configuredNames = new Set(items.filter((i) => i.model).map((i) => i.name));
  const callable = publicIds?.filter((id) => matches(id) || configuredNames.has(id)) ?? [];
  const unavailable = data
    .filter((item) => item.failed)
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
          variant={discover ? 'secondary' : 'default'}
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
            : t('Search connected providers', '查找可添加的模型')}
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
      {!discover && (!query || callable.length > 0) && (
        <section className="space-y-2">
          <h2 className="text-sm font-semibold">
            {publicIds === undefined
              ? t('Checking public catalog…', '正在核对公开目录…')
              : publicIds === null
                ? t('Catalog unavailable. Refresh to retry.', '未能读取公开目录，请刷新重试。')
                : t(`Callable models (${callable.length})`, `可调用模型（${callable.length}）`)}
          </h2>
          {callable.length > 0 && (
            <div className="divide-y border-y">
              {callable.slice(0, showAllPublic ? undefined : 4).map((id) => (
                <div key={id} className="flex items-center justify-between gap-3 py-2">
                  <span className="break-all text-sm">{id}</span>
                  <Button asChild size="sm" variant="outline">
                    <Link to={`${workspaceModelsHref(workspace, workspaces)}?q=${encodeURIComponent(id)}`}>
                      {t('Try in workspace', '在工作空间试用')}
                    </Link>
                  </Button>
                </div>
              ))}
              {callable.length > 4 && (
                <Button variant="link" size="sm" onClick={() => setShowAllPublic(!showAllPublic)}>
                  {showAllPublic
                    ? t('Collapse', '收起')
                    : t('View all callable models', '查看全部可调用模型')}
                </Button>
              )}
            </div>
          )}
          {callable.length > 0 && (
            <p className="text-xs text-muted-foreground">
              {t(
                'Available through at least one source. Workspace permissions still apply.',
                '公开目录中至少有一条可用渠道。试用受工作空间权限限制。',
              )}
            </p>
          )}
        </section>
      )}
      <div role="status" className="text-sm text-muted-foreground">
        {loading || providerDirectoryLoading
          ? discover
            ? t('Finding new models…', '正在查询已接入供应商的新模型…')
            : t('Reading models and checking availability…', '正在读取模型并核对可用状态…')
          : discover
            ? t(`${visible.length} sources to compare`, `可添加 ${visible.length} 条渠道`)
            : t(
              `${configuredNames.size} models · ${configured} sources`,
              `${configuredNames.size} 个模型 · ${configured} 条渠道`,
            )}
      </div>
      {!loading && !discover && configured > 0 && (
        <div className="flex flex-wrap gap-1">
          {(['all', 'ready', 'review', 'paused'] as const).map((which) => (
            <Button
              key={which}
              size="sm"
              variant={filter === which ? 'secondary' : 'ghost'}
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
        <p className="text-sm">
          {filter === 'ready'
            ? t(
                'No callable routes here. Check a connection under Needs attention.',
                '暂无可调用渠道。可在「待处理」中检查连接。',
              )
            : t('No sources in this group.', '此分类下暂无渠道。')}
        </p>
      )}
      {failed && (
        <p role="alert" className="text-sm text-destructive">
          {t(
            'Some providers could not be read. Refresh to try again.',
            '部分供应商读取失败，结果可能不完整，请刷新重试。',
          )}{' '}
          {[...new Set(unavailable)].join(' / ')}
        </p>
      )}
      {!loading && (discover ? !visible.length : !configured && !callable.length) && (
        <div className="space-y-3 rounded-xl border p-6 text-sm">
          <p>
            {failed
              ? t(
                  'Retry failed connections or enter a model ID from the provider page.',
                  '请重试读取失败的渠道，或进入供应商详情手动添加。',
                )
              : !data.length
                ? t(
                    'Connect a provider with its API key to find models.',
                    '先用 API Key 接入供应商，再查找模型。',
                  )
                : discover
                  ? t(
                      'No match. You can enter the model ID from the provider page.',
                      '未找到匹配项。可在供应商详情中手动填写模型 ID。',
                    )
                  : t(
                      'No configured match. Search connected providers to find new models.',
                      '已添加的模型里没有匹配项。点击「查找可添加的模型」查询已接入的供应商。',
                    )}
          </p>
          <Button asChild variant="outline">
            <Link to="/admin/providers">{t('View providers', '查看供应商')}</Link>
          </Button>
        </div>
      )}
      {interrupted && (
        <div className="space-y-1 border-l-2 pl-3 text-sm" role="status">
          <p>{t('Last reviewed · availability unconfirmed', '刚才查看的模型 · 暂时无法确认是否可用')}</p>
          <p className="break-all">{comparison.id}</p>
          <p className="text-muted-foreground">{(interrupted.connection.provider ?? interrupted.connection.supplier)?.name} · {interrupted.connection.identity?.short_label}</p>
          <Button size="sm" variant="outline" disabled={loading} onClick={() => setRefresh(n=>n+1)}>
            {t('Retry lookup', '重新查询')}
          </Button>
        </div>
      )}
      {discover && !!visible.length && (
        <p className="text-sm text-muted-foreground">
          {t('Compare the same version and billing unit. Batch processing and live calls are separate options.', '先核对版本、币种和计费单位。批处理和实时调用分别报价。')}
        </p>
      )}
      <div className="divide-y">
        {visible.slice(0, limit).map((item) => {
          const { id, name, c, provider, path, model, record } = item;
          const paused = group(item) === 'paused';
          const key = c.identity?.short_label;
          const search = new URLSearchParams({ q: model?.alias || id });
          if (!model) {
            search.set('add', '1');
            search.set('compare', q);
          }
          if (key) search.set('key', key);
          return (
            <article
              key={JSON.stringify([c.id, model?.alias, id])}
              className="flex flex-wrap items-center justify-between gap-3 py-4"
            >
              <div className="min-w-0 flex-1 basis-64 space-y-1">
                <h2 className="break-all text-sm font-semibold">{name}</h2>
                {name !== id && <p className="break-all text-xs text-muted-foreground">{id}</p>}
                <p className="text-sm text-muted-foreground">
                  {provider?.name} · {key || c.name}
                  {record?.route_served_by_sibling && t(' · Another route is serving', ' · 另有渠道接单')}
                </p>
              </div>
              {!model && (
                <div className="min-w-0 flex-1 basis-64 text-sm tabular-nums">
                  {id.endsWith(':batch') && <Badge className="mb-2" variant="secondary">{t('Batch processing','批处理')}</Badge>}
                  <ChannelQuote model={item.candidate} price={item.advertised} />
                </div>
              )}
              {model && <Badge variant="secondary">
                {paused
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
                          ? t('Cost and trial', '查看成本与试用')
                          : model.upstream_isolated || record?.health_isolated
                            ? t('Review connection', '查看连接')
                            : t('Review cost and verify', '核价与验证')}
                  </Link>
                </Button>
              )}
            </article>
          );
        })}
      </div>
      {visible.length > limit && (
        <Button variant="outline" onClick={() => setLimit((n) => n + 40)}>
          {t('Show more', '显示更多')}
        </Button>
      )}
    </div>
  );
}
