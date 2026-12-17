import type { ProviderPriceEvidence } from '@niu-io/sdk/admin';
import {
  request,
  type ProviderCredentialOnboardingState,
  type ProviderConnection,
  type ProviderModel,
  type ProviderCatalogModel,
} from '@/features/providers/api';

const base = '/api/v1/admin/providers/connections';
export type Inventory = {
  connection: ProviderConnection;
  models?: ProviderModel[];
  readiness?: ProviderCredentialOnboardingState['models'];
  catalog?: ProviderCatalogModel[];
  advertised?: Map<string, ProviderPriceEvidence['prices'][number]>;
  failed?: boolean;
};

// A catalog read is explicit. Never send the operator's search text to upstreams.
export async function inventory(
  token: string,
  discover: boolean,
  signal: AbortSignal,
  onProgress?: (items: Inventory[]) => void,
) {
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
          if (!signal.aborted) onProgress?.(results.map((row) => ({ ...row })));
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
            const result = await request<{ data: ProviderCatalogModel[]; pricing?: ProviderPriceEvidence }>(
              token, `${path}/catalog`, 'GET', undefined, signal,
            );
            item.catalog = result.data;
            if (result.pricing?.source === 'https://openrouter.ai/api/v1/models' && result.pricing.basis === 'advertised') {
              item.advertised = new Map(result.pricing.prices.map(price => [price.model, price]));
            }
          }
        } catch {
          item.failed = true;
        }
        if (!signal.aborted) onProgress?.(results.map((row) => ({ ...row })));
      }
    }),
  );
  return results;
}

export function alternateSources(rows: Inventory[], current: ProviderModel) {
  const publicId = current.public_model_id || current.alias;
  const candidates = new Set<string>();
  for (const { connection, models, readiness } of rows) {
    for (const model of models ?? []) {
      if (connection.id === current.vendor_id && model.alias === current.alias) continue;
      if ((model.public_model_id || model.alias) !== publicId) continue;
      if (
        readiness?.some(
          (r) =>
            r.vendor_id === connection.id &&
            r.model_alias === model.alias &&
            r.upstream_model === model.upstream_model &&
            r.callable_ready,
        )
      ) {
        candidates.add(
          [
            connection.provider?.name || connection.supplier?.name,
            connection.identity?.short_label || connection.name,
          ].join(' · '),
        );
      }
    }
  }
  return { names: [...candidates], incomplete: rows.some((row) => row.failed) };
}

// Before per-key onboarding records existed, callable status was recorded
// against the public model. Require both route health and the exact public ID.
export function publishedRoute(
  connection: ProviderConnection,
  model: ProviderModel,
  publicIds?: readonly string[] | null,
) {
  return Boolean(
    connection.enabled &&
    connection.has_credential &&
    !connection.identity?.paused_at &&
    !connection.identity?.retired_at &&
    model.available === true &&
    !model.upstream_isolated &&
    (model.configured_enabled ?? model.enabled) &&
    publicIds?.includes(model.public_model_id || model.alias),
  );
}

export function isolationReason(issue: string | null | undefined, t: (en: string, zh: string) => string) {
  switch (issue) {
    case 'credential_cooling_down': return t('Key temporarily unavailable', '密钥暂不可用');
    case 'upstream_refused': return t('Access refused by provider', '上游拒绝访问');
    case 'upstream_model_not_found': return t('Model not found by provider', '上游找不到模型');
    case 'upstream_rate_limited': return t('Provider rate limit', '上游限流');
    case 'upstream_region_unavailable': return t('Region unavailable', '当前地区不可用');
    default: return t('Upstream unavailable', '上游暂不可用');
  }
}
