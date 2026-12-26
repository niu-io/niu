import { describe, expect, it } from 'vitest';
import {
  defaultSuggestedExchangeRate,
  findCurrencyMismatchTextRows,
  parseExchangeRate,
  scaleNanos,
  scaleTextScheduleByRate,
  type RetailPriceRowWithHealth,
} from '@/features/retail-pricing/currency-conversion';

describe('retail pricing FX currency conversion helpers', () => {
  it('parses valid positive decimal exchange rates cleanly and rejects invalid inputs', () => {
    expect(parseExchangeRate('7')).toEqual({ numerator: 7n, denominator: 1n, normalized: '7' });
    expect(parseExchangeRate('7.25')).toEqual({ numerator: 725n, denominator: 100n, normalized: '7.25' });
    expect(parseExchangeRate('7.000')).toEqual({ numerator: 7000n, denominator: 1000n, normalized: '7' });
    expect(parseExchangeRate('0')).toBeNull();
    expect(parseExchangeRate('-7')).toBeNull();
    expect(parseExchangeRate('abc')).toBeNull();
    expect(parseExchangeRate('7.1234567')).toBeNull();
  });

  it('scales BigInt nanos half-up across every text schedule dimension and context tier', () => {
    const rate = parseExchangeRate('7.0');
    if (!rate) throw new Error('expected valid exchange rate');
    expect(scaleNanos('150000000', rate)).toBe('1050000000');
    expect(scaleNanos('0', rate)).toBe('0');
    expect(scaleNanos(null, rate)).toBeNull();

    const row: RetailPriceRowWithHealth = {
      price_id: 'price-1',
      model_alias: 'openrouter/deepseek-v3',
      currency: 'USD',
      version: '1',
      published_at: '2026-12-01T00:00:00Z',
      schedule: {
        kind: 'text',
        prompt_rate: '250000000',
        completion_rate: '1000000000',
        cached_prompt_rate: '50000000',
        cache_write_prompt_rate: null,
        reasoning_completion_rate: '1500000000',
        request_fee_nanos: '0',
        minimum_charge_nanos: '1000',
        context_tiers: [
          {
            minimum_input_tokens: '128000',
            prompt_rate: '500000000',
            completion_rate: '2000000000',
            cached_prompt_rate: '100000000',
            cache_write_prompt_rate: null,
            reasoning_completion_rate: null,
          },
        ],
      },
    };

    const converted = scaleTextScheduleByRate(row, rate);
    expect(converted).toEqual({
      kind: 'text',
      prompt_rate: '1750000000',
      completion_rate: '7000000000',
      cached_prompt_rate: '350000000',
      cache_write_prompt_rate: null,
      reasoning_completion_rate: '10500000000',
      request_fee_nanos: '0',
      minimum_charge_nanos: '7000',
      context_tiers: [
        {
          minimum_input_tokens: '128000',
          prompt_rate: '3500000000',
          completion_rate: '14000000000',
          cached_prompt_rate: '700000000',
          cache_write_prompt_rate: null,
          reasoning_completion_rate: null,
        },
      ],
    });
  });

  it('detects only text models missing a platform-currency price while ignoring covered or unconfigured rows', () => {
    const baseSchedule = {
      kind: 'text' as const,
      prompt_rate: '100',
      completion_rate: '200',
      request_fee_nanos: '0',
      minimum_charge_nanos: '0',
    };
    const rows: RetailPriceRowWithHealth[] = [
      {
        price_id: 'p-covered-usd',
        model_alias: 'covered/model',
        currency: 'USD',
        version: '1',
        published_at: '2026-12-01T00:00:00Z',
        schedule: baseSchedule,
        pricing_health: { supply_status: 'active', active_providers: ['OpenRouter'], checks: [] },
      },
      {
        price_id: 'p-covered-cny',
        model_alias: 'covered/model',
        currency: 'CNY',
        version: '1',
        published_at: '2026-12-01T00:00:00Z',
        schedule: baseSchedule,
        pricing_health: { supply_status: 'active', active_providers: ['OpenRouter'], checks: [] },
      },
      {
        price_id: 'p-missing-cny',
        model_alias: 'missing/model',
        currency: 'USD',
        version: '1',
        published_at: '2026-12-01T00:00:00Z',
        schedule: baseSchedule,
        pricing_health: { supply_status: 'active', active_providers: ['OpenRouter'], checks: [] },
      },
      {
        price_id: 'p-unconfigured',
        model_alias: 'unconfigured/model',
        currency: 'USD',
        version: '1',
        published_at: '2026-12-01T00:00:00Z',
        schedule: baseSchedule,
        pricing_health: { supply_status: 'unconfigured', active_providers: [], checks: [] },
      },
    ];

    const mismatched = findCurrencyMismatchTextRows(rows, 'CNY');
    expect(mismatched.map(r => r.model_alias)).toEqual(['missing/model']);
    // Never default to an unattributed hardcoded exchange rate (niu-b5il.187).
    expect(defaultSuggestedExchangeRate('USD', 'CNY')).toBe('');
    expect(defaultSuggestedExchangeRate('CNY', 'USD')).toBe('');
    expect(defaultSuggestedExchangeRate('EUR', 'JPY')).toBe('');
  });
});
