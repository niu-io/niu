import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { IconPlus, IconRefresh } from '@tabler/icons-react';
import PageHeader from '@/components/PageHeader';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Badge } from '@/components/ui/badge';
import { useDashboardContext } from '@/shell/dashboard-context';
import { useLocale } from '@/shell/ui-locale';
import {
  request,
  type ProviderCredentialOnboardingState,
  type ProviderConnection,
  type ProviderModel,
  type ProviderCatalogModel,
} from '@/features/providers/api';

const base = '/api/v1/admin/providers/connections';
type Inventory = {
  connection: ProviderConnection;
  models?: ProviderModel[];
  readiness?: ProviderCredentialOnboardingState['models'];
  catalog?: ProviderCatalogModel[];
  failed?: boolean;
};

// A catalog read is explicit. Never send the operator's search text to upstreams.
async function inventory(token: string, discover: boolean, signal: AbortSignal) {
  const { data } = await request<{ data: ProviderConnection[] }>(token, base, 'GET', undefined, signal);
  const keys = data.filter(
    (c) =>
      !c.owner_funded &&
      c.access_scope !== 'personal' &&
      !c.identity?.retired_at &&
      (c.provider || c.supplier),
  );
  let cursor = 0;
  const results: Inventory[] = [];
  await Promise.all(
    Array.from({ length: Math.min(3, keys.length) }, async () => {
      while (!signal.aborted && cursor < keys.length) {
        const connection = keys[cursor++];
        const item: Inventory = { connection };
        results.push(item);
        const path = `${base}/${encodeURIComponent(connection.id)}`;
        try {
          item.models = (
            await request<{ data: ProviderModel[] }>(token, `${path}/models`, 'GET', undefined, signal)
          ).data.filter((m) => m.vendor_id === connection.id && !m.owner_funded);
          if (item.models.length) {
            try {
              item.readiness = (
                await request<{ data: ProviderCredentialOnboardingState }>(
                  token,
                  `${path}/onboarding`,
                  'GET',
                  undefined,
                  signal,
                )
              ).data.models;
            } catch {
              item.failed = true;
            }
          }
          if (
            discover &&
            connection.enabled &&
            connection.has_credential &&
            !connection.identity?.paused_at
          ) {
            item.catalog = (
              await request<{ data: ProviderCatalogModel[] }>(
                token,
                `${path}/catalog`,
                'GET',
                undefined,
                signal,
              )
            ).data;
          }
        } catch {
          item.failed = true;
        }
      }
    }),
  );
  return results;
}

export default function ModelDirectory() {
  const {
    token,
    providerDirectory,
    providerDirectoryLoading,
    providerDirectoryError,
    reloadProviderDirectory,
  } = useDashboardContext();
  const { t } = useLocale();
  const [params, setParams] = useSearchParams();
  const q = params.get('q') ?? '';
  const query = q.trim().toLowerCase();
  const [requestState, setRequestState] = useState({ discover: false });
  const { discover } = requestState;
  const [limit, setLimit] = useState(40);
  const [data, setData] = useState<Inventory[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    setError(false);
    inventory(token, requestState.discover, controller.signal)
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
  }, [token, requestState]);
  const matches = (...names: (string | null | undefined)[]) =>
    names.some((n) => n?.toLowerCase().includes(query));
  const items = data.flatMap(({ connection: c, models, catalog, readiness }) => {
    const provider = c.provider ?? c.supplier;
    const slug = providerDirectory?.find((p) => p.id === provider?.id)?.slug;
    const path = slug ? `/admin/providers/${encodeURIComponent(slug)}` : '';
    const known = new Set(models?.map((m) => m.upstream_model));
    const list: { id: string; name: string; model?: ProviderModel }[] = [];
    for (const model of models ?? []) {
      if (matches(model.alias, model.public_model_id, model.upstream_model, provider?.name))
        list.push({ id: model.upstream_model, name: model.public_model_id || model.alias, model });
    }
    for (const m of catalog ?? []) {
      if (!known.has(m.id) && matches(m.name, m.id, provider?.name)) {
        known.add(m.id);
        list.push({ id: m.id, name: m.name || m.id });
      }
    }
    const status = new Map(readiness?.filter((r) => r.vendor_id === c.id).map((r) => [r.model_alias, r]));
    return list.map((item) => {
      const record = item.model && status.get(item.model.alias);
      return { ...item, path, c, provider, record: record?.upstream_model === item.id ? record : undefined };
    });
  });
  items.sort((a, b) => a.name.localeCompare(b.name) || Number(!a.model) - Number(!b.model));
  const configured = items.filter((i) => i.model).length;
  const configuredNames = new Set(items.filter((i) => i.model).map((i) => i.name));
  const unavailable = data
    .filter((item) => item.failed)
    .map((item) => (item.connection.provider ?? item.connection.supplier)?.name)
    .filter(Boolean);

  const failed = error || providerDirectoryError || data.some((i) => i.failed);
  return (
    <div className="space-y-5">
      <PageHeader
        title={t('Models', '模型')}
        action={
          <Button asChild>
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
          className="min-w-0 flex-1 basis-56"
          value={q}
          aria-label={t('Find a model', '查找模型')}
          placeholder={t('Model name, ID or provider', '搜索模型名称、ID 或供应商')}
          onChange={(e) => {
            setLimit(40);
            setParams(e.target.value ? { q: e.target.value } : {}, { replace: true });
          }}
        />
        <Button
          variant={discover ? 'secondary' : 'default'}
          disabled={loading || !data.length}
          onClick={() => {
            setRequestState({ discover: !discover });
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
            setRequestState({ discover });
          }}
        >
          <IconRefresh size={16} />
        </Button>
      </div>
      <div role="status" className="text-sm text-muted-foreground">
        {loading || providerDirectoryLoading
          ? t('Reading model lists…', '正在读取模型列表…')
          : t(
              `${configuredNames.size} models · ${configured} sources`,
              `${configuredNames.size} 个模型 · ${configured} 条渠道`,
            )}
        {!loading &&
          discover &&
          t(` · ${items.length - configured} available to add`, ` · 可添加 ${items.length - configured} 条`)}
      </div>
      {failed && (
        <p role="alert" className="text-sm text-destructive">
          {t(
            'Some providers could not be read. Refresh to try again.',
            '部分供应商读取失败，结果可能不完整，请刷新重试。',
          )}{' '}
          {[...new Set(unavailable)].join(' / ')}
        </p>
      )}
      {!loading && !items.length && (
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
      <div className="divide-y">
        {items.slice(0, limit).map(({ id, name, c, provider, path, model, record }) => {
          const key = c.identity?.short_label;
          const search = new URLSearchParams({ q: model?.alias || id });
          if (!model) search.set('add', '1');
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
              <Badge variant="secondary">
                {!model
                  ? t('Available to add', '可添加')
                  : record?.callable_ready
                    ? t('Verified', '已验证可用')
                    : model.upstream_isolated || record?.health_isolated
                      ? t('Upstream unavailable', '上游暂不可用')
                      : !(model.configured_enabled ?? model.enabled)
                        ? t('Disabled', '已停用')
                        : record
                          ? t('Check cost or verification', '待核价或验证')
                          : t('Configured', '已添加')}
              </Badge>
              {path && (
                <Button asChild size="sm" variant={model ? 'outline' : 'default'}>
                  <Link to={`${path}?${search}`}>
                    {model ? t('Manage and check cost', '管理与核价') : t('Add model', '添加模型')}
                  </Link>
                </Button>
              )}
            </article>
          );
        })}
      </div>
      {items.length > limit && (
        <Button variant="outline" onClick={() => setLimit((n) => n + 40)}>
          {t('Show more', '显示更多')}
        </Button>
      )}
    </div>
  );
}
