import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { BatchOfficialPricingDialog } from '@/features/provider-business/BatchOfficialPricingDialog';
import { ModelDiscountDialog } from '@/features/provider-business/ModelDiscountDialog';
import {
  convertCurrencyNanosToCreditAtoms,
  isOfficialManualPricingProvider,
  matchOfficialReferencePrice,
  resolveOfficialProviderCatalog,
} from '@/features/provider-business/official-reference-prices';
import type { ResolvedModelRow } from '@/features/provider-business/ProviderModelsTable';
import type { ProviderConnection } from '@/features/providers/api';

const requestMock = vi.fn();

vi.mock('@/features/providers/api', async original => ({
  ...(await original<typeof import('@/features/providers/api')>()),
  request: (...args: unknown[]) => requestMock(...args),
}));

function makeConnection(overrides: Partial<ProviderConnection> = {}): ProviderConnection {
  return {
    id: 'conn-1',
    name: 'Anthropic key',
    adapter: 'anthropic',
    api_base: 'https://api.anthropic.com/v1',
    enabled: true,
    has_credential: true,
    owner_funded: false,
    revision: 1,
    provider: { id: 'prov-1', name: 'Anthropic', slug: 'anthropic' },
    ...overrides,
  } as ProviderConnection;
}

function makeRow(alias: string, upstreamModel: string, connection: ProviderConnection): ResolvedModelRow {
  const entry = {
    connection,
    model: {
      alias,
      upstream_model: upstreamModel,
      enabled: false,
      public_catalog: true,
      capabilities: { chat: true },
      revision: 1,
    },
  };
  return {
    alias,
    routes: [entry],
    primary: entry,
    offer: null,
    retail: null,
    upstream: null,
    stdInputNanos: null,
    stdOutputNanos: null,
    stdCachedNanos: null,
    stdCacheWriteNanos: null,
    stdReasoningOutputNanos: null,
    stdContextTiers: [],
    discountPercent: null,
    isActive: false,
    offerActiveButMissingRetail: false,
  } as unknown as ResolvedModelRow;
}

beforeEach(() => {
  requestMock.mockReset();
});

describe('official reference price matching & Credits conversion', () => {
  it('matches dated/prefixed flagship models across all 6 official providers and selects platform currency', () => {
    const anthropic = resolveOfficialProviderCatalog({ providerSlug: 'anthropic' });
    const claude = matchOfficialReferencePrice({
      catalog: anthropic,
      alias: 'anthropic/claude-sonnet-4-5-20250929',
      upstreamModel: 'claude-sonnet-4-5-20250929',
      platformCurrency: 'USD',
    });
    expect(claude).toMatchObject({
      matchedModel: 'claude-sonnet-4-5',
      currency: 'USD',
      input: '3.00',
      output: '15.00',
      cachedInput: '0.30',
      cacheWriteInput: '3.75',
    });

    const openai = resolveOfficialProviderCatalog({ apiBases: ['https://api.openai.com/v1'] });
    const gptMini = matchOfficialReferencePrice({
      catalog: openai,
      alias: 'openai/gpt-4.1-mini-2025-04-14',
      upstreamModel: 'gpt-4.1-mini-2025-04-14',
      platformCurrency: 'USD',
    });
    expect(gptMini?.matchedModel).toBe('gpt-4.1-mini');
    expect(gptMini?.input).toBe('0.40');

    const google = resolveOfficialProviderCatalog({ providerSlug: 'google' });
    const gemini = matchOfficialReferencePrice({
      catalog: google,
      alias: 'google/gemini-2.5-pro-preview-05-06',
      upstreamModel: 'models/gemini-2.5-pro-preview-05-06',
      platformCurrency: 'USD',
    });
    expect(gemini?.matchedModel).toBe('gemini-2.5-pro');

    const qwen = resolveOfficialProviderCatalog({ providerSlug: 'qwen' });
    const qwenCny = matchOfficialReferencePrice({
      catalog: qwen,
      alias: 'qwen/qwen-plus-latest',
      upstreamModel: 'qwen-plus-latest',
      platformCurrency: 'CNY',
    });
    expect(qwenCny?.currency).toBe('CNY');
    expect(qwenCny?.input).toBe('0.80');
    const qwenUsd = matchOfficialReferencePrice({
      catalog: qwen,
      alias: 'qwen/qwen-plus',
      platformCurrency: 'USD',
    });
    expect(qwenUsd?.currency).toBe('USD');
    expect(qwenUsd?.input).toBe('0.40');

    expect(resolveOfficialProviderCatalog({ providerSlug: 'glm' })?.defaultCurrency).toBe('CNY');
    expect(resolveOfficialProviderCatalog({ providerSlug: 'volcengine' })?.defaultCurrency).toBe('CNY');
  });

  it('treats MiniMax presets as official manual-pricing providers without a curated catalog', () => {
    expect(isOfficialManualPricingProvider('minimax')).toBe(true);
    expect(isOfficialManualPricingProvider('minimax-cn')).toBe(true);
    expect(resolveOfficialProviderCatalog({ providerSlug: 'minimax' })).toBeNull();
    expect(resolveOfficialProviderCatalog({ integrationType: 'minimax-cn' })).toBeNull();
    expect(isOfficialManualPricingProvider('openrouter')).toBe(false);
  });

  it('resolves Qianwen AI, QwenCloud, and legacy DashScope endpoints to the Qwen reference catalog', () => {
    expect(isOfficialManualPricingProvider('qwen')).toBe(true);
    expect(isOfficialManualPricingProvider('qwen-intl')).toBe(true);
    expect(resolveOfficialProviderCatalog({ integrationType: 'qwen-intl' })?.defaultCurrency).toBe('USD');
    expect(resolveOfficialProviderCatalog({ apiBases: ['https://maas.qianwenaiapi.com/compatible-mode/v1'] })?.defaultCurrency).toBe('CNY');
    expect(resolveOfficialProviderCatalog({ apiBases: ['https://maas.qwencloudapi.com/compatible-mode/v1'] })?.defaultCurrency).toBe('USD');
    expect(resolveOfficialProviderCatalog({ apiBases: ['https://ws-123.cn-beijing.maas.aliyuncs.com/compatible-mode/v1'] })?.defaultCurrency).toBe('CNY');
  });

  it('converts currency nanounits to Credits atoms cleanly', () => {
    // $3.00 / 1M tokens at 100 Credits per $1 USD => 300 Credits / 1M => 300_000_000_000 atoms
    expect(convertCurrencyNanosToCreditAtoms('3000000000', '100', '1000000000')).toBe('300000000000');
    expect(convertCurrencyNanosToCreditAtoms('0', '100', '1000000000')).toBe('0');
    expect(convertCurrencyNanosToCreditAtoms('3000000000', '0', '1000000000')).toBeNull();
  });
});

describe('BatchOfficialPricingDialog', () => {
  it('prefills dated official reference prices, applies markup via DropdownMenu, and publishes offers + standard prices', async () => {
    const conn = makeConnection();
    const rows = [
      makeRow('anthropic/claude-sonnet-4-5', 'claude-sonnet-4-5-20250929', conn),
      makeRow('anthropic/claude-haiku-4-5', 'claude-haiku-4-5-20251001', conn),
    ];
    requestMock.mockImplementation(async (_token, path) => {
      if (path === '/api/v1/admin/units') {
        return { data: { revision: '1', billing_mode: 'currency', definition: null } };
      }
      return { data: { ok: true } };
    });

    const onPublished = vi.fn();
    const user = userEvent.setup();
    const { container } = render(
      <BatchOfficialPricingDialog
        open
        token="admin-tok"
        providerId="prov-1"
        currency="USD"
        defaultDiscountPercent={100}
        catalog={resolveOfficialProviderCatalog({ providerSlug: 'anthropic' })}
        rows={rows}
        connections={[conn]}
        onClose={vi.fn()}
        onPublished={onPublished}
      />,
    );

    expect(container.querySelector('select')).toBeNull();
    expect(screen.getByText(/snapshot 2026-12-01/)).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Publish & activate (2)' })).toBeTruthy();

    await user.click(screen.getByRole('button', { name: /Selling price multiplier on upstream list price/i }));
    await user.click(await screen.findByRole('menuitemradio', { name: '+20% markup' }));
    await user.click(screen.getByRole('button', { name: 'Publish & activate (2)' }));

    await waitFor(() => expect(onPublished).toHaveBeenCalledWith({ published: 2, creditsPublished: 0 }));

    const offerCall = requestMock.mock.calls.find(
      c => c[1] === '/api/v1/admin/providers/prov-1/offers' && c[3]?.model_alias === 'anthropic/claude-sonnet-4-5',
    );
    expect(offerCall?.[3]).toMatchObject({
      prompt_rate: '3000000000',
      completion_rate: '15000000000',
      cached_prompt_rate: '300000000',
      cache_write_prompt_rate: '3750000000',
      activate: true,
    });

    const retailCall = requestMock.mock.calls.find(
      c => c[1] === '/api/v1/admin/pricing/standard-prices' && c[3]?.model_alias === 'anthropic/claude-sonnet-4-5',
    );
    // +20% markup on $3.00 => $3.60, $15.00 => $18.00
    expect(retailCall?.[3]?.schedule).toMatchObject({
      prompt_rate: '3600000000',
      completion_rate: '18000000000',
      cached_prompt_rate: '360000000',
      cache_write_prompt_rate: '4500000000',
    });
  });

  it('publishes Credits consumption tariffs sequentially with advancing revisions when billing_mode is credits', async () => {
    const conn = makeConnection();
    const rows = [
      makeRow('anthropic/claude-sonnet-4-5', 'claude-sonnet-4-5', conn),
      makeRow('anthropic/claude-haiku-4-5', 'claude-haiku-4-5', conn),
    ];
    let unitRev = 4;
    requestMock.mockImplementation(async (_token, path) => {
      if (path === '/api/v1/admin/units') {
        return {
          data: {
            revision: String(unitRev),
            billing_mode: 'credits',
            definition: {
              revision: '2',
              name: 'Niu Credits',
              display_precision: 2,
              atoms_per_unit: '1000000000',
            },
          },
        };
      }
      if (path === '/api/v1/admin/units/tariffs') {
        unitRev += 1;
        return { data: { revision: String(unitRev) } };
      }
      return { data: { ok: true } };
    });

    const onPublished = vi.fn();
    const user = userEvent.setup();
    render(
      <BatchOfficialPricingDialog
        open
        token="admin-tok"
        providerId="prov-1"
        currency="USD"
        defaultDiscountPercent={100}
        catalog={resolveOfficialProviderCatalog({ providerSlug: 'anthropic' })}
        rows={rows}
        connections={[conn]}
        onClose={vi.fn()}
        onPublished={onPublished}
      />,
    );

    expect(await screen.findByLabelText('Niu Credits per 1 USD')).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Publish & activate (2)' }));

    await waitFor(() => expect(onPublished).toHaveBeenCalledWith({ published: 2, creditsPublished: 2 }));
    const tariffCalls = requestMock.mock.calls.filter(c => c[1] === '/api/v1/admin/units/tariffs');
    expect(tariffCalls).toHaveLength(2);
    expect(tariffCalls[0][3]).toMatchObject({
      model_alias: 'anthropic/claude-sonnet-4-5',
      expected_revision: '4',
      definition_revision: '2',
    });
    expect(tariffCalls[1][3]).toMatchObject({
      model_alias: 'anthropic/claude-haiku-4-5',
      expected_revision: '5',
    });
  });
});

describe('ModelDiscountDialog cache write and reasoning fields', () => {
  it('fills official reference rates and submits cache_write_prompt_rate and reasoning_completion_rate', async () => {
    const onSubmit = vi.fn(async () => {});
    const user = userEvent.setup();
    const anthropic = resolveOfficialProviderCatalog({ providerSlug: 'anthropic' });
    const ref = matchOfficialReferencePrice({
      catalog: anthropic,
      alias: 'anthropic/claude-sonnet-4-5',
      platformCurrency: 'USD',
    });

    render(
      <ModelDiscountDialog
        open
        alias="anthropic/claude-sonnet-4-5"
        currency="USD"
        officialReference={ref}
        hasExistingCustomerPrice={false}
        enabling
        busy={false}
        error=""
        onClose={vi.fn()}
        onSubmit={onSubmit}
      />,
    );

    await user.click(screen.getByRole('button', { name: 'Fill reference rates' }));
    await user.type(screen.getByLabelText('Reasoning output price / 1M tokens'), '20.00');
    await user.click(screen.getByRole('button', { name: 'Save & enable' }));

    await waitFor(() => expect(onSubmit).toHaveBeenCalledOnce());
    expect(onSubmit).toHaveBeenCalledWith(
      expect.objectContaining({
        standardInputNanos: '3000000000',
        standardOutputNanos: '15000000000',
        standardCachedInputNanos: '300000000',
        standardCacheWriteNanos: '3750000000',
        standardReasoningOutputNanos: '20000000000',
      }),
    );
  });
});
