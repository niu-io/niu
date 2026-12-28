import type { CustomerPricing, CustomerTokenRates, CustomerUnitPricing } from '@/shell/dashboard-context';
import type { RateKey } from '@/features/retail-pricing/text-terms';

type CustomerPrice = CustomerPricing | CustomerUnitPricing;
type Rate = { amount: string | null; inherited: 'input' | 'output' | null };

function validRate(value: string | undefined | null) {
  return typeof value === 'string' && /^\d+$/.test(value) ? value : null;
}

// Keep each tier independent. A missing amount is only inheritable when the
// pricing service records its source. An explicit zero is a real rate.
export function customerRate(schedule: CustomerTokenRates, key: RateKey): Rate {
  const raw = schedule[key];
  if (raw == null) {
    if ((key === 'cached_prompt_rate' || key === 'cache_write_prompt_rate') &&
        schedule[`${key}_source`] === 'inherits_prompt') {
      return { amount: validRate(schedule.prompt_rate), inherited: 'input' };
    }
    if (key === 'reasoning_completion_rate' && schedule.reasoning_completion_rate_source === 'inherits_completion') {
      return { amount: validRate(schedule.completion_rate), inherited: 'output' };
    }
  }
  return { amount: validRate(raw), inherited: null };
}

function zeroTokenRates(rates: CustomerTokenRates): boolean {
  return rates.prompt_rate === '0' && rates.completion_rate === '0' &&
    (['cached_prompt_rate', 'cache_write_prompt_rate', 'reasoning_completion_rate'] as const)
      .every(key => customerRate(rates, key).amount === '0');
}

export function isFreeTariff(price?: CustomerPrice | null): boolean {
  if (!price || !zeroTokenRates(price) || !(price.context_tiers ?? []).every(zeroTokenRates)) return false;
  return 'unit_name' in price
    ? !price.media_tariffs?.length && price.request_fee_atoms === '0' && price.minimum_charge_atoms === '0'
    : price.request_fee_nanos === '0' && price.minimum_charge_nanos === '0';
}
