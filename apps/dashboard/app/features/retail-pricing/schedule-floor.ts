import type { ContextPriceTier, RetailPriceRecord } from '@niu-io/sdk/admin';
import type { PricingHealth } from './pricing-health';
import { supplyStateOf } from './pricing-health';

export type ComparableTextSchedule = {
  prompt_rate: string;
  completion_rate: string;
  cached_prompt_rate?: string | null;
  cache_write_prompt_rate?: string | null;
  reasoning_completion_rate?: string | null;
  context_tiers?: ContextPriceTier[];
};

export type TextScheduleFloorResult = {
  prompt_rate: string;
  completion_rate: string;
  cached_prompt_rate: string | null;
  cache_write_prompt_rate: string | null;
  reasoning_completion_rate: string | null;
  context_tiers: ContextPriceTier[];
};

export type AlignedDimensionChange = {
  dimension: string;
  minimum_input_tokens: string;
  current: string;
  target: string;
};

type OptionalRateField = 'cached_prompt_rate' | 'cache_write_prompt_rate' | 'reasoning_completion_rate';
type RateField = 'prompt_rate' | 'completion_rate' | OptionalRateField;

const DIMENSIONS: Array<{
  field: RateField;
  fallback: 'prompt_rate' | 'completion_rate';
  label: string;
}> = [
  { field: 'prompt_rate', fallback: 'prompt_rate', label: 'Input' },
  { field: 'completion_rate', fallback: 'completion_rate', label: 'Output' },
  { field: 'cached_prompt_rate', fallback: 'prompt_rate', label: 'Cache read' },
  { field: 'cache_write_prompt_rate', fallback: 'prompt_rate', label: 'Cache write' },
  { field: 'reasoning_completion_rate', fallback: 'completion_rate', label: 'Reasoning output' },
];

const LABEL_TO_FIELD: Record<string, RateField> = {
  Input: 'prompt_rate',
  Output: 'completion_rate',
  'Cache read': 'cached_prompt_rate',
  'Cache write': 'cache_write_prompt_rate',
  'Reasoning output': 'reasoning_completion_rate',
};

function parseNonNegBigInt(raw: string | null | undefined): bigint | null {
  if (typeof raw !== 'string' || !/^\d+$/.test(raw)) return null;
  try {
    return BigInt(raw);
  } catch {
    return null;
  }
}

export function tierAtInput(schedule: ComparableTextSchedule, inputTokens: bigint): ComparableTextSchedule {
  let matched: ComparableTextSchedule = schedule;
  let bestThreshold = -1n;
  for (const tier of schedule.context_tiers ?? []) {
    const threshold = parseNonNegBigInt(tier.minimum_input_tokens);
    if (threshold !== null && threshold <= inputTokens && threshold >= bestThreshold) {
      bestThreshold = threshold;
      matched = tier;
    }
  }
  return matched;
}

export function effectiveDimensionRate(
  schedule: ComparableTextSchedule,
  field: RateField,
  fallback: 'prompt_rate' | 'completion_rate',
): bigint | null {
  const raw = schedule[field] != null ? schedule[field] : schedule[fallback];
  return parseNonNegBigInt(raw);
}

function collectBoundaries(...schedules: ComparableTextSchedule[]): bigint[] {
  const set = new Set<bigint>([0n]);
  for (const schedule of schedules) {
    for (const tier of schedule.context_tiers ?? []) {
      const parsed = parseNonNegBigInt(tier.minimum_input_tokens);
      if (parsed !== null && parsed > 0n) set.add(parsed);
    }
  }
  return [...set].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));
}

function maxBigInt(a: bigint, b: bigint): bigint {
  return a >= b ? a : b;
}

function optionalRateString(target: bigint, fallbackTarget: bigint, hadExplicit: boolean): string | null {
  if (target === fallbackTarget && !hadExplicit) return null;
  if (target === fallbackTarget) return null;
  return target.toString();
}

function floorBand(
  sellingAt: ComparableTextSchedule,
  purchaseAt: ComparableTextSchedule,
): {
  prompt_rate: string;
  completion_rate: string;
  cached_prompt_rate: string | null;
  cache_write_prompt_rate: string | null;
  reasoning_completion_rate: string | null;
} {
  const sellPrompt = effectiveDimensionRate(sellingAt, 'prompt_rate', 'prompt_rate') ?? 0n;
  const buyPrompt = effectiveDimensionRate(purchaseAt, 'prompt_rate', 'prompt_rate') ?? 0n;
  const targetPrompt = maxBigInt(sellPrompt, buyPrompt);

  const sellCompletion = effectiveDimensionRate(sellingAt, 'completion_rate', 'completion_rate') ?? 0n;
  const buyCompletion = effectiveDimensionRate(purchaseAt, 'completion_rate', 'completion_rate') ?? 0n;
  const targetCompletion = maxBigInt(sellCompletion, buyCompletion);

  const sellCached = effectiveDimensionRate(sellingAt, 'cached_prompt_rate', 'prompt_rate') ?? sellPrompt;
  const buyCached = effectiveDimensionRate(purchaseAt, 'cached_prompt_rate', 'prompt_rate') ?? buyPrompt;
  const targetCached = maxBigInt(sellCached, buyCached);

  const sellCacheWrite = effectiveDimensionRate(sellingAt, 'cache_write_prompt_rate', 'prompt_rate') ?? sellPrompt;
  const buyCacheWrite = effectiveDimensionRate(purchaseAt, 'cache_write_prompt_rate', 'prompt_rate') ?? buyPrompt;
  const targetCacheWrite = maxBigInt(sellCacheWrite, buyCacheWrite);

  const sellReasoning =
    effectiveDimensionRate(sellingAt, 'reasoning_completion_rate', 'completion_rate') ?? sellCompletion;
  const buyReasoning =
    effectiveDimensionRate(purchaseAt, 'reasoning_completion_rate', 'completion_rate') ?? buyCompletion;
  const targetReasoning = maxBigInt(sellReasoning, buyReasoning);

  return {
    prompt_rate: targetPrompt.toString(),
    completion_rate: targetCompletion.toString(),
    cached_prompt_rate: optionalRateString(targetCached, targetPrompt, sellingAt.cached_prompt_rate != null),
    cache_write_prompt_rate: optionalRateString(
      targetCacheWrite,
      targetPrompt,
      sellingAt.cache_write_prompt_rate != null,
    ),
    reasoning_completion_rate: optionalRateString(
      targetReasoning,
      targetCompletion,
      sellingAt.reasoning_completion_rate != null,
    ),
  };
}

/**
 * Floors every rate dimension (Input, Output, Cache read, Cache write, Reasoning output)
 * and every context-tier boundary of a selling text schedule so that its effective rate
 * is never below the corresponding effective purchase cost (`s >= c`), matching
 * `crates/storage/src/pricing_health.rs::compare`.
 */
export function floorSellingScheduleToPurchase(
  selling: ComparableTextSchedule,
  purchase: ComparableTextSchedule,
): TextScheduleFloorResult {
  const boundaries = collectBoundaries(selling, purchase);
  const base = floorBand(tierAtInput(selling, 0n), tierAtInput(purchase, 0n));
  const context_tiers: ContextPriceTier[] = [];
  for (const boundary of boundaries) {
    if (boundary <= 0n) continue;
    const band = floorBand(tierAtInput(selling, boundary), tierAtInput(purchase, boundary));
    context_tiers.push({
      minimum_input_tokens: boundary.toString(),
      ...band,
    });
  }
  return {
    ...base,
    context_tiers,
  };
}

/**
 * Builds an envelope schedule representing the highest active purchase cost across every
 * active Provider route reported in `pricing_health.checks`.
 */
export function maxPurchaseScheduleFromHealth(
  health: PricingHealth | undefined,
): ComparableTextSchedule | null {
  if (!health) return null;
  const supply = supplyStateOf(health);
  if (supply === 'inactive' || supply === 'unconfigured') return null;

  const byBoundary = new Map<bigint, Partial<Record<RateField, bigint>>>();
  for (const check of health.checks ?? []) {
    if (!check.rates?.length) continue;
    for (const rate of check.rates) {
      const field = LABEL_TO_FIELD[rate.dimension];
      const boundary = parseNonNegBigInt(rate.minimum_input_tokens);
      const purchase = parseNonNegBigInt(rate.purchase);
      if (!field || boundary === null || purchase === null) continue;
      let map = byBoundary.get(boundary);
      if (!map) {
        map = {};
        byBoundary.set(boundary, map);
      }
      const existing = map[field];
      if (existing === undefined || purchase > existing) {
        map[field] = purchase;
      }
    }
  }

  const baseRates = byBoundary.get(0n);
  if (!baseRates || baseRates.prompt_rate === undefined || baseRates.completion_rate === undefined) {
    return null;
  }

  const context_tiers: ContextPriceTier[] = [];
  const sortedBoundaries = [...byBoundary.keys()].filter(b => b > 0n).sort((a, b) => (a < b ? -1 : 1));
  for (const boundary of sortedBoundaries) {
    const rates = byBoundary.get(boundary);
    if (!rates || rates.prompt_rate === undefined || rates.completion_rate === undefined) continue;
    context_tiers.push({
      minimum_input_tokens: boundary.toString(),
      prompt_rate: rates.prompt_rate.toString(),
      completion_rate: rates.completion_rate.toString(),
      cached_prompt_rate: rates.cached_prompt_rate !== undefined ? rates.cached_prompt_rate.toString() : null,
      cache_write_prompt_rate:
        rates.cache_write_prompt_rate !== undefined ? rates.cache_write_prompt_rate.toString() : null,
      reasoning_completion_rate:
        rates.reasoning_completion_rate !== undefined ? rates.reasoning_completion_rate.toString() : null,
    });
  }

  return {
    prompt_rate: baseRates.prompt_rate.toString(),
    completion_rate: baseRates.completion_rate.toString(),
    cached_prompt_rate: baseRates.cached_prompt_rate !== undefined ? baseRates.cached_prompt_rate.toString() : null,
    cache_write_prompt_rate:
      baseRates.cache_write_prompt_rate !== undefined ? baseRates.cache_write_prompt_rate.toString() : null,
    reasoning_completion_rate:
      baseRates.reasoning_completion_rate !== undefined ? baseRates.reasoning_completion_rate.toString() : null,
    context_tiers,
  };
}

/**
 * Checks whether a text standard price record is below active purchase cost and computes
 * the exact minimum aligned schedule that clears every `below_cost` check across all active Providers.
 */
export function buildAlignedTextScheduleFromHealth(
  record: RetailPriceRecord & { pricing_health?: PricingHealth },
): {
  aligned: TextScheduleFloorResult;
  changes: AlignedDimensionChange[];
} | null {
  if (record.schedule.kind !== 'text') return null;
  const supply = supplyStateOf(record.pricing_health);
  if (supply === 'inactive' || supply === 'unconfigured') return null;
  const hasBelowCost = record.pricing_health?.checks.some(check => check.status === 'below_cost');
  if (!hasBelowCost) return null;

  const maxPurchase = maxPurchaseScheduleFromHealth(record.pricing_health);
  if (!maxPurchase) return null;

  const aligned = floorSellingScheduleToPurchase(record.schedule, maxPurchase);
  const boundaries = collectBoundaries(record.schedule, maxPurchase, aligned);
  const changes: AlignedDimensionChange[] = [];

  for (const boundary of boundaries) {
    const beforeAt = tierAtInput(record.schedule, boundary);
    const afterAt = tierAtInput(aligned, boundary);
    for (const dim of DIMENSIONS) {
      const before = effectiveDimensionRate(beforeAt, dim.field, dim.fallback);
      const after = effectiveDimensionRate(afterAt, dim.field, dim.fallback);
      if (before !== null && after !== null && after > before) {
        changes.push({
          dimension: dim.label,
          minimum_input_tokens: boundary.toString(),
          current: before.toString(),
          target: after.toString(),
        });
      }
    }
  }

  if (changes.length === 0) return null;
  return { aligned, changes };
}

/**
 * Lists every dimension on `draft` that falls below the corresponding effective rate in `purchase`.
 */
export function findBelowCostDimensions(
  draft: ComparableTextSchedule,
  purchase: ComparableTextSchedule,
): AlignedDimensionChange[] {
  const boundaries = collectBoundaries(draft, purchase);
  const issues: AlignedDimensionChange[] = [];
  for (const boundary of boundaries) {
    const sellAt = tierAtInput(draft, boundary);
    const buyAt = tierAtInput(purchase, boundary);
    for (const dim of DIMENSIONS) {
      const sell = effectiveDimensionRate(sellAt, dim.field, dim.fallback);
      const buy = effectiveDimensionRate(buyAt, dim.field, dim.fallback);
      if (sell !== null && buy !== null && sell < buy) {
        issues.push({
          dimension: dim.label,
          minimum_input_tokens: boundary.toString(),
          current: sell.toString(),
          target: buy.toString(),
        });
      }
    }
  }
  return issues;
}
