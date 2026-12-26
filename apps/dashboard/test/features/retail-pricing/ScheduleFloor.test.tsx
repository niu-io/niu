import { describe, expect, it } from 'vitest';
import { extractUpstreamStandardPrices } from '@/features/provider-business/upstream-pricing';
import {
  buildStandardAndPurchaseSchedules,
  isRetailBelowPurchaseSchedule,
  shouldAutoSyncCustomerPrice,
} from '@/features/provider-business/provider-model-actions';
import {
  buildAlignedTextScheduleFromHealth,
  findBelowCostDimensions,
  floorSellingScheduleToPurchase,
} from '@/features/retail-pricing/schedule-floor';
import type { RetailPriceRecord } from '@niu-io/sdk/admin';
import type { PricingHealth } from '@/features/retail-pricing/pricing-health';
import type { ResolvedModelRow } from '@/features/provider-business/provider-model-actions';

describe('default pricing never falls below purchase cost', () => {
  it('picks conservative maximum rates when upstream adapters expose conditional off-peak/peak entries', () => {
    const map = extractUpstreamStandardPrices({
      data: {
        prices: [
          {
            model: 'deepseek-chat',
            rates: [
              { condition: 'off_peak', meter: 'input_tokens', amount: '1.00', currency: 'CNY', per_units: 1_000_000 },
              { condition: 'peak', meter: 'input_tokens', amount: '2.00', currency: 'CNY', per_units: 1_000_000 },
              { condition: 'off_peak', meter: 'output_tokens', amount: '4.00', currency: 'CNY', per_units: 1_000_000 },
              { condition: 'peak', meter: 'output_tokens', amount: '8.00', currency: 'CNY', per_units: 1_000_000 },
            ],
          },
        ],
      },
    });
    const entry = map.get('deepseek-chat');
    expect(entry?.inputPer1MNanos).toBe('2000000000');
    expect(entry?.outputPer1MNanos).toBe('8000000000');
  });

  it('floors selling schedule across all 5 dimensions including null-fallback cache read & cache write', () => {
    // Purchase offer has null cached_prompt_rate (so purchase Cache read = prompt_rate = 2_000_000_000)
    // and explicit cache_write_prompt_rate = 2_500_000_000 (> prompt_rate).
    // Candidate selling has lower cached_prompt_rate = 200_000_000 and null cache_write_prompt_rate.
    const floored = floorSellingScheduleToPurchase(
      {
        prompt_rate: '2000000000',
        completion_rate: '8000000000',
        cached_prompt_rate: '200000000',
        cache_write_prompt_rate: null,
        reasoning_completion_rate: null,
        context_tiers: [],
      },
      {
        prompt_rate: '2000000000',
        completion_rate: '8000000000',
        cached_prompt_rate: null,
        cache_write_prompt_rate: '2500000000',
        reasoning_completion_rate: '10000000000',
        context_tiers: [],
      },
    );
    expect(floored.prompt_rate).toBe('2000000000');
    // Cached read raised to match prompt_rate (null fallback = 2_000_000_000)
    expect(floored.cached_prompt_rate).toBeNull();
    // Cache write explicitly raised above prompt_rate to 2_500_000_000
    expect(floored.cache_write_prompt_rate).toBe('2500000000');
    // Reasoning output explicitly raised above completion_rate to 10_000_000_000
    expect(floored.reasoning_completion_rate).toBe('10000000000');
    expect(
      findBelowCostDimensions(floored, {
        prompt_rate: '2000000000',
        completion_rate: '8000000000',
        cached_prompt_rate: null,
        cache_write_prompt_rate: '2500000000',
        reasoning_completion_rate: '10000000000',
        context_tiers: [],
      }),
    ).toEqual([]);
  });

  it('floors standard schedule even when discountPercent > 100 and triggers auto-sync repair', () => {
    const info = {
      alias: 'qiniu/deepseek-v3',
      routes: [],
      primary: undefined,
      offer: null,
      retail: {
        price_id: 'price-1',
        model_alias: 'qiniu/deepseek-v3',
        currency: 'CNY',
        version: '1',
        revision: '1',
        published_at: '2026-12-01T00:00:00Z',
        schedule: {
          kind: 'text',
          prompt_rate: '2000000000',
          completion_rate: '8000000000',
          cached_prompt_rate: null,
          cache_write_prompt_rate: null,
          reasoning_completion_rate: null,
          request_fee_nanos: '0',
          minimum_charge_nanos: '0',
          context_tiers: [],
        },
      } as RetailPriceRecord,
      upstream: null,
      stdInputNanos: '2000000000',
      stdOutputNanos: '8000000000',
      stdCachedNanos: null,
      stdCacheWriteNanos: null,
      stdReasoningOutputNanos: null,
      stdContextTiers: [],
      discountPercent: 110,
      isActive: true,
      offerActiveButMissingRetail: false,
    } as ResolvedModelRow;

    const pricing = {
      standardInputNanos: '2000000000',
      standardOutputNanos: '8000000000',
      standardCachedInputNanos: null,
      discountPercent: 110,
      purchaseInputNanos: '2200000000',
      purchaseOutputNanos: '8800000000',
      purchaseCachedInputNanos: null,
    };
    const { standard, purchase } = buildStandardAndPurchaseSchedules(info, pricing);
    expect(standard.prompt_rate).toBe('2200000000');
    expect(standard.completion_rate).toBe('8800000000');
    expect(findBelowCostDimensions(standard, purchase)).toEqual([]);
    expect(shouldAutoSyncCustomerPrice(info, pricing, 'CNY')).toBe(true);

    // 0 selling against 1 nano purchase cost is detected as below cost (matches backend s < c).
    const baseRetail = info.retail;
    expect(baseRetail).not.toBeNull();
    if (baseRetail?.schedule.kind !== 'text') return;
    const zeroRetail: RetailPriceRecord = {
      ...baseRetail,
      schedule: { ...baseRetail.schedule, prompt_rate: '0', completion_rate: '10' },
    };
    expect(
      isRetailBelowPurchaseSchedule(zeroRetail, { prompt_rate: '1', completion_rate: '10' }, 'CNY'),
    ).toBe(true);
  });

  it('builds a clean alignment plan from pricing_health across multiple active Providers', () => {
    const record: RetailPriceRecord & { pricing_health?: PricingHealth } = {
      price_id: 'price-2',
      model_alias: 'qiniu/qwen3-max',
      currency: 'CNY',
      version: '2',
      revision: '2',
      published_at: '2026-12-01T00:00:00Z',
      schedule: {
        kind: 'text',
        prompt_rate: '2000000000',
        completion_rate: '8000000000',
        cached_prompt_rate: '200000000',
        cache_write_prompt_rate: null,
        reasoning_completion_rate: null,
        request_fee_nanos: '0',
        minimum_charge_nanos: '0',
        context_tiers: [],
      },
      pricing_health: {
        advisory: true,
        supply_status: 'active',
        active_supply_routes: 2,
        active_providers: ['Qiniu', 'Backup'],
        checks: [
          {
            provider: 'Qiniu',
            route: 'route-1',
            status: 'below_cost',
            message: 'below cost',
            dimensions: [{ dimension: 'Cache read', minimum_input_tokens: '0' }],
            rates: [
              { dimension: 'Input', minimum_input_tokens: '0', selling: '2000000000', purchase: '2000000000' },
              { dimension: 'Output', minimum_input_tokens: '0', selling: '8000000000', purchase: '8000000000' },
              { dimension: 'Cache read', minimum_input_tokens: '0', selling: '200000000', purchase: '2000000000' },
              { dimension: 'Cache write', minimum_input_tokens: '0', selling: '2000000000', purchase: '2000000000' },
              { dimension: 'Reasoning output', minimum_input_tokens: '0', selling: '8000000000', purchase: '8000000000' },
            ],
          },
          {
            provider: 'Backup',
            route: 'route-2',
            status: 'below_cost',
            message: 'below cost',
            dimensions: [{ dimension: 'Input', minimum_input_tokens: '0' }],
            rates: [
              { dimension: 'Input', minimum_input_tokens: '0', selling: '2000000000', purchase: '2500000000' },
              { dimension: 'Output', minimum_input_tokens: '0', selling: '8000000000', purchase: '8000000000' },
              { dimension: 'Cache read', minimum_input_tokens: '0', selling: '200000000', purchase: '2500000000' },
              { dimension: 'Cache write', minimum_input_tokens: '0', selling: '2000000000', purchase: '2500000000' },
              { dimension: 'Reasoning output', minimum_input_tokens: '0', selling: '8000000000', purchase: '8000000000' },
            ],
          },
        ],
      },
    };

    const plan = buildAlignedTextScheduleFromHealth(record);
    expect(plan).not.toBeNull();
    expect(plan?.aligned.prompt_rate).toBe('2500000000');
    expect(plan?.aligned.cached_prompt_rate).toBeNull();
    expect(plan?.changes.some(c => c.dimension === 'Input' && c.target === '2500000000')).toBe(true);
    expect(plan?.changes.some(c => c.dimension === 'Cache read' && c.target === '2500000000')).toBe(true);
  });
});
