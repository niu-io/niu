import type { CustomerPricing, CustomerUnitPricing, Model } from '@/shell/dashboard-context';
import { formatExactUnitAtoms, money } from '@/lib/money';

type CanonicalTariffShape = {
  id: string;
  billing_source: string | null;
  currency_pricing: {
    currency: string;
    prompt_rate: string;
    completion_rate: string;
    cached_prompt_rate: string | null;
    cache_write_prompt_rate: string | null;
    reasoning_completion_rate: string | null;
    request_fee_nanos: string;
    minimum_charge_nanos: string;
    context_tiers: Array<{
      minimum_input_tokens: string;
      prompt_rate: string;
      completion_rate: string;
      cached_prompt_rate: string | null;
      cache_write_prompt_rate: string | null;
      reasoning_completion_rate: string | null;
    }>;
  } | null;
  unit_pricing: {
    unit_name: string;
    display_precision: number;
    prompt_rate: string;
    completion_rate: string;
    cached_prompt_rate: string | null;
    cache_write_prompt_rate: string | null;
    reasoning_completion_rate: string | null;
    request_fee_nanos: string;
    minimum_charge_nanos: string;
    context_tiers: Array<{
      minimum_input_tokens: string;
      prompt_rate: string;
      completion_rate: string;
      cached_prompt_rate: string | null;
      cache_write_prompt_rate: string | null;
      reasoning_completion_rate: string | null;
    }>;
  } | null;
};

function norm(value: string | number | null | undefined): string | null {
  if (value == null) return null;
  const s = String(value).trim();
  if (!s) return null;
  return /^\d+$/.test(s) ? BigInt(s).toString() : s;
}

function normalizeTiers(
  tiers: CustomerPricing['context_tiers'] | CustomerUnitPricing['context_tiers'] | undefined,
) {
  return (tiers ?? [])
    .map(tier => ({
      minimum_input_tokens: norm(tier.minimum_input_tokens) ?? '0',
      prompt_rate: norm(tier.prompt_rate) ?? '0',
      completion_rate: norm(tier.completion_rate) ?? '0',
      cached_prompt_rate: norm(tier.cached_prompt_rate),
      cache_write_prompt_rate: norm(tier.cache_write_prompt_rate),
      reasoning_completion_rate: norm(tier.reasoning_completion_rate),
    }))
    .sort((a, b) => {
      const diff = BigInt(a.minimum_input_tokens) - BigInt(b.minimum_input_tokens);
      return diff < 0n ? -1 : diff > 0n ? 1 : 0;
    });
}

/**
 * Deterministic customer tariff signature that explicitly strips transient query
 * timestamps such as `selected_at`. Identical effective commercial terms across
 * refreshes always produce the exact same signature.
 */
export function canonicalCustomerTariffSignature(
  model: Pick<Model, 'id' | 'billing_source' | 'customer_pricing' | 'customer_unit_pricing'> | null | undefined,
): string {
  if (!model) return '';
  const cp = model.customer_pricing;
  const up = model.customer_unit_pricing;
  const shape: CanonicalTariffShape = {
    id: model.id,
    billing_source: model.billing_source ?? null,
    currency_pricing: cp
      ? {
          currency: cp.currency,
          prompt_rate: norm(cp.prompt_rate) ?? '0',
          completion_rate: norm(cp.completion_rate) ?? '0',
          cached_prompt_rate: norm(cp.cached_prompt_rate),
          cache_write_prompt_rate: norm(cp.cache_write_prompt_rate),
          reasoning_completion_rate: norm(cp.reasoning_completion_rate),
          request_fee_nanos: norm(cp.request_fee_nanos) ?? '0',
          minimum_charge_nanos: norm(cp.minimum_charge_nanos) ?? '0',
          context_tiers: normalizeTiers(cp.context_tiers),
        }
      : null,
    unit_pricing: up
      ? {
          unit_name: up.unit_name,
          display_precision: up.display_precision,
          prompt_rate: norm(up.prompt_rate) ?? '0',
          completion_rate: norm(up.completion_rate) ?? '0',
          cached_prompt_rate: norm(up.cached_prompt_rate),
          cache_write_prompt_rate: norm(up.cache_write_prompt_rate),
          reasoning_completion_rate: norm(up.reasoning_completion_rate),
          request_fee_nanos: norm(up.request_fee_atoms) ?? '0',
          minimum_charge_nanos: norm(up.minimum_charge_atoms) ?? '0',
          context_tiers: normalizeTiers(up.context_tiers),
        }
      : null,
  };
  return JSON.stringify(shape);
}

export function formatTariffBrief(
  model: Pick<Model, 'billing_source' | 'customer_pricing' | 'customer_unit_pricing'> | null | undefined,
  billingMode?: string | null,
): string {
  if (!model?.billing_source) return '—';
  if (model.billing_source === 'own_api_key') return 'No Niu charge';
  const up = model.customer_unit_pricing;
  const cp = model.customer_pricing;
  if (up && (billingMode === 'credits' || !cp)) {
    return `${formatExactUnitAtoms(up.prompt_rate, up.unit_name, up.display_precision)} / ${formatExactUnitAtoms(up.completion_rate, up.unit_name, up.display_precision)} per 1M`;
  }
  if (cp) {
    return `${money(cp.prompt_rate, cp.currency)} / ${money(cp.completion_rate, cp.currency)} per 1M`;
  }
  return '—';
}
