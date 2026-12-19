import type { ProviderPriceEvidence, ProviderOffer } from '@niu-io/sdk/admin';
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
  offers?: Map<string, ProviderOffer> | null;
  catalogFailed?: boolean;
  failed?: boolean;
};

export async function providerOffers(token: string, provider: string, signal: AbortSignal) {
  const offers = new Map<string, ProviderOffer>();
  const cursors = new Set<string>();
  let after = '';
  do {
    const page = await request<{ data: ProviderOffer[]; next_after?: string }>(
      token, `/api/v1/admin/providers/${encodeURIComponent(provider)}/offers?limit=100${after ? `&after=${encodeURIComponent(after)}` : ''}`,
      'GET', undefined, signal,
    );
    for (const offer of page.data) offers.set(offer.model_alias, offer);
    after = page.next_after || '';
    if (after && cursors.has(after)) throw new Error('Price list unavailable.');
    cursors.add(after);
  } while (after && !signal.aborted);
  return offers;
}

export async function comparisonCatalog(token: string, key: string, signal: AbortSignal) {
  const result = await request<{ data: ProviderCatalogModel[]; pricing?: ProviderPriceEvidence }>(
    token, `${base}/${encodeURIComponent(key)}/catalog`, 'GET', undefined, signal,
  );
  const evidence = result.pricing;
  const advertised = evidence?.source === 'https://openrouter.ai/api/v1/models' && evidence.basis === 'advertised'
    ? new Map(evidence.prices.map(price => [price.model, price])) : undefined;
  return { catalog: result.data, advertised };
}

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
  const quotes = new Map<string, Promise<Map<string, ProviderOffer> | null>>();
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
            const provider = (connection.provider ?? connection.supplier)?.id;
            if (discover && provider && !quotes.has(provider)) {
              quotes.set(provider, providerOffers(token, provider, signal).catch(() => null));
            }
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
          const id = (connection.provider ?? connection.supplier)?.id;
          if (discover && id && item.models.length) {
            item.offers = await quotes.get(id);
            if (!signal.aborted) onProgress?.(results.map(row => ({ ...row })));
          }
          if (
            discover &&
            connection.enabled &&
            connection.has_credential &&
            !connection.identity?.paused_at
          ) {
            try {
              Object.assign(item, await comparisonCatalog(token, connection.id, signal));
            } catch {
              item.catalogFailed = true;
              item.failed = true;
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

// New imports have a disabled mapping until the first price is confirmed.
// Only use this fallback for a model without a matching readiness record.
export function awaitingInitialPrice(c: ProviderConnection, m: ProviderModel, hasOffer: boolean) {
  return c.enabled && c.has_credential && !c.identity?.paused_at && !m.upstream_isolated &&
    !hasOffer && !m.has_text_offer && !m.owner_funded && !m.capabilities.video_schema;
}

// Older routes may publish the channel alias even when a canonical ID is configured.
// Match complete callable IDs only. A similar name or an upstream ID is insufficient.
export function publishedModelId(model: ProviderModel, publicIds?: readonly string[] | null) {
  if (model.public_model_id && publicIds?.includes(model.public_model_id)) return model.public_model_id;
  return publicIds?.includes(model.alias) ? model.alias : undefined;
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
    publishedModelId(model, publicIds),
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
