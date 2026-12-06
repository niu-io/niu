import type { ContextPriceTier, RetailPriceRecord } from '@niu-io/sdk/admin';
import { supplyStateOf, type PricingHealth } from './pricing-health';

export type RetailPriceRowWithHealth = RetailPriceRecord & { pricing_health?: PricingHealth };

export type ParsedExchangeRate = {
  numerator: bigint;
  denominator: bigint;
  normalized: string;
};

/**
 * Parse a positive decimal exchange rate (up to 6 fractional digits) into an
 * exact BigInt rational so BigInt nanos conversions never lose precision.
 */
export function parseExchangeRate(raw: string): ParsedExchangeRate | null {
  const trimmed = raw.trim();
  if (!/^\d+(?:\.\d{1,6})?$/.test(trimmed)) return null;
  const [wholePart, fracPart = ''] = trimmed.split('.');
  const denominator = 10n ** BigInt(fracPart.length);
  const numerator = BigInt(wholePart) * denominator + (fracPart ? BigInt(fracPart) : 0n);
  if (numerator <= 0n) return null;
  if (numerator > 100_000n * denominator) return null;
  const normalized = fracPart
    ? `${BigInt(wholePart).toString()}.${fracPart.replace(/0+$/, '')}`.replace(/\.$/, '')
    : BigInt(wholePart).toString();
  return { numerator, denominator, normalized };
}

export function scaleNanos(
  raw: string | null | undefined,
  rate: ParsedExchangeRate,
): string | null {
  if (raw == null) return null;
  if (!/^\d+$/.test(raw)) return null;
  const value = BigInt(raw);
  if (value === 0n) return '0';
  const scaled = (value * rate.numerator + rate.denominator / 2n) / rate.denominator;
  return scaled.toString();
}

export type ConvertedTextSchedulePayload = {
  kind: 'text';
  prompt_rate: string;
  completion_rate: string;
  cached_prompt_rate: string | null;
  cache_write_prompt_rate: string | null;
  reasoning_completion_rate: string | null;
  request_fee_nanos: string;
  minimum_charge_nanos: string;
  context_tiers: ContextPriceTier[];
};

export function scaleTextScheduleByRate(
  row: RetailPriceRecord,
  rate: ParsedExchangeRate,
): ConvertedTextSchedulePayload | null {
  if (row.schedule.kind !== 'text') return null;
  const schedule = row.schedule;
  const prompt_rate = scaleNanos(schedule.prompt_rate, rate);
  const completion_rate = scaleNanos(schedule.completion_rate, rate);
  if (prompt_rate === null || completion_rate === null) return null;

  const context_tiers: ContextPriceTier[] = (schedule.context_tiers ?? []).map(tier => ({
    minimum_input_tokens: tier.minimum_input_tokens,
    prompt_rate: scaleNanos(tier.prompt_rate, rate) ?? tier.prompt_rate,
    completion_rate: scaleNanos(tier.completion_rate, rate) ?? tier.completion_rate,
    cached_prompt_rate: scaleNanos(tier.cached_prompt_rate, rate),
    cache_write_prompt_rate: scaleNanos(tier.cache_write_prompt_rate, rate),
    reasoning_completion_rate: scaleNanos(tier.reasoning_completion_rate, rate),
  }));

  return {
    kind: 'text',
    prompt_rate,
    completion_rate,
    cached_prompt_rate: scaleNanos(schedule.cached_prompt_rate, rate),
    cache_write_prompt_rate: scaleNanos(schedule.cache_write_prompt_rate, rate),
    reasoning_completion_rate: scaleNanos(schedule.reasoning_completion_rate, rate),
    request_fee_nanos: scaleNanos(schedule.request_fee_nanos ?? '0', rate) ?? '0',
    minimum_charge_nanos: scaleNanos(schedule.minimum_charge_nanos ?? '0', rate) ?? '0',
    context_tiers,
  };
}

export function defaultSuggestedExchangeRate(fromCurrency: string, toCurrency: string): string {
  const from = fromCurrency.toUpperCase();
  const to = toCurrency.toUpperCase();
  if (from === 'USD' && to === 'CNY') return '7.0';
  if (from === 'CNY' && to === 'USD') return '0.14';
  return '';
}

/**
 * Find text standard prices whose currency differs from the configured platform
 * billing currency AND which do not already have a standard price in the
 * platform currency (excluding unconfigured models with no supply route).
 */
export function findCurrencyMismatchTextRows(
  rows: RetailPriceRowWithHealth[],
  platformCurrency: string | null | undefined,
): RetailPriceRowWithHealth[] {
  if (!platformCurrency) return [];
  const covered = new Set(
    rows
      .filter(row => row.schedule.kind === 'text' && row.currency === platformCurrency)
      .map(row => row.model_alias),
  );
  return rows.filter(row => {
    if (row.schedule.kind !== 'text') return false;
    if (row.currency === platformCurrency) return false;
    if (covered.has(row.model_alias)) return false;
    return supplyStateOf(row.pricing_health) !== 'unconfigured';
  });
}
