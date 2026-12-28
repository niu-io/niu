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
// This suggests the denomination displayed before consent. An accepted quote
// or manual selection takes priority. Never infer a seller from its protocol.
export function endpointCurrency(base?: string) {
  if (!base) return;
  let host: string;
  try {
    host = new URL(base).hostname;
  } catch {
    return;
  }
  switch (host) {
    case 'maas.qianwenaiapi.com':
    case 'cn-beijing.maas.qianwenaiapi.com':
    case 'dashscope.aliyuncs.com':
    case 'open.bigmodel.cn':
    case 'api.minimax.cn':
    case 'api.minimaxi.com':
    case 'ark.cn-beijing.volces.com':
    case 'api.qnaigc.com':
      return 'CNY';
    case 'maas.qwencloudapi.com':
    case 'ap-southeast-1.maas.qwencloudapi.com':
    case 'dashscope-intl.aliyuncs.com':
    case 'dashscope-us.aliyuncs.com':
    case 'api.openai.com':
    case 'generativelanguage.googleapis.com':
    case 'api.anthropic.com':
    case 'openrouter.ai':
    case 'api.z.ai':
    case 'api.minimax.io':
    case 'api.typesafe.ai':
    case 'api.deepseek.com':
      return 'USD';
  }
}

export function formatExactNanos(nanos: number): string {
  const safe = Math.max(0, Math.round(nanos));
  const whole = Math.floor(safe / 1_000_000_000);
  const frac = String(safe % 1_000_000_000).padStart(9, '0').replace(/0+$/, '');
  return frac ? `${whole}.${frac}` : `${whole}`;
}

export function useProbeBudget(base?: string) {
  const { currency, failed } = usePlatformCurrency();
  const { t } = useLocale();
  const [override, setOverride] = useState<ProbeLimit>();
  const { probeCurrency, capNanos } = override ?? {
    probeCurrency: endpointCurrency(base) ?? (currency === 'CNY' ? 'CNY' : 'USD'),
    capNanos: initial,
  };
  // A budget selection cannot change the currency of a known channel.
  const knownCurrency = endpointCurrency(base);
  const channelCurrency = knownCurrency ?? probeCurrency;
  const missingCurrency = !!failed || !currency;
  const reviewFirst = missingCurrency || currency !== channelCurrency || probeCurrency !== channelCurrency;
  const reviewNotice = !currency || failed
    ? t('Free lookup works now. Set platform currency before running paid verification.', '可先免费查价，设置平台币种后再发起付费验证。')
    : knownCurrency && currency !== channelCurrency
      ? t(`Quoted in ${channelCurrency}; confirm ${currency} cost before verification.`,
          `渠道以 ${channelCurrency} 报价，核对 ${currency} 成本后再验证。`)
      : currency !== channelCurrency
        ? t(`Selected ${channelCurrency}, different from platform currency ${currency}.`, `所选币种 ${channelCurrency} 与平台结算币种 ${currency} 不同。`)
        : t(`Verification budget uses ${channelCurrency}.`,
            `验证预算使用 ${channelCurrency}。`);
  const currencyNotice = currency && currency !== probeCurrency
    ? t(
        `Uses ${probeCurrency}; cannot auto-publish in ${currency}.`,
        `使用 ${probeCurrency}，不会自动发布 ${currency} 售价。`,
      )
    : null;
  const capLabel = `${probeCurrency} ${capNanos / 1e9}`;
  const resetBudget = useCallback((quote?: string) => {
    setOverride(quote === 'CNY' || quote === 'USD' ? { probeCurrency: quote, capNanos: initial } : undefined);
  }, []);
  function budgetFields(disabled: boolean, mode: 'currency' | 'protocol' | 'run' | 'recovery' | 'cap' = 'run', capButtonId?: string) {
    return (
      <div className="flex flex-wrap items-center gap-2 text-sm">
        {(['currency', 'cap'] as const).map((field) => {
          const money = field === 'currency';
          if ((!money && mode === 'currency') || (money && mode === 'cap')) return null;
          const label = money ? t('Currency', '验证币种') : mode === 'recovery' ? t('24-hour limit', '24 小时总额') : t('Run limit', '本次上限');
          const current = money ? probeCurrency : capNanos;
          const format = (v: string | number) => (typeof v === 'string' ? v : `${probeCurrency} ${v / 1e9}`);
          const options = money
            ? (['CNY', 'USD'] as const)
            : [initial, 10_000_000, 50_000_000, ...(mode === 'run' || mode === 'cap' ? [100_000_000] : [])];
          return (
            <DropdownMenu key={field}>
              <DropdownMenuTrigger asChild>
                <Button id={!money ? capButtonId : undefined} type="button" disabled={disabled} variant="outline" size="sm">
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
        {currencyNotice && (
          <p className="w-full text-xs text-muted-foreground">{currencyNotice}</p>
        )}
      </div>
    );
  }
  function connectionBudget(disabled: boolean, cap = true, capButtonId?: string) {
    if (!knownCurrency) return budgetFields(disabled, !cap ? 'currency' : 'run', capButtonId);
    if (reviewFirst || !cap) return null;
    return budgetFields(disabled, 'cap', capButtonId);
  }
  return { probeCurrency, missingCurrency, reviewFirst, reviewNotice, connectionBudget, currencyNotice, capLabel, capNanos, budgetFields, resetBudget };
}
