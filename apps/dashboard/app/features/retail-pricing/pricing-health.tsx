import { tokenBand } from './text-terms';
import { useLocale } from '@/shell/ui-locale';
import { Badge } from '@/components/ui/badge';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { money, currencySymbol } from '@/lib/money';
import { mediaAmount } from '@/lib/media-price';
import type { PlatformPricingHealth, PlatformPricingHealthPendingSource } from '@niu-io/sdk/admin';
export type PricingHealth = PlatformPricingHealth;
export type PricingSupplyState = 'active' | 'inactive' | 'unconfigured' | 'unknown';

export function supplyStateOf(health?: PricingHealth): PricingSupplyState {
  if (health?.supply_status === 'active' || health?.supply_status === 'inactive' || health?.supply_status === 'unconfigured') {
    return health.supply_status;
  }
  return 'unknown';
}

type Check = PricingHealth['checks'][number];
type MediaAmount = NonNullable<Check['media_rates']>['purchase'];

export function mediaPrice(value: MediaAmount, currency: string, meter: string) {
  const { numerator, denominator } = value.per_quantity;
  const quantity = denominator === '1' ? numerator : `${numerator}/${denominator}`;
  return `${currencySymbol(currency)}${mediaAmount(value.amount_units, value.decimal_places)} / ${quantity} ${meter}`;
}

type UnitSpread = { nanos: bigint; quantity: bigint };

function mediaUnitRate(rate: MediaAmount): UnitSpread {
  return {
    nanos: BigInt(rate.amount_units) * 10n ** BigInt(9 - rate.decimal_places) * BigInt(rate.per_quantity.denominator),
    quantity: BigInt(rate.per_quantity.numerator),
  };
}

function mediaSpread(rates: NonNullable<Check['media_rates']>): UnitSpread {
  const sell = mediaUnitRate(rates.selling);
  const buy = mediaUnitRate(rates.purchase);
  return { nanos: sell.nanos * buy.quantity - buy.nanos * sell.quantity, quantity: sell.quantity * buy.quantity };
}

function formatSpread({ nanos, quantity }: UnitSpread, currency: string) {
  let divisor = nanos < 0n ? -nanos : nanos;
  let remainder = quantity;
  while (remainder) [divisor, remainder] = [remainder, divisor % remainder];
  const amount = money((nanos / divisor).toString(), currency);
  const units = quantity / divisor;
  return units === 1n ? amount : `${amount} / ${units}`;
}

function withUniqueKeys<T>(items: readonly T[], baseKey: (item: T) => string): Array<{ key: string; item: T }> {
  const seen = new Map<string, number>();
  return items.map(item => {
    const base = baseKey(item);
    const count = (seen.get(base) ?? 0) + 1;
    seen.set(base, count);
    return { key: count === 1 ? base : `${base}#${count}`, item };
  });
}

/** Stable internal React key from underlying row identity — NEVER displayed in UI. */
function pendingSourceBaseKey(src: PlatformPricingHealthPendingSource): string {
  return [
    'pending',
    src.route ?? '',
    src.vendor_id ?? '',
    src.provider_id ?? '',
    src.account_scope_key ?? '',
    src.key_last4 ?? '',
    src.same_last4_disambiguator ?? '',
    src.pricing_wait_status,
    src.pricing_observed_at ?? '',
    src.next_check_at ?? '',
  ].join(':');
}

/** Stable internal React key for media-rate rows including tier/meter tuple — NEVER displayed in UI. */
function mediaCheckBaseKey(check: Check): string {
  const media = check.media_rates;
  const purchase = media
    ? `${media.purchase.amount_units}/${media.purchase.decimal_places}/${media.purchase.per_quantity.numerator}/${media.purchase.per_quantity.denominator}`
    : '';
  const selling = media
    ? `${media.selling.amount_units}/${media.selling.decimal_places}/${media.selling.per_quantity.numerator}/${media.selling.per_quantity.denominator}`
    : '';
  return [
    'media',
    check.route ?? '',
    check.vendor_id ?? '',
    check.account_scope_key ?? '',
    check.key_last4 ?? '',
    check.same_last4_disambiguator ?? '',
    check.provider ?? '',
    media?.meter ?? '',
    purchase,
    selling,
  ].join(':');
}

/** Human-readable source label using Provider + credential short label / masked last4 — NEVER internal route suffixes. */
function formatSourceLabel(
  source: {
    provider?: string | null;
    key_short_label?: string | null;
    key_last4?: string | null;
    same_last4_disambiguator?: number | null;
  },
  fallbackLabel: string,
): string {
  const parts: string[] = [];
  if (source.provider?.trim()) parts.push(source.provider.trim());
  const keyBits: string[] = [];
  if (source.key_short_label?.trim()) keyBits.push(source.key_short_label.trim());
  if (source.key_last4?.trim()) keyBits.push(`••••${source.key_last4.trim()}`);
  if (source.same_last4_disambiguator && source.same_last4_disambiguator > 1) {
    keyBits.push(`#${source.same_last4_disambiguator}`);
  }
  if (keyBits.length > 0) parts.push(keyBits.join(' '));
  return parts.length > 0 ? parts.join(' · ') : fallbackLabel;
}

export function DirectorySpread({ health, currency }: { health?: PricingHealth; currency: string }) {
  const { t } = useLocale();
  const supply = supplyStateOf(health);
  if (supply === 'inactive' || supply === 'unconfigured') return t('No active purchase quote', '暂无生效采购报价');
  const checks = health?.checks ?? [];
  const pendingCount = health?.pending_sources?.length ?? 0;
  const incomplete =
    pendingCount > 0 ||
    checks.some(check => check.status === 'missing_provider_price' || check.status === 'comparison_unavailable');
  const spreads: UnitSpread[] = [];
  let unit = t('million tokens', '百万 Token');
  for (const check of checks) {
    if (check.media_rates) {
      spreads.push(mediaSpread(check.media_rates));
      unit = t(check.media_rates.meter);
    } else {
      for (const rate of check.rates ?? []) {
        spreads.push({ nanos: BigInt(rate.selling) - BigInt(rate.purchase), quantity: 1n });
      }
    }
  }
  if (!spreads.length) return t('Purchase price unavailable', '采购价暂不可用');
  spreads.sort((a, b) => {
    const difference = a.nanos * b.quantity - b.nanos * a.quantity;
    return difference < 0n ? -1 : difference > 0n ? 1 : 0;
  });
  const low = formatSpread(spreads[0], currency);
  const high = formatSpread(spreads[spreads.length - 1], currency);
  return <><span>{low}{low !== high && ` – ${high}`}</span>
    <div className="text-xs text-muted-foreground">/ {unit}</div>
    {incomplete && <div className="text-xs text-muted-foreground">{t('Partial quotes', '部分报价')}</div>}</>;
}

/** Single unified multi-source text comparison table: deduplicates identical rate bands across sources,
 * labels every row by Provider + short key identity (never internal route suffixes), and preserves
 * pending-pricing keys transparently instead of dropping them or showing $0.00.
 */
function UnifiedTextComparison({
  checks,
  pendingSources,
  currency,
  sellingLabel,
  summaryShowsLoss,
}: {
  checks: Check[];
  pendingSources: PlatformPricingHealthPendingSource[];
  currency: string;
  sellingLabel: string;
  summaryShowsLoss: boolean;
}) {
  const { t } = useLocale();
  const fallbackSource = t('Active source', '生效来源');
  const showSourceColumn = checks.length > 1 || pendingSources.length > 0;

  type UnifiedRow = {
    key: string;
    threshold: string;
    dimension: string;
    sourceLabel: string;
    purchase: string;
    selling: string;
    belowCost: boolean;
  };
  const grouped = new Map<string, UnifiedRow[]>();
  const seenSignatures = new Set<string>();

  for (const check of checks) {
    const sourceLabel = formatSourceLabel(check, fallbackSource);
    const underlyingSourceId = [
      check.route ?? '',
      check.vendor_id ?? '',
      check.account_scope_key ?? '',
      check.key_last4 ?? '',
      check.same_last4_disambiguator ?? '',
    ].join(':');
    for (const rate of check.rates ?? []) {
      // Deduplicate identical source+threshold+dimension+rates rows while keeping distinct sources visible.
      const sig = `${sourceLabel}|${rate.minimum_input_tokens}|${rate.dimension}|${rate.purchase}|${rate.selling}`;
      if (seenSignatures.has(sig)) continue;
      seenSignatures.add(sig);
      const row: UnifiedRow = {
        key: `${underlyingSourceId}|${sig}`,
        threshold: rate.minimum_input_tokens,
        dimension: rate.dimension,
        sourceLabel,
        purchase: rate.purchase,
        selling: rate.selling,
        belowCost: BigInt(rate.selling) < BigInt(rate.purchase),
      };
      const list = grouped.get(rate.minimum_input_tokens);
      if (list) list.push(row);
      else grouped.set(rate.minimum_input_tokens, [row]);
    }
  }

  const bands = [...grouped].sort(([a], [b]) => (BigInt(a) < BigInt(b) ? -1 : 1));
  const anyBelowCost = checks.some(c => c.status === 'below_cost');
  const headers = showSourceColumn
    ? [t('Source', '来源'), t('Item'), t('Purchase price', '采购价'), sellingLabel, t('Unit spread', '单位价差')]
    : [t('Item'), t('Purchase price', '采购价'), sellingLabel, t('Unit spread', '单位价差')];

  return (
    <div className="space-y-3">
      {!showSourceColumn && checks.length === 1 && (
        <h3 className="font-medium">{formatSourceLabel(checks[0], fallbackSource)}</h3>
      )}
      {anyBelowCost && (!summaryShowsLoss || checks.length > 1) && (
        <p className="text-sm font-medium text-destructive">{t('Below purchase cost', '低于采购成本')}</p>
      )}
      <Table className="unit-price-comparison text-unit-comparison">
        <caption className="caption-top pb-2 text-left text-sm">
          {currency} / {t('million tokens', '百万 Token')}
        </caption>
        <TableHeader>
          <TableRow>
            {headers.map(label => <TableHead key={label}>{label}</TableHead>)}
          </TableRow>
        </TableHeader>
        {bands.map(([threshold, rows], index) => (
          <TableBody key={threshold}>
            {bands.length > 1 && (
              <TableRow>
                <TableHead scope="rowgroup" colSpan={headers.length} className="h-auto text-foreground">
                  {t('Input tokens', '输入 Token')} · {tokenBand(threshold, bands[index + 1]?.[0])}
                </TableHead>
              </TableRow>
            )}
            {rows.map(rate => (
              <TableRow key={rate.key}>
                {showSourceColumn && (
                  <TableCell data-label={t('Source', '来源')} className="font-medium">
                    {rate.sourceLabel}
                  </TableCell>
                )}
                <TableCell>{t(rate.dimension)}</TableCell>
                <TableCell data-label={t('Purchase price', '采购价')}>{money(rate.purchase, currency)}</TableCell>
                <TableCell data-label={sellingLabel}>{money(rate.selling, currency)}</TableCell>
                <TableCell
                  data-label={t('Unit spread', '单位价差')}
                  className={rate.belowCost ? 'font-medium text-destructive' : undefined}
                >
                  {money((BigInt(rate.selling) - BigInt(rate.purchase)).toString(), currency)}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        ))}
        {pendingSources.length > 0 && (
          <TableBody>
            {withUniqueKeys(pendingSources, pendingSourceBaseKey).map(({ key, item: src }) => (
              <TableRow key={key}>
                {showSourceColumn && (
                  <TableCell data-label={t('Source', '来源')} className="font-medium">
                    {formatSourceLabel(src, t('Pending source', '待核价来源'))}
                  </TableCell>
                )}
                <TableCell colSpan={showSourceColumn ? 4 : 4}>
                  <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                    <Badge variant="outline">
                      {src.pricing_wait_status === 'awaiting_official_reference'
                        ? t('Awaiting official pricing', '等待官方报价')
                        : t('Missing procurement agreement', '缺少采购约定')}
                    </Badge>
                    <span>
                      {src.pricing_wait_status === 'awaiting_official_reference'
                        ? t('Automatic pricing check pending; not treated as $0.', '自动核价等待中，绝不按 0 成本核算。')
                        : t('Account or credential procurement agreement required before enabling.', '启用前须确认该账户或密钥的采购约定。')}
                    </span>
                  </div>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        )}
      </Table>
    </div>
  );
}

/** Display only in platform administration, using the same operands as the comparison. */
export function PriceComparison({ health, currency, sellingLabel, summaryShowsLoss = false }: { sellingLabel: string; summaryShowsLoss?: boolean; modelAlias?: string; health?: PricingHealth; currency: string }) {
  const { t } = useLocale();
  const supply = supplyStateOf(health);
  const pendingSources = health?.pending_sources ?? [];
  if ((supply === 'inactive' || supply === 'unconfigured') && pendingSources.length === 0) {
    return <p>{t('No active purchase quote', '暂无生效采购报价')}</p>;
  }
  const checks = health?.checks ?? [];
  const textChecks = checks.filter(c => Boolean(c.rates?.length));
  const mediaChecks = checks.filter(c => Boolean(c.media_rates));
  const unavailableChecks = checks.filter(c => !c.rates?.length && !c.media_rates);

  if (textChecks.length === 0 && mediaChecks.length === 0 && pendingSources.length === 0) {
    const firstMsg = unavailableChecks[0]?.message;
    return (
      <p>
        {firstMsg && unavailableChecks[0]?.status !== 'below_cost' && unavailableChecks[0]?.status !== 'no_lower_unit_rates'
          ? t(firstMsg)
          : t('Purchase price unavailable', '采购价暂不可用')}
      </p>
    );
  }

  return (
    <div className="space-y-4">
      {(textChecks.length > 0 || pendingSources.length > 0) && (
        <UnifiedTextComparison
          checks={textChecks}
          pendingSources={pendingSources}
          currency={currency}
          sellingLabel={sellingLabel}
          summaryShowsLoss={summaryShowsLoss}
        />
      )}
      {withUniqueKeys(mediaChecks, mediaCheckBaseKey).map(({ key, item: check }) => (
        <section key={key} className="space-y-2">
          <h3 className="font-medium">{formatSourceLabel(check, t('Active source', '生效来源'))}</h3>
          {check.status === 'below_cost' && (!summaryShowsLoss || checks.length > 1) && (
            <p className="text-destructive">{t('Below purchase cost', '低于采购成本')}</p>
          )}
          {check.media_rates && (
            <dl className="grid grid-cols-2 gap-2">
              <dt>{t('Purchase price', '采购价')}</dt>
              <dd>{mediaPrice(check.media_rates.purchase, currency, t(check.media_rates.meter))}</dd>
              <dt>{sellingLabel}</dt>
              <dd>{mediaPrice(check.media_rates.selling, currency, t(check.media_rates.meter))}</dd>
              <dt>{t('Unit spread', '单位价差')}</dt>
              <dd>{formatSpread(mediaSpread(check.media_rates), currency)} / {t(check.media_rates.meter)}</dd>
            </dl>
          )}
        </section>
      ))}
    </div>
  );
}
