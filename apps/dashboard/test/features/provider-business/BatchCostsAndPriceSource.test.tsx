import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ProviderOffer, ProviderPriceSource, RetailPriceRecord, RetailPromotionPage } from '@niu-io/sdk/admin';
import { BatchCosts } from '@/features/provider-business/BatchCosts';
import PriceSource, { PriceReference } from '@/features/provider-business/PriceSource';
import type { Row } from '@/features/provider-business/ModelCosts';

const providerId = 'prov-safety-1';

type PriceSourceData = NonNullable<ProviderPriceSource['data']>;

function makeQuote(
  model: string,
  rates: Array<{
    tier?: string;
    meter: string;
    unit?: string;
    amount: string;
    condition?: string;
  }>,
  opts?: {
    currency?: 'USD' | 'CNY';
    incomplete?: boolean;
    images?: Array<{ resolution: string; tokens: number; paragraph: number }>;
  },
): PriceSourceData['quotes'][string] {
  return {
    source: 'https://openrouter.ai/api/v1/models',
    digest: `digest-${model}`,
    extractor: 'openrouter',
    currency: opts?.currency ?? 'USD',
    incomplete: opts?.incomplete ?? false,
    paragraphs: [`${model} pricing`],
    attempts: [],
    quote: {
      model,
      rates: rates.map((r, index) => ({
        tier: r.tier ?? 'Standard',
        meter: r.meter,
        unit: r.unit ?? '1M tokens',
        amount: r.amount,
        condition: r.condition ?? '',
        paragraph: index,
      })),
      images: opts?.images ?? [],
    },
  };
}

function makePriceSourceResponse(
  overrides: Partial<PriceSourceData> = {},
): ProviderPriceSource {
  return {
    native_documents: [],
    suggested: { kind: 'api', url: 'https://openrouter.ai/api/v1/models' },
    configured: true,
    data: {
      kind: 'api',
      issue: null,
      url: 'https://openrouter.ai/api/v1/models',
      revision: 3,
      daily: false,
      bps: 10000,
      checked: '2026-12-25T04:00:00Z',
      status: 'ready',
      failures: [],
      adjustments: {},
      quotes: {},
      ...overrides,
    },
  };
}

function makeRow(opts: {
  id: string;
  alias: string;
  upstream: string;
  prompt: string;
  completion: string;
  revision?: string;
  active?: boolean;
  currency?: string;
  publicModelId?: string | null;
  requestFee?: string;
  rateKind?: 'text' | 'media';
  sellingPrice?: Row['model']['selling_price'];
}): Row {
  const offer: ProviderOffer =
    opts.rateKind === 'media'
      ? {
          id: opts.id,
          model_alias: opts.alias,
          public_model_id: opts.publicModelId ?? opts.alias,
          revision: opts.revision ?? `rev-${opts.id}`,
          active: opts.active ?? true,
          qualified: true,
          route_ready: true,
          rate_kind: 'media',
          currency: null,
          prompt_rate: null,
          completion_rate: null,
        }
      : {
          id: opts.id,
          model_alias: opts.alias,
          public_model_id: opts.publicModelId ?? opts.alias,
          revision: opts.revision ?? `rev-${opts.id}`,
          active: opts.active ?? true,
          qualified: true,
          route_ready: true,
          rate_kind: 'text',
          currency: opts.currency ?? 'USD',
          prompt_rate: opts.prompt,
          completion_rate: opts.completion,
          cached_prompt_rate: null,
          cache_write_prompt_rate: null,
          reasoning_completion_rate: null,
          context_tiers: [],
          purchase_request_fee_nanos: opts.requestFee ?? '0',
        };
  return {
    callableId: opts.publicModelId ?? opts.alias,
    offer,
    model: {
      vendor_id: 'conn-1',
      vendor_revision: 1,
      model_alias: opts.alias,
      upstream_model: opts.upstream,
      probe_status: 'verified',
      pricing_status: 'verified_official',
      callable_ready: true,
      pricing_details: null,
      vendor_enabled: true,
      selling_price: opts.sellingPrice,
    },
  };
}

function makeRetailRecord(opts: {
  priceId: string;
  alias: string;
  prompt: string;
  completion: string;
  currency?: string;
  requestFee?: string;
}): RetailPriceRecord {
  return {
    price_id: opts.priceId,
    model_alias: opts.alias,
    currency: opts.currency ?? 'USD',
    version: '1',
    revision: `retail-rev-${opts.priceId}`,
    published_at: '2026-12-24T00:00:00Z',
    schedule: {
      kind: 'text',
      prompt_rate: opts.prompt,
      completion_rate: opts.completion,
      cached_prompt_rate: null,
      cache_write_prompt_rate: null,
      reasoning_completion_rate: null,
      minimum_charge_nanos: '0',
      request_fee_nanos: opts.requestFee ?? '0',
      context_tiers: [],
    },
  };
}

function emptyPromotionPage(record: RetailPriceRecord): RetailPromotionPage {
  return {
    price_id: record.price_id,
    model_alias: record.model_alias,
    currency: record.currency,
    current_version: record.version,
    as_of: '1798170000',
    standard: record,
    next_before: null,
    data: [],
  };
}

beforeEach(() => {
  localStorage.setItem('niu-dashboard-locale', 'en');
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  localStorage.removeItem('niu-dashboard-locale');
});

describe('PriceReference single-model safety guards', () => {
  it('blocks auto-fill when fixed price overrides no longer match the current quote', async () => {
    const apply = vi.fn();
    vi.stubGlobal(
      'fetch',
      vi.fn(async () =>
        Response.json(
          makePriceSourceResponse({
            quotes: {
              'gpt-5': makeQuote('gpt-5', [
                { meter: 'input', amount: '2.00' },
                { meter: 'text_output', amount: '8.00' },
              ]),
            },
            adjustments: {
              'gpt-5': {
                currency: 'USD',
                bps: null,
                fixed: [
                  {
                    tier: 'Standard',
                    meter: 'input',
                    unit: '1M tokens',
                    condition: 'legacy-tier',
                    amount: '1.50',
                  },
                ],
              },
            },
          }),
        ),
      ),
    );

    render(
      <PriceReference
        token="tok"
        providerId={providerId}
        model="gpt-5"
        modelAlias="openai/gpt-5"
        apply={apply}
      />,
    );

    await screen.findByText(/Fixed price overrides no longer match this quote/i);
    expect(screen.queryByRole('button', { name: 'Fill draft at this percentage' })).toBeNull();
    expect(apply).not.toHaveBeenCalled();
  });

  it('blocks auto-fill for quotes containing per-request fees or multimodal rates', async () => {
    const apply = vi.fn();
    vi.stubGlobal(
      'fetch',
      vi.fn(async () =>
        Response.json(
          makePriceSourceResponse({
            quotes: {
              'model-with-fee': makeQuote('model-with-fee', [
                { meter: 'input', amount: '1.00' },
                { meter: 'text_output', amount: '3.00' },
                { meter: 'requests', unit: 'request', amount: '0.01' },
              ]),
              'model-with-audio': makeQuote('model-with-audio', [
                { meter: 'input', amount: '1.00' },
                { meter: 'text_output', amount: '3.00' },
                { tier: 'Batch', meter: 'audio_input', amount: '10.00' },
              ]),
            },
          }),
        ),
      ),
    );

    const { rerender } = render(
      <PriceReference
        token="tok"
        providerId={providerId}
        model="model-with-fee"
        apply={apply}
      />,
    );
    await screen.findByText(/includes a per-request fee/i);
    expect(screen.queryByRole('button', { name: 'Fill draft at this percentage' })).toBeNull();

    rerender(
      <PriceReference
        token="tok"
        providerId={providerId}
        model="model-with-audio"
        apply={apply}
      />,
    );
    await screen.findByText(/Image, audio, video or conditional rates cannot be auto-filled/i);
    expect(screen.queryByRole('button', { name: 'Fill draft at this percentage' })).toBeNull();
    expect(apply).not.toHaveBeenCalled();
  });
});

describe('BatchCosts safety, failure attribution, and safe refresh', () => {
  it('excludes stale overrides, promotion breaches, request fees, and multimodal rows while showing safe changes', async () => {
    const safeRow = makeRow({
      id: 'offer-safe',
      alias: 'team/safe-text',
      upstream: 'safe-text',
      prompt: '1000000000',
      completion: '4000000000',
      active: false,
    });
    const staleOverrideRow = makeRow({
      id: 'offer-stale',
      alias: 'team/stale-fixed',
      upstream: 'stale-fixed',
      prompt: '1000000000',
      completion: '4000000000',
    });
    const promoBlockedRow = makeRow({
      id: 'offer-promo',
      alias: 'team/promo-model',
      upstream: 'promo-model',
      prompt: '1000000000',
      completion: '4000000000',
    });
    const requestFeeRow = makeRow({
      id: 'offer-fee',
      alias: 'team/fee-model',
      upstream: 'fee-model',
      prompt: '1000000000',
      completion: '4000000000',
      requestFee: '5000000',
    });
    const multimodalRow = makeRow({
      id: 'offer-mm',
      alias: 'team/video-model',
      upstream: 'video-model',
      prompt: '1000000000',
      completion: '4000000000',
    });

    const safeRetail = makeRetailRecord({
      priceId: 'price-safe',
      alias: 'team/safe-text',
      prompt: '5000000000',
      completion: '10000000000',
    });
    const promoRetail = makeRetailRecord({
      priceId: 'price-promo',
      alias: 'team/promo-model',
      prompt: '5000000000',
      completion: '10000000000',
    });

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith(`/providers/${providerId}/prices`)) {
          return Response.json(
            makePriceSourceResponse({
              quotes: {
                'safe-text': makeQuote('safe-text', [
                  { meter: 'input', amount: '2.00' },
                  { meter: 'text_output', amount: '6.00' },
                ]),
                'stale-fixed': makeQuote('stale-fixed', [
                  { meter: 'input', amount: '2.00' },
                  { meter: 'text_output', amount: '6.00' },
                ]),
                'promo-model': makeQuote('promo-model', [
                  { meter: 'input', amount: '2.00' },
                  { meter: 'text_output', amount: '6.00' },
                ]),
                'fee-model': makeQuote('fee-model', [
                  { meter: 'input', amount: '2.00' },
                  { meter: 'text_output', amount: '6.00' },
                ]),
                'video-model': makeQuote('video-model', [
                  { meter: 'input', amount: '2.00' },
                  { meter: 'text_output', amount: '6.00' },
                ]),
              },
              adjustments: {
                'stale-fixed': {
                  currency: 'USD',
                  bps: null,
                  fixed: [
                    {
                      tier: 'Standard',
                      meter: 'input',
                      unit: '1M tokens',
                      condition: 'expired-condition',
                      amount: '1.20',
                    },
                  ],
                },
              },
            }),
          );
        }
        if (url.includes('/admin/pricing/standard-prices?')) {
          return Response.json({ data: [safeRetail, promoRetail], next_after: null });
        }
        if (url.includes('/standard-prices/price-safe/promotions')) {
          return Response.json(emptyPromotionPage(safeRetail));
        }
        if (url.includes('/standard-prices/price-promo/promotions')) {
          return Response.json({
            ...emptyPromotionPage(promoRetail),
            data: [
              {
                revision: 'promo-1',
                version: '1',
                created_at: '2026-12-24T00:00:00Z',
                reason: 'Holiday discount',
                baseline_revision: promoRetail.revision,
                baseline_version: '1',
                baseline_published_at: promoRetail.published_at,
                original_schedule: promoRetail.schedule,
                schedule: {
                  kind: 'text',
                  prompt_rate: '1500000000',
                  completion_rate: '5000000000',
                  cached_prompt_rate: null,
                  cache_write_prompt_rate: null,
                  reasoning_completion_rate: null,
                  minimum_charge_nanos: '0',
                  request_fee_nanos: '0',
                  context_tiers: [],
                },
                scope: 'global',
                customer_organization_id: null,
                customer_name: null,
                customer_created_at: null,
                effective_from: '1798100000',
                effective_until: '1798300000',
                retirement_effective_until: null,
                eligibility_until: '1798300000',
                state: 'within_period',
              },
            ],
          } satisfies RetailPromotionPage);
        }
        throw new Error(`Unexpected fetch: ${url}`);
      }),
    );

    render(
      <BatchCosts
        token="tok"
        providerId={providerId}
        rows={[safeRow, staleOverrideRow, promoBlockedRow, requestFeeRow, multimodalRow]}
        close={vi.fn()}
        refresh={vi.fn()}
      />,
    );

    await screen.findByText(/1 of 5 rows have compatible changes/i);
    expect(screen.getByText(/team\/safe-text · safe-text · USD/)).toBeTruthy();
    expect(screen.getByText('Paused')).toBeTruthy();
    expect(screen.getByText('Higher cost')).toBeTruthy();
    expect(screen.queryByText(/team\/stale-fixed/)).toBeNull();
    expect(screen.queryByText(/team\/promo-model/)).toBeNull();
    expect(screen.queryByText(/team\/fee-model/)).toBeNull();
    expect(screen.queryByText(/team\/video-model/)).toBeNull();
    expect(screen.getByText(/1 stale fixed override/)).toBeTruthy();
    expect(screen.getByText(/1 above selling or promotion floor/)).toBeTruthy();
    expect(screen.getByText(/1 with per-request fee/)).toBeTruthy();
    expect(screen.getByText(/1 multimodal\/media/)).toBeTruthy();
  });

  it('fails closed when selling prices or promotions cannot be loaded', async () => {
    const row = makeRow({
      id: 'offer-1',
      alias: 'team/model-a',
      upstream: 'model-a',
      prompt: '1000000000',
      completion: '4000000000',
    });

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith(`/providers/${providerId}/prices`)) {
          return Response.json(
            makePriceSourceResponse({
              quotes: {
                'model-a': makeQuote('model-a', [
                  { meter: 'input', amount: '2.00' },
                  { meter: 'text_output', amount: '5.00' },
                ]),
              },
            }),
          );
        }
        if (url.includes('/admin/pricing/standard-prices?')) {
          return new Response(JSON.stringify({ error: { message: 'Service unavailable' } }), { status: 503 });
        }
        throw new Error(`Unexpected fetch: ${url}`);
      }),
    );

    render(
      <BatchCosts
        token="tok"
        providerId={providerId}
        rows={[row]}
        close={vi.fn()}
        refresh={vi.fn()}
      />,
    );

    await screen.findByRole('alert');
    expect(screen.getByRole('button', { name: 'Retry' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: /Confirm updates/i })).toBeNull();
  });

  it('distinguishes Saved, Unconfirmed, and Not run on sequential failure and safely refreshes remaining offers', async () => {
    const user = userEvent.setup();
    const refresh = vi.fn();
    const row1 = makeRow({
      id: 'offer-1',
      alias: 'alias-1',
      upstream: 'model-1',
      prompt: '1000000000',
      completion: '3000000000',
      revision: 'rev-1',
    });
    const row2 = makeRow({
      id: 'offer-2',
      alias: 'alias-2',
      upstream: 'model-2',
      prompt: '1000000000',
      completion: '3000000000',
      revision: 'rev-2',
    });
    const row3 = makeRow({
      id: 'offer-3',
      alias: 'alias-3',
      upstream: 'model-3',
      prompt: '1000000000',
      completion: '3000000000',
      revision: 'rev-3',
    });

    const postedAliases: string[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (url.endsWith(`/providers/${providerId}/prices`)) {
          return Response.json(
            makePriceSourceResponse({
              quotes: {
                'model-1': makeQuote('model-1', [
                  { meter: 'input', amount: '2.00' },
                  { meter: 'text_output', amount: '5.00' },
                ]),
                'model-2': makeQuote('model-2', [
                  { meter: 'input', amount: '2.00' },
                  { meter: 'text_output', amount: '5.00' },
                ]),
                'model-3': makeQuote('model-3', [
                  { meter: 'input', amount: '2.00' },
                  { meter: 'text_output', amount: '5.00' },
                ]),
              },
            }),
          );
        }
        if (url.includes('/admin/pricing/standard-prices?')) {
          return Response.json({ data: [], next_after: null });
        }
        if (url.includes(`/providers/${providerId}/offers?`)) {
          return Response.json({
            data: [
              // Offer 1 already updated on server; Offer 2 & 3 still at old rate with fresh revisions
              { ...row1.offer, prompt_rate: '2000000000', completion_rate: '5000000000', revision: 'rev-1b' },
              { ...row2.offer, revision: 'rev-2b' },
              { ...row3.offer, revision: 'rev-3' },
            ],
            next_after: null,
          });
        }
        if (url.endsWith(`/providers/${providerId}/offers`) && method === 'POST') {
          const body = JSON.parse(String(init?.body)) as { model_alias: string };
          postedAliases.push(body.model_alias);
          if (body.model_alias === 'alias-2') {
            return new Response(JSON.stringify({ error: { message: 'Upstream timeout' } }), { status: 503 });
          }
          return Response.json({ data: { revision: 'next-rev' } });
        }
        throw new Error(`Unexpected fetch: ${method} ${url}`);
      }),
    );

    render(
      <BatchCosts
        token="tok"
        providerId={providerId}
        rows={[row1, row2, row3]}
        close={vi.fn()}
        refresh={refresh}
      />,
    );

    await screen.findByText(/3 of 3 rows have compatible changes/i);
    await user.click(screen.getByLabelText('Select all changes'));
    await user.click(screen.getByRole('button', { name: 'Confirm updates (3)' }));

    await screen.findByText(/Stopped: 1 saved, 1 unconfirmed, 1 not run/i);
    expect(postedAliases).toEqual(['alias-1', 'alias-2']);
    expect(refresh).toHaveBeenCalledTimes(1);

    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Saved')).toBeTruthy();
    expect(within(dialog).getByText('Unconfirmed')).toBeTruthy();
    expect(within(dialog).getByText('Not run')).toBeTruthy();
    expect(within(dialog).getByText(/may have saved on the server/i)).toBeTruthy();

    // Safe refresh reloads server offers, drops already-saved alias-1, and clears selection
    await user.click(screen.getByRole('button', { name: 'Refresh & review remaining' }));
    await screen.findByText(/2 of 3 rows have compatible changes/i);
    expect(screen.queryByText(/alias-1/)).toBeNull();
    expect(screen.getByText(/alias-2/)).toBeTruthy();
    expect(screen.getByText(/alias-3/)).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Confirm updates (0)' }).hasAttribute('disabled')).toBe(true);
    expect(refresh).toHaveBeenCalledTimes(2);
  });

  it('keeps all offers Not run when price source revision changes before writes begin', async () => {
    const user = userEvent.setup();
    const row = makeRow({
      id: 'offer-1',
      alias: 'alias-1',
      upstream: 'model-1',
      prompt: '1000000000',
      completion: '3000000000',
    });
    let priceReads = 0;
    const offerPosts = vi.fn();

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (url.endsWith(`/providers/${providerId}/prices`)) {
          priceReads += 1;
          return Response.json(
            makePriceSourceResponse({
              revision: priceReads === 1 ? 3 : 4,
              quotes: {
                'model-1': makeQuote('model-1', [
                  { meter: 'input', amount: '2.00' },
                  { meter: 'text_output', amount: '5.00' },
                ]),
              },
            }),
          );
        }
        if (url.includes('/admin/pricing/standard-prices?')) {
          return Response.json({ data: [], next_after: null });
        }
        if (url.endsWith(`/providers/${providerId}/offers`) && method === 'POST') {
          offerPosts();
          return Response.json({ data: {} });
        }
        throw new Error(`Unexpected fetch: ${method} ${url}`);
      }),
    );

    render(
      <BatchCosts
        token="tok"
        providerId={providerId}
        rows={[row]}
        close={vi.fn()}
        refresh={vi.fn()}
      />,
    );

    await screen.findByText(/1 of 1 rows have compatible changes/i);
    await user.click(screen.getByRole('checkbox'));
    await user.click(screen.getByRole('button', { name: 'Confirm updates (1)' }));

    await screen.findByText(/No offers were modified/i);
    expect(offerPosts).not.toHaveBeenCalled();
    expect(screen.getByText('Not run')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Refresh preview' })).toBeTruthy();
  });
});

describe('PriceSource polling recovery and fixed-rate currency display', () => {
  it('retries automatically after a transient polling failure and recovers when the next poll succeeds', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let calls = 0;
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => {
        calls += 1;
        if (calls === 1) {
          return Response.json(makePriceSourceResponse({ status: 'running' }));
        }
        if (calls === 2) {
          return new Response(JSON.stringify({ error: { message: 'Temporary error' } }), { status: 503 });
        }
        return Response.json(
          makePriceSourceResponse({
            status: 'ready',
            quotes: {
              'gpt-5': makeQuote('gpt-5', [
                { meter: 'input', amount: '2.00' },
                { meter: 'text_output', amount: '8.00' },
              ]),
            },
          }),
        );
      }),
    );

    render(<PriceSource token="tok" providerId={providerId} />);
    await screen.findByRole('button', { name: 'Syncing…' });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(4000);
    });
    await screen.findByText(/Status check interrupted\. Retrying automatically/i);
    expect(screen.getByRole('button', { name: 'Check now' })).toBeTruthy();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(4000);
    });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Sync now' })).toBeTruthy();
    });
    expect(screen.queryByText(/Status check interrupted/i)).toBeNull();
  });

  it('pauses polling after repeated failures and lets the operator resume manually', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let calls = 0;
    let shouldFail = false;
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => {
        calls += 1;
        if (calls === 1) {
          shouldFail = true;
          return Response.json(makePriceSourceResponse({ status: 'running' }));
        }
        if (shouldFail) {
          return new Response(JSON.stringify({ error: { message: 'Gateway down' } }), { status: 503 });
        }
        return Response.json(makePriceSourceResponse({ status: 'ready' }));
      }),
    );

    render(<PriceSource token="tok" providerId={providerId} />);
    await screen.findByRole('button', { name: 'Syncing…' });

    // Exhaust initial poll failure + 3 automatic retries (4s + 4s + 8s + 15s)
    for (const step of [4000, 4000, 8000, 15000]) {
      await act(async () => {
        await vi.advanceTimersByTimeAsync(step);
      });
    }

    await screen.findByText(/Automatic status checks paused after repeated errors/i);
    const resume = screen.getByRole('button', { name: 'Resume checking' });
    shouldFail = false;
    fireEvent.click(resume);

    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Sync now' })).toBeTruthy();
    });
    expect(screen.queryByText(/Automatic status checks paused/i)).toBeNull();
  });

  it('shows source currency and omits trailing middots in the Adjust model estimate dialog', async () => {
    const user = userEvent.setup();
    vi.stubGlobal(
      'fetch',
      vi.fn(async () =>
        Response.json(
          makePriceSourceResponse({
            status: 'ready',
            quotes: {
              'glm-5': makeQuote(
                'glm-5',
                [
                  { meter: 'input', amount: '1.00', condition: '' },
                  { meter: 'text_output', amount: '4.00', condition: 'Peak' },
                ],
                { currency: 'CNY' },
              ),
            },
          }),
        ),
      ),
    );

    render(<PriceSource token="tok" providerId={providerId} />);
    await screen.findByText('glm-5');
    await user.click(screen.getByRole('button', { name: 'Adjust model estimate' }));

    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('CNY · 1M tokens')).toBeTruthy();
    expect(within(dialog).getByText('CNY · 1M tokens · Peak')).toBeTruthy();
    expect(dialog.textContent).not.toContain('1M tokens · \n');
  });
});
