import { useState, useCallback } from 'react';
import { Check, ChevronDown } from 'lucide-react';
import { Button } from '@/components/ui/button';
import {
  DropdownMenu,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuItem,
} from '@/components/ui/dropdown-menu';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useLocale } from '@/shell/ui-locale';

export type ProbeLimit = { probeCurrency: 'CNY' | 'USD'; capNanos: number };
const initial = 2_000_000;

// Authorization covers one run. Changing the denomination never converts a quote.
export function useProbeBudget() {
  const { currency } = usePlatformCurrency();
  const { t } = useLocale();
  const [override, setOverride] = useState<ProbeLimit>();
  const { probeCurrency, capNanos } = override ?? {
    probeCurrency: currency === 'CNY' ? 'CNY' : 'USD',
    capNanos: initial,
  };
  const capLabel = `${probeCurrency} ${capNanos / 1e9}`;
  const resetBudget = useCallback((quote?: string) => {
    setOverride(quote === 'CNY' || quote === 'USD' ? { probeCurrency: quote, capNanos: initial } : undefined);
  }, []);
  function budgetFields(disabled: boolean, mode: 'currency' | 'protocol' | 'run' = 'run') {
    return (
      <div className="flex flex-wrap items-center gap-2 text-sm">
        {(['currency', 'cap'] as const).map((field) => {
          const money = field === 'currency';
          if (!money && mode === 'currency') return null;
          const label = money ? t('Verification currency', '验证币种') : t('Run limit', '本次上限');
          const current = money ? probeCurrency : capNanos;
          const format = (v: string | number) => (typeof v === 'string' ? v : String(v / 1e9));
          const options = money
            ? (['CNY', 'USD'] as const)
            : [initial, 10_000_000, 50_000_000, ...(mode === 'run' ? [100_000_000] : [])];
          return (
            <DropdownMenu key={field}>
              <DropdownMenuTrigger asChild>
                <Button type="button" disabled={disabled} variant="outline" size="sm">
                  {label} {format(current)} <ChevronDown />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                {options.map((value) => (
                  <DropdownMenuItem
                    key={value}
                    onSelect={() =>
                      setOverride(
                        typeof value === 'string'
                          ? { probeCurrency: value, capNanos: initial }
                          : { probeCurrency, capNanos: value },
                      )
                    }
                  >
                    {format(value)}
                    {value === current && <Check className="ml-auto" />}
                  </DropdownMenuItem>
                ))}
              </DropdownMenuContent>
            </DropdownMenu>
          );
        })}
      </div>
    );
  }
  return { probeCurrency, capLabel, capNanos, budgetFields, resetBudget };
}
