import { usePlatformCurrency } from '@/shell/platform-currency';

// A cap is authorized in a single currency. Do not convert a provider quote.
export function useProbeBudget() {
  const { currency } = usePlatformCurrency();
  const probeCurrency = currency === 'CNY' ? 'CNY' : 'USD';
  return { probeCurrency, capLabel: probeCurrency === 'CNY' ? '¥0.002 CNY' : '$0.002 USD' } as const;
}
