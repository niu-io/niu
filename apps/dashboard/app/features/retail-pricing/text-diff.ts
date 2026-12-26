import type { KeyboardEvent } from 'react';
import type { RetailSchedule } from '@niu-io/sdk/admin';
import type { TextSchedule } from './text-terms';

export type MediaSchedule = Extract<RetailSchedule, { kind: 'media' }>;

export type TextScheduleDiffEntry = {
  id: string;
  label: string;
  bandLabel: string | null;
  before: string | null;
  after: string | null;
};

/**
 * Prevent accidental publication when pressing Enter inside text/number/date inputs.
 * Publication requires explicit activation of the submit button.
 */
export function blockInputEnterSubmit(event: KeyboardEvent<HTMLFormElement>) {
  if (event.key !== 'Enter') return;
  const target = event.target as HTMLElement | null;
  if (!target) return;
  const tag = target.tagName.toUpperCase();
  if (tag === 'INPUT') {
    const inputType = (target as HTMLInputElement).type.toLowerCase();
    if (inputType !== 'submit' && inputType !== 'button') {
      event.preventDefault();
    }
  }
}

function normalizeNanos(value: string | null | undefined): string | null {
  if (value == null) return null;
  const trimmed = String(value).trim();
  if (!trimmed || !/^\d+$/.test(trimmed)) return trimmed || null;
  return BigInt(trimmed).toString();
}

export function areTextSchedulesEquivalent(a: TextSchedule, b: TextSchedule): boolean {
  if (
    normalizeNanos(a.prompt_rate) !== normalizeNanos(b.prompt_rate) ||
    normalizeNanos(a.completion_rate) !== normalizeNanos(b.completion_rate) ||
    normalizeNanos(a.cached_prompt_rate) !== normalizeNanos(b.cached_prompt_rate) ||
    normalizeNanos(a.cache_write_prompt_rate) !== normalizeNanos(b.cache_write_prompt_rate) ||
    normalizeNanos(a.reasoning_completion_rate) !== normalizeNanos(b.reasoning_completion_rate) ||
    normalizeNanos(a.request_fee_nanos) !== normalizeNanos(b.request_fee_nanos) ||
    normalizeNanos(a.minimum_charge_nanos) !== normalizeNanos(b.minimum_charge_nanos)
  ) {
    return false;
  }
  const aTiers = a.context_tiers ?? [];
  const bTiers = b.context_tiers ?? [];
  if (aTiers.length !== bTiers.length) return false;
  for (let i = 0; i < aTiers.length; i += 1) {
    const ta = aTiers[i];
    const tb = bTiers[i];
    if (
      normalizeNanos(String(ta.minimum_input_tokens)) !== normalizeNanos(String(tb.minimum_input_tokens)) ||
      normalizeNanos(ta.prompt_rate) !== normalizeNanos(tb.prompt_rate) ||
      normalizeNanos(ta.completion_rate) !== normalizeNanos(tb.completion_rate) ||
      normalizeNanos(ta.cached_prompt_rate) !== normalizeNanos(tb.cached_prompt_rate) ||
      normalizeNanos(ta.cache_write_prompt_rate) !== normalizeNanos(tb.cache_write_prompt_rate) ||
      normalizeNanos(ta.reasoning_completion_rate) !== normalizeNanos(tb.reasoning_completion_rate)
    ) {
      return false;
    }
  }
  return true;
}

export function areMediaSchedulesEquivalent(a: MediaSchedule, b: MediaSchedule): boolean {
  return (
    a.dimensions.model === b.dimensions.model &&
    a.dimensions.channel === b.dimensions.channel &&
    a.dimensions.resolution === b.dimensions.resolution &&
    a.dimensions.reference_video === b.dimensions.reference_video &&
    a.meter === b.meter &&
    a.decimal_places === b.decimal_places &&
    normalizeNanos(a.amount_units) === normalizeNanos(b.amount_units) &&
    a.per_quantity.numerator === b.per_quantity.numerator &&
    a.per_quantity.denominator === b.per_quantity.denominator &&
    a.minimum_quantity.numerator === b.minimum_quantity.numerator &&
    a.minimum_quantity.denominator === b.minimum_quantity.denominator &&
    a.rounding === b.rounding
  );
}

const RATE_FIELDS: Array<{ field: keyof Pick<TextSchedule, 'prompt_rate' | 'completion_rate' | 'cached_prompt_rate' | 'cache_write_prompt_rate' | 'reasoning_completion_rate'>; label: string }> = [
  { field: 'prompt_rate', label: 'Input / 1M tokens' },
  { field: 'completion_rate', label: 'Output / 1M tokens' },
  { field: 'cached_prompt_rate', label: 'Cache read / 1M tokens' },
  { field: 'cache_write_prompt_rate', label: 'Cache write / 1M tokens' },
  { field: 'reasoning_completion_rate', label: 'Reasoning / 1M tokens' },
];

export function diffTextSchedules(
  before: TextSchedule | undefined,
  after: TextSchedule,
): TextScheduleDiffEntry[] {
  const changes: TextScheduleDiffEntry[] = [];
  for (const { field, label } of RATE_FIELDS) {
    const prev = before ? normalizeNanos(before[field]) : null;
    const next = normalizeNanos(after[field]);
    if (!before ? next !== null : prev !== next) {
      changes.push({ id: `base:${field}`, label, bandLabel: null, before: prev, after: next });
    }
  }
  const prevFee = before ? normalizeNanos(before.request_fee_nanos) : '0';
  const nextFee = normalizeNanos(after.request_fee_nanos) ?? '0';
  if ((!before && nextFee !== '0') || (before && prevFee !== nextFee)) {
    changes.push({ id: 'base:request_fee', label: 'Request fee', bandLabel: null, before: before ? prevFee : null, after: nextFee });
  }
  const prevMin = before ? normalizeNanos(before.minimum_charge_nanos) : '0';
  const nextMin = normalizeNanos(after.minimum_charge_nanos) ?? '0';
  if ((!before && nextMin !== '0') || (before && prevMin !== nextMin)) {
    changes.push({ id: 'base:minimum_charge', label: 'Minimum charge', bandLabel: null, before: before ? prevMin : null, after: nextMin });
  }

  const prevTiers = new Map<string, TextSchedule['context_tiers'][number]>();
  for (const tier of before?.context_tiers ?? []) {
    prevTiers.set(normalizeNanos(String(tier.minimum_input_tokens)) ?? String(tier.minimum_input_tokens), tier);
  }
  const nextTiers = new Map<string, TextSchedule['context_tiers'][number]>();
  for (const tier of after.context_tiers ?? []) {
    nextTiers.set(normalizeNanos(String(tier.minimum_input_tokens)) ?? String(tier.minimum_input_tokens), tier);
  }
  const thresholds = [...new Set([...prevTiers.keys(), ...nextTiers.keys()])].sort((a, b) => {
    const diff = BigInt(a) - BigInt(b);
    return diff < 0n ? -1 : diff > 0n ? 1 : 0;
  });

  for (const threshold of thresholds) {
    const prev = prevTiers.get(threshold);
    const next = nextTiers.get(threshold);
    const bandLabel = `≥ ${BigInt(threshold).toLocaleString()}`;
    for (const { field, label } of RATE_FIELDS) {
      const pVal = prev ? normalizeNanos(prev[field]) : null;
      const nVal = next ? normalizeNanos(next[field]) : null;
      if (pVal !== nVal) {
        changes.push({ id: `tier:${threshold}:${field}`, label, bandLabel, before: pVal, after: nVal });
      }
    }
  }
  return changes;
}
