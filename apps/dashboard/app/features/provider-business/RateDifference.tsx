import { useLocale } from '@/shell/ui-locale';

export const fields = [
  'prompt_rate',
  'completion_rate',
  'cached_prompt_rate',
  'cache_write_prompt_rate',
  'reasoning_completion_rate',
] as const;
export type Field = (typeof fields)[number];
export function meterLabel(k: Field, t: (en: string, zh: string) => string) {
  const labels: Record<Field, string> = {
    prompt_rate: t('Input', '输入'),
    completion_rate: t('Output', '输出'),
    cached_prompt_rate: t('Cache read', '缓存读取'),
    cache_write_prompt_rate: t('Cache write', '缓存写入'),
    reasoning_completion_rate: t('Reasoning', '推理输出'),
  };
  return Object.hasOwn(labels, k) ? labels[k] : t('Unknown billing item', '未识别的计费项');
}
export type Rates = Partial<Record<Field, string | null>> & { minimum_input_tokens?: string };

export function decimal(n: string) {
  return (
    (BigInt(n) / 1000000000n).toString() +
    `.${(BigInt(n) % 1000000000n).toString().padStart(9, '0')}`.replace(/0+$/, '').replace(/\.$/, '')
  );
}

// Compare whole-request bands at every threshold in either schedule.
// Missing optional meters and ceilings are not comparable unit prices.
export function RateDifference({costs, other, currency, published, selling, skipWrite}: {
  costs: Rates[]; other: Rates[]; currency: string; published?: boolean; selling?: boolean; skipWrite: boolean;
}) {
  const { t } = useLocale();
  if (!other.length || !costs.length) return null;
  const from = (band: Rates) => Number(band.minimum_input_tokens ?? 0);
  const starts = [...new Set([...costs, ...other].map(from))].sort((a,b) => a-b);
  const at = (bands: Rates[], start: number) => bands.reduce((last, band) =>
    from(band) <= start && from(band) >= from(last) ? band : last);
  const lines = starts.flatMap((start, i) => {
    const actual = at(costs, start);
    const ref = at(other, start);
    const values = fields.flatMap(k => {
      if (skipWrite && k === 'cache_write_prompt_rate') return [];
      const amount = actual[k], base = ref[k];
      if (amount == null || base == null || !/^\d+$/.test(amount) || !/^\d+$/.test(base)) return [];
      const delta = BigInt(amount) - BigInt(base);
      return delta > 0n ? [`${meterLabel(k,t)} +${decimal(delta.toString())}`] : [];
    });
    if (!values.length) return [];
    const end = starts[i+1];
    return [<span key={start} className="block">
      {starts.length > 1 && <>{end ? `${start}–${end-1}` : `≥ ${start}`} {t('tokens','Token')} · </>}
      {values.join(' · ')}
    </span>];
  });
  if (!lines.length) return null;
  return (
    <p className={`text-xs font-medium ${selling ? 'text-destructive' : 'text-amber-700 dark:text-amber-400'}`}>
      {selling
        ? t('Cost above standard selling price (loss risk)', '采购成本高于标准售价（亏损风险）')
        : published
          ? t('Provider list price above OpenRouter ref', '厂商公价高于 OpenRouter 参考价')
          : t('Cost exceeds OpenRouter ref', '采购成本高于 OpenRouter 参考价')}{' '}
      · {currency} / {t('1M tokens', '百万 Token')}
      {lines}
      {skipWrite && (
        <span className="mt-0.5 block font-normal text-muted-foreground">
          {t('Cache write excluded (estimated ceiling).', '已排除缓存写入（按上限估算）。')}
        </span>
      )}
    </p>
  );
}
