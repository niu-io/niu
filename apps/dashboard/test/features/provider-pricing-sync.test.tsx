import { afterEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import {
  extractUpstreamStandardPrices,
  formatDiscountBadge,
  inferDiscountPercent,
} from '@/features/provider-business/upstream-pricing';
import {
  activateProviderModel,
  buildResolvedModelRow,
  buildStandardAndPurchaseSchedules,
  isRetailBelowPurchaseSchedule,
  shouldAutoSyncCustomerPrice,
  syncProviderPolicyModels,
} from '@/features/provider-business/provider-model-actions';
import { ProviderModelsTable } from '@/features/provider-business/ProviderModelsTable';
import { PriceComparison } from '@/features/retail-pricing/pricing-health';
import type { ProviderConnection } from '@/features/providers/api';
import type { ProviderOffer, RetailPriceRecord } from '@niu-io/sdk/admin';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('Provider standard pricing alignment & below_cost prevention', () => {
  it('extracts cache_write_tokens and reasoning_tokens alongside input/output/cached rates', () => {
    const map = extractUpstreamStandardPrices({
      data: {
        status: 'ok',
        prices: [
          {
            model: 'anthropic/claude-sonnet-4',
            rates: [
              { meter: 'input_tokens', amount: '3', currency: 'USD', per_units: 1_000_000 },
              { meter: 'output_tokens', amount: '15', currency: 'USD', per_units: 1_000_000 },
              { meter: 'cached_input_tokens', amount: '0.3', currency: 'USD', per_units: 1_000_000 },
              { meter: 'cache_write_tokens', amount: '3.75', currency: 'USD', per_units: 1_000_000 },
              { meter: 'cache_write_tokens', amount: '6', currency: 'USD', per_units: 1_000_000, condition: '1h' },
            ],
          },
        ],
      },
    });
    const entry = map.get('anthropic/claude-sonnet-4');
    expect(entry).toBeDefined();
    expect(entry?.inputPer1MNanos).toBe('3000000000');
    expect(entry?.outputPer1MNanos).toBe('15000000000');
    expect(entry?.cachedInputPer1MNanos).toBe('300000000');
    expect(entry?.cacheWriteInputPer1MNanos).toBe('3750000000');
  });

  it('keeps standard and purchase schedules identical across all dimensions at 100% (no discount) and flags stale below-cost retail schedules for repair', () => {
    const staleRetail: RetailPriceRecord = {
      price_id: '00000000-0000-0000-0000-000000000001',
      model_alias: 'openrouter/claude-sonnet-4',
      currency: 'USD',
      version: '1',
      revision: '00000000-0000-0000-0000-000000000002',
      published_at: '2026-11-26T00:00:00Z',
      schedule: {
        kind: 'text',
        prompt_rate: '3000000000',
        completion_rate: '15000000000',
        cached_prompt_rate: '300000000',
        // Previously hardcoded to null, falling back to 3.00 < 3.75 cache write!
        cache_write_prompt_rate: null,
        reasoning_completion_rate: null,
        request_fee_nanos: '0',
        minimum_charge_nanos: '0',
        context_tiers: [],
      },
    };
    const offer: ProviderOffer = {
      id: '00000000-0000-0000-0000-000000000003',
      model_alias: 'openrouter/claude-sonnet-4',
      revision: '00000000-0000-0000-0000-000000000004',
      active: true,
      qualified: true,
      route_ready: true,
      currency: 'USD',
      prompt_rate: '3000000000',
      completion_rate: '15000000000',
      cached_prompt_rate: '300000000',
      cache_write_prompt_rate: '3750000000',
      reasoning_completion_rate: null,
      context_tiers: [
        {
          minimum_input_tokens: '200000',
          prompt_rate: '6000000000',
          completion_rate: '22500000000',
          cached_prompt_rate: '600000000',
          cache_write_prompt_rate: '7500000000',
          reasoning_completion_rate: null,
        },
      ],
    };

    const upstreamMap = extractUpstreamStandardPrices({
      data: {
        status: 'ok',
        prices: [
          {
            model: 'anthropic/claude-sonnet-4',
            rates: [
              { meter: 'input_tokens', amount: '3', currency: 'USD', per_units: 1_000_000 },
              { meter: 'output_tokens', amount: '15', currency: 'USD', per_units: 1_000_000 },
              { meter: 'cached_input_tokens', amount: '0.3', currency: 'USD', per_units: 1_000_000 },
              { meter: 'cache_write_tokens', amount: '3.75', currency: 'USD', per_units: 1_000_000 },
            ],
          },
        ],
      },
    });

    const row = buildResolvedModelRow({
      alias: 'openrouter/claude-sonnet-4',
      entriesByAlias: new Map(),
      offerByAlias: new Map([['openrouter/claude-sonnet-4', offer]]),
      retailPrices: new Map([['openrouter/claude-sonnet-4', staleRetail]]),
      upstreamPrices: upstreamMap,
      commercialEnabled: true,
      platformCurrency: 'USD',
      connections: [],
    });

    const pricingBase = {
      standardInputNanos: row.stdInputNanos ?? '0',
      standardOutputNanos: row.stdOutputNanos ?? '0',
      standardCachedInputNanos: row.stdCachedNanos,
      discountPercent: 100,
      purchaseInputNanos: row.stdInputNanos ?? '0',
      purchaseOutputNanos: row.stdOutputNanos ?? '0',
      purchaseCachedInputNanos: row.stdCachedNanos,
    };

    // Stale retail record missing cache_write_prompt_rate and context_tiers IS detected as below purchase
    expect(shouldAutoSyncCustomerPrice(row, pricingBase, 'USD')).toBe(true);

    const { standard, purchase } = buildStandardAndPurchaseSchedules(row, pricingBase);
    expect(standard).toEqual(purchase);
    expect(standard.cache_write_prompt_rate).toBe('3750000000');
    expect(standard.context_tiers).toHaveLength(1);
    expect(standard.context_tiers?.[0]?.prompt_rate).toBe('6000000000');

    // Once aligned 1:1 with Provider (100% no discount), it is NOT below purchase schedule
    const alignedRetail: RetailPriceRecord = {
      ...staleRetail,
      schedule: {
        ...staleRetail.schedule,
        kind: 'text',
        cache_write_prompt_rate: standard.cache_write_prompt_rate ?? null,
        reasoning_completion_rate: standard.reasoning_completion_rate ?? null,
        context_tiers: standard.context_tiers ?? [],
      },
    };
    expect(isRetailBelowPurchaseSchedule(alignedRetail, purchase, 'USD')).toBe(false);
    expect(shouldAutoSyncCustomerPrice({ ...row, retail: alignedRetail }, pricingBase, 'USD')).toBe(false);
  });

  it('never renders Below purchase cost warning when rates match (no_lower_unit_rates) or when supply is inactive', () => {
    const equalRender = render(
      <PriceComparison sellingLabel="Standard selling price" modelAlias="openrouter/gpt-4o" currency="USD"
        health={{
          advisory: true,
          supply_status: 'active',
          active_supply_routes: 1,
          active_providers: ['OpenRouter'],
          checks: [
            {
              route: 'openrouter/gpt-4o',
              provider: 'OpenRouter',
              status: 'no_lower_unit_rates',
              dimensions: [],
              message: 'Unit-rate comparison only.',
              rates: [{ dimension: 'Input', minimum_input_tokens: '0', selling: '1200000000', purchase: '1200000000' }],
            },
          ],
        }}
      />,
    );
    expect(equalRender.container.textContent).not.toContain('Below purchase cost');
    expect(equalRender.container.textContent).not.toContain('低于采购成本');
    expect(equalRender.container.textContent).toContain('$1.2');
    expect(equalRender.getByRole('heading', { level: 3 }).textContent).toBe('OpenRouter');
    expect(equalRender.container.querySelector('[data-label="Standard selling price"]')?.textContent).toContain('$1.2');
    equalRender.unmount();

    render(
      <PriceComparison sellingLabel="Standard selling price" currency="USD"
        health={{
          advisory: true,
          supply_status: 'inactive',
          active_supply_routes: 0,
          active_providers: [],
          checks: [
            {
              route: 'openrouter/gpt-4o',
              provider: 'OpenRouter',
              status: 'below_cost',
              dimensions: [{ dimension: 'Input', minimum_input_tokens: '0' }],
              message: 'Disabled route.',
            },
          ],
        }}
      />,
    );
    expect(screen.queryByText(/Below purchase cost|低于采购成本/)).toBeNull();
    expect(screen.getByText(/No active purchase quote|暂无生效采购报价/)).toBeTruthy();
  });

  it('distinguishes backend-verified official_list from channel_advertised and never inherits GA prices onto preview/exp models', async () => {
    const channelMap = extractUpstreamStandardPrices({
      data: {
        status: 'available',
        basis: 'advertised',
        prices: [
          {
            model: 'google/gemini-2.5-flash',
            rates: [
              { meter: 'input_tokens', amount: '0.30', currency: 'USD', per_units: 1_000_000 },
              { meter: 'output_tokens', amount: '2.50', currency: 'USD', per_units: 1_000_000 },
            ],
          },
        ],
      },
    });
    expect(channelMap.get('google/gemini-2.5-flash')?.source).toBe('channel_advertised');

    const officialMap = extractUpstreamStandardPrices({
      data: {
        status: 'available',
        basis: 'official_list',
        prices: [
          {
            model: 'gemini-2.5-flash',
            rates: [
              { meter: 'input_tokens', amount: '0.30', currency: 'USD', per_units: 1_000_000, condition: 'paid_standard' },
              { meter: 'output_tokens', amount: '2.50', currency: 'USD', per_units: 1_000_000, condition: 'paid_standard' },
            ],
          },
        ],
      },
    });
    expect(officialMap.get('gemini-2.5-flash')?.source).toBe('official');

    const { OFFICIAL_PROVIDER_CATALOGS, matchOfficialReferencePrice } = await import(
      '@/features/provider-business/official-reference-prices'
    );
    expect(
      matchOfficialReferencePrice({
        catalog: OFFICIAL_PROVIDER_CATALOGS.google,
        alias: 'google/gemini-2.5-flash',
        upstreamModel: 'gemini-2.5-flash',
        platformCurrency: 'USD',
      }),
    ).not.toBeNull();
    expect(
      matchOfficialReferencePrice({
        catalog: OFFICIAL_PROVIDER_CATALOGS.google,
        alias: 'google/gemini-2.5-flash-preview-09-2025',
        upstreamModel: 'gemini-2.5-flash-preview-09-2025',
        platformCurrency: 'USD',
      }),
    ).toBeNull();
    expect(
      matchOfficialReferencePrice({
        catalog: OFFICIAL_PROVIDER_CATALOGS.google,
        alias: 'google/gemini-2.5-flash-latest',
        upstreamModel: 'gemini-2.5-flash-latest',
        platformCurrency: 'USD',
      }),
    ).toBeNull();
  });

  it('never renders a positive non-zero procurement price as 0% or 0 折', () => {
    const tiny = inferDiscountPercent('100000', '1000000000'); // 0.01%
    expect(tiny).not.toBeNull();
    expect(tiny!).toBeGreaterThan(0);
    expect(formatDiscountBadge(tiny, true)).not.toContain('0 折');
    expect(formatDiscountBadge(tiny, true)).not.toContain('(0%)');
    expect(formatDiscountBadge(tiny, false)).toContain('<0.1%');

    const trueFree = inferDiscountPercent('0', '1000000000');
    expect(trueFree).toBe(0);
    expect(formatDiscountBadge(trueFree, true)).toBe('免费 (0%)');
    expect(formatDiscountBadge(trueFree, false)).toBe('Free (0%)');
  });

  it('merges multi-source cost comparisons into one unified table without internal route suffixes and preserves pending-pricing keys', () => {
    const { container } = render(
      <PriceComparison
        currency="USD"
        sellingLabel="Standard price"
        modelAlias="gemini-2.5-flash"
        health={{
          advisory: true,
          supply_status: 'active',
          active_supply_routes: 2,
          active_providers: ['Google AI Studio', 'OpenRouter'],
          checks: [
            {
              route: 'gemini-2.5-flash--internal-vendor-1',
              provider: 'Google AI Studio',
              key_short_label: 'K-01',
              key_last4: '1111',
              status: 'no_lower_unit_rates',
              dimensions: [],
              rates: [
                { dimension: 'Input', minimum_input_tokens: '0', selling: '500000000', purchase: '300000000' },
              ],
            },
            {
              route: 'gemini-2.5-flash--internal-vendor-2',
              provider: 'OpenRouter',
              key_short_label: 'K-02',
              key_last4: '2222',
              status: 'no_lower_unit_rates',
              dimensions: [],
              rates: [
                { dimension: 'Input', minimum_input_tokens: '0', selling: '500000000', purchase: '350000000' },
              ],
            },
          ],
          pending_sources: [
            {
              provider: 'Google AI Studio',
              key_short_label: 'K-03',
              key_last4: '1111',
              same_last4_disambiguator: 2,
              pricing_wait_status: 'awaiting_official_reference',
            },
          ],
        }}
      />,
    );
    // Single unified table instead of duplicate stacked tables per route!
    expect(container.querySelectorAll('table')).toHaveLength(1);
    expect(screen.getByText('Google AI Studio · K-01 ••••1111')).toBeTruthy();
    expect(screen.getByText('OpenRouter · K-02 ••••2222')).toBeTruthy();
    expect(screen.getByText('Google AI Studio · K-03 ••••1111 #2')).toBeTruthy();
    expect(screen.getByText('Awaiting official pricing')).toBeTruthy();
    // Internal route suffixes MUST NOT be exposed!
    expect(container.textContent).not.toContain('internal-vendor-1');
    expect(container.textContent).not.toContain('internal-vendor-2');
  });

  it('resolves unified calling identity and retail price for secondary custom-provider pool routes without duplicate retail creation', async () => {
    const connection: ProviderConnection = {
      id: '22222222-2222-2222-2222-222222222222',
      name: 'Magnolia Local K-01',
      adapter: 'openai',
      api_base: 'http://127.0.0.1:5608/v1',
      enabled: true,
      has_credential: true,
      owner_funded: false,
      revision: '1',
    };
    const model = {
      alias: 'magnolia-local/qwen2.5-0.5b-instruct',
      public_model_id: 'openai/qwen2.5-0.5b-instruct',
      vendor_id: connection.id,
      upstream_model: 'qwen2.5-0.5b-instruct',
      public_catalog: true,
      enabled: true,
      available: true,
      owner_funded: false,
      capabilities: { chat: true, streaming: true, tools: true },
      pricing: null,
      revision: '2',
    };
    const offer: ProviderOffer = {
      id: '33333333-3333-3333-3333-333333333333',
      model_alias: 'magnolia-local/qwen2.5-0.5b-instruct',
      public_model_id: 'openai/qwen2.5-0.5b-instruct',
      revision: '44444444-4444-4444-4444-444444444444',
      active: true,
      qualified: true,
      route_ready: true,
      rate_kind: 'text',
      currency: 'USD',
      prompt_rate: '500000000',
      completion_rate: '1500000000',
      cached_prompt_rate: null,
      cache_write_prompt_rate: null,
      reasoning_completion_rate: null,
      context_tiers: [],
    };
    const unifiedRetail: RetailPriceRecord = {
      price_id: '55555555-5555-5555-5555-555555555555',
      model_alias: 'openai/qwen2.5-0.5b-instruct',
      currency: 'USD',
      version: '1',
      revision: '66666666-6666-6666-6666-666666666666',
      published_at: '2026-12-15T16:00:00Z',
      schedule: {
        kind: 'text',
        prompt_rate: '1000000000',
        completion_rate: '2000000000',
        cached_prompt_rate: null,
        cache_write_prompt_rate: null,
        reasoning_completion_rate: null,
        request_fee_nanos: '0',
        minimum_charge_nanos: '0',
        context_tiers: [],
      },
    };
    const entriesByAlias = new Map([[model.alias, [{ connection, model }]]]);
    const offerByAlias = new Map([[offer.model_alias, offer]]);
    const retailPrices = new Map([[unifiedRetail.model_alias, unifiedRetail]]);

    const row = buildResolvedModelRow({
      alias: model.alias,
      entriesByAlias,
      offerByAlias,
      retailPrices,
      upstreamPrices: new Map(),
      commercialEnabled: true,
      platformCurrency: 'USD',
      connections: [connection],
    });

    expect(row.alias).toBe('magnolia-local/qwen2.5-0.5b-instruct');
    expect(row.publicId).toBe('openai/qwen2.5-0.5b-instruct');
    expect(row.isSharedIdentity).toBe(true);
    expect(row.retail?.model_alias).toBe('openai/qwen2.5-0.5b-instruct');
    expect(row.isActive).toBe(true);
    expect(row.offerActiveButMissingRetail).toBe(false);

    // Table must render the unified calling name, Enabled status, and Disable action — never internal alias or Needs selling price.
    const { container } = render(
      <ProviderModelsTable
        rows={[row]}
        commercialEnabled
        platformCurrency="USD"
        canManage
        busy={false}
        rowBusy=""
        hasEnabledKey
        hasConnections
        selectedAliases={new Set()}
        allVisibleSelected={false}
        checks={{}}
        onToggleAll={() => {}}
        onToggleRow={() => {}}
        onEnable={() => {}}
        onDisable={() => {}}
        onOpenDiscount={() => {}}
        onCheck={() => {}}
        onEditRoute={() => {}}
        onAddRoute={() => {}}
        onMediaRates={() => {}}
      />,
    );
    expect(screen.getByText('openai/qwen2.5-0.5b-instruct')).toBeTruthy();
    expect(screen.getByText('Enabled')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Disable' })).toBeTruthy();
    expect(container.textContent).not.toContain('magnolia-local/qwen2.5-0.5b-instruct');
    expect(container.textContent).not.toContain('Needs selling price');

    // Batch policy sync must recognize the row is already active and issue zero HTTP calls.
    const fetchSpy = vi.fn<typeof fetch>();
    vi.stubGlobal('fetch', fetchSpy);
    const syncResult = await syncProviderPolicyModels({
      token: 'admin-token',
      providerId: 'provider-magnolia',
      mode: 'all',
      defaultDiscountBps: 10000,
      allowlistedModels: [],
      blocklistedModels: [],
      commercialEnabled: true,
      platformCurrency: 'USD',
      connections: [connection],
      rows: [row],
      updateExistingDiscounts: false,
    });
    expect(syncResult).toEqual({ activated: 0, disabled: 0, skippedUnpriced: 0, failures: [] });
    expect(fetchSpy).not.toHaveBeenCalled();

    // Re-enabling a temporarily disabled secondary route keeps original channel alias for the offer
    // and NEVER creates a duplicate retail price under magnolia-local/* or overwrites openai/*.
    const disabledRow = buildResolvedModelRow({
      alias: model.alias,
      entriesByAlias: new Map([[model.alias, [{ connection, model: { ...model, enabled: false } }]]]),
      offerByAlias: new Map([[offer.model_alias, { ...offer, active: false, route_ready: false }]]),
      retailPrices,
      upstreamPrices: new Map(),
      commercialEnabled: true,
      platformCurrency: 'USD',
      connections: [connection],
    });
    expect(disabledRow.isActive).toBe(false);
    expect(disabledRow.publicId).toBe('openai/qwen2.5-0.5b-instruct');

    const calls: Array<{ url: string; method: string; body: unknown }> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        calls.push({
          url,
          method: init?.method ?? 'GET',
          body: init?.body ? JSON.parse(String(init.body)) : null,
        });
        return Response.json({ data: { ok: true } });
      }),
    );

    await activateProviderModel({
      token: 'admin-token',
      providerId: 'provider-magnolia',
      commercialEnabled: true,
      platformCurrency: 'USD',
      info: disabledRow,
      connections: [connection],
      pricing: {
        standardInputNanos: '500000000',
        standardOutputNanos: '1500000000',
        standardCachedInputNanos: null,
        discountPercent: 100,
        purchaseInputNanos: '500000000',
        purchaseOutputNanos: '1500000000',
        purchaseCachedInputNanos: null,
        updateCustomerPrice: true,
      },
    });
    expect(calls.some(c => c.url.includes('/standard-prices'))).toBe(false);
    expect(calls.find(c => c.url.includes('/offers'))?.body).toMatchObject({
      model_alias: 'magnolia-local/qwen2.5-0.5b-instruct',
      activate: true,
    });
  });
});
