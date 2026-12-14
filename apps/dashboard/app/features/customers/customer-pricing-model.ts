import type { RetailSchedule } from '@niu-io/sdk/admin';
import { request } from '@/features/providers/api';
import { formatDiscountBadge, formatPer1MShort } from '@/features/provider-business/upstream-pricing';
import { amountFromNanos, amountToNanos } from '@/lib/money';
import { mediaAmount, mediaAmountUnits } from '@/lib/media-price';
import { readLocale as readUILocale, type Locale } from '@/shell/ui-locale';

/** Year 9999 UTC sentinel used when commercial terms are explicitly agreed as ongoing. */
export const ONGOING_UNTIL_EPOCH = 253_402_300_799;
const ONGOING_THRESHOLD_EPOCH = 4_102_444_800; // >= 2100-01-01T00:00:00Z treated as ongoing

export type CustomerActivePromotion = {
  id?: string;
  revision: string;
  version: string;
  created_at: string;
  reason: string;
  baseline_revision: string;
  schedule: RetailSchedule;
  effective_from: string;
  effective_until: string;
  eligibility_until: string;
  priority?: number;
  state: 'scheduled' | 'within_period';
  is_temporary_override?: boolean;
  fallback_schedule?: RetailSchedule | null;
  fallback_reason?: string | null;
};

export type CustomerModelPriceRow = {
  price_id: string;
  model_alias: string;
  currency: string;
  version: string;
  revision: string;
  published_at: string;
  standard_schedule: RetailSchedule;
  active_promotion: CustomerActivePromotion | null;
  upcoming_promotion?: CustomerActivePromotion | null;
  scheduled_promotions?: CustomerActivePromotion[];
  agreements?: CustomerActivePromotion[];
};

export type CustomerPricingSnapshot = {
  organization_id: string;
  organization_name: string;
  as_of: string;
  items: CustomerModelPriceRow[];
};

type CustomerPricingPayload = {
  data: CustomerPricingSnapshot;
};

export type CustomerPricingUpdateItem = {
  price_id: string;
  schedule: RetailSchedule | null;
  valid_seconds?: number;
  effective_from?: number;
  effective_until?: number;
  expected_version?: number;
  cancel_promotion_id?: string;
  require_scheduled?: boolean;
  replace_agreement_id?: string;
  reason?: string;
};

function scaleRateFloor(raw: string, discountPercent: number): string {
  const base = BigInt(raw);
  if (base === 0n) return '0';
  const bps = BigInt(Math.round(discountPercent * 100));
  if (bps >= 10_000n) return base.toString();
  if (bps <= 0n) return '0';
  const scaled = (base * bps) / 10_000n;
  if (scaled > base) return base.toString();
  return (scaled === 0n && base > 1n ? 1n : scaled).toString();
}

function scaleOptionalRate(raw: string | null | undefined, discountPercent: number): string | null {
  return raw == null ? null : scaleRateFloor(raw, discountPercent);
}

/**
 * Produce a concrete RetailSchedule discounted uniformly from an immutable standard schedule.
 * Guarantees every category/tier/amount is <= original as required by backend validation.
 */
export function discountRetailSchedule(standard: RetailSchedule, discountPercent: number): RetailSchedule {
  if (standard.kind === 'text') {
    return {
      kind: 'text',
      prompt_rate: scaleRateFloor(standard.prompt_rate, discountPercent),
      completion_rate: scaleRateFloor(standard.completion_rate, discountPercent),
      cached_prompt_rate: scaleOptionalRate(standard.cached_prompt_rate, discountPercent),
      cache_write_prompt_rate: scaleOptionalRate(standard.cache_write_prompt_rate, discountPercent),
      reasoning_completion_rate: scaleOptionalRate(standard.reasoning_completion_rate, discountPercent),
      minimum_charge_nanos: scaleRateFloor(standard.minimum_charge_nanos, discountPercent),
      request_fee_nanos: scaleRateFloor(standard.request_fee_nanos, discountPercent),
      context_tiers: standard.context_tiers.map(tier => ({
        minimum_input_tokens: tier.minimum_input_tokens,
        prompt_rate: scaleRateFloor(tier.prompt_rate, discountPercent),
        completion_rate: scaleRateFloor(tier.completion_rate, discountPercent),
        cached_prompt_rate: scaleOptionalRate(tier.cached_prompt_rate, discountPercent),
        cache_write_prompt_rate: scaleOptionalRate(tier.cache_write_prompt_rate, discountPercent),
        reasoning_completion_rate: scaleOptionalRate(tier.reasoning_completion_rate, discountPercent),
      })),
    };
  }
  return {
    ...standard,
    amount_units: scaleRateFloor(standard.amount_units, discountPercent),
  };
}

/**
 * Produce a concrete text RetailSchedule with independent input/output discounts (AY1 .133 / 360).
 * Unselected directions remain strictly equal to the standard schedule.
 */
export function discountRetailScheduleByDirection(
  standard: RetailSchedule,
  percents: { promptPercent?: number | null; completionPercent?: number | null },
): RetailSchedule {
  if (standard.kind !== 'text') {
    const pct = percents.promptPercent ?? percents.completionPercent;
    return pct != null ? discountRetailSchedule(standard, pct) : standard;
  }
  const pPct = percents.promptPercent ?? 100;
  const cPct = percents.completionPercent ?? 100;
  return {
    kind: 'text',
    prompt_rate: pPct < 100 ? scaleRateFloor(standard.prompt_rate, pPct) : standard.prompt_rate,
    completion_rate: cPct < 100 ? scaleRateFloor(standard.completion_rate, cPct) : standard.completion_rate,
    cached_prompt_rate: standard.cached_prompt_rate,
    cache_write_prompt_rate: standard.cache_write_prompt_rate,
    reasoning_completion_rate: standard.reasoning_completion_rate,
    minimum_charge_nanos: standard.minimum_charge_nanos,
    request_fee_nanos: standard.request_fee_nanos,
    context_tiers: standard.context_tiers.map(tier => ({
      minimum_input_tokens: tier.minimum_input_tokens,
      prompt_rate: pPct < 100 ? scaleRateFloor(tier.prompt_rate, pPct) : tier.prompt_rate,
      completion_rate: cPct < 100 ? scaleRateFloor(tier.completion_rate, cPct) : tier.completion_rate,
      cached_prompt_rate: tier.cached_prompt_rate,
      cache_write_prompt_rate: tier.cache_write_prompt_rate,
      reasoning_completion_rate: tier.reasoning_completion_rate,
    })),
  };
}

/** Infer the effective uniform discount percent (e.g. 85 for 85% / 8.5折) of a customer promotion vs standard. */
export function inferCustomerDiscountPercent(standard: RetailSchedule, custom: RetailSchedule): number | null {
  try {
    let base: bigint;
    let discounted: bigint;
    if (standard.kind === 'text' && custom.kind === 'text') {
      base = BigInt(standard.prompt_rate);
      discounted = BigInt(custom.prompt_rate);
      if (base === 0n) {
        base = BigInt(standard.completion_rate);
        discounted = BigInt(custom.completion_rate);
      }
      const compBase = BigInt(standard.completion_rate);
      const compCustom = BigInt(custom.completion_rate);
      if (base > 0n && compBase > 0n) {
        const pTenths = Number((discounted * 1000n + base / 2n) / base);
        const cTenths = Number((compCustom * 1000n + compBase / 2n) / compBase);
        if (Math.abs(pTenths - cTenths) > 2) return null;
      }
    } else if (standard.kind === 'media' && custom.kind === 'media') {
      base = BigInt(standard.amount_units);
      discounted = BigInt(custom.amount_units);
    } else {
      return null;
    }
    if (base <= 0n || discounted < 0n) return null;
    const tenths = Number((discounted * 1000n + base / 2n) / base);
    return tenths / 10;
  } catch {
    return null;
  }
}

export function schedulesEqual(a: RetailSchedule, b: RetailSchedule): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === 'text' && b.kind === 'text') {
    return (
      a.prompt_rate === b.prompt_rate &&
      a.completion_rate === b.completion_rate &&
      a.cached_prompt_rate === b.cached_prompt_rate &&
      a.cache_write_prompt_rate === b.cache_write_prompt_rate &&
      a.reasoning_completion_rate === b.reasoning_completion_rate &&
      a.minimum_charge_nanos === b.minimum_charge_nanos &&
      a.request_fee_nanos === b.request_fee_nanos &&
      a.context_tiers.length === b.context_tiers.length &&
      a.context_tiers.every((tier, idx) => {
        const other = b.context_tiers[idx];
        return (
          other &&
          tier.minimum_input_tokens === other.minimum_input_tokens &&
          tier.prompt_rate === other.prompt_rate &&
          tier.completion_rate === other.completion_rate &&
          tier.cached_prompt_rate === other.cached_prompt_rate &&
          tier.cache_write_prompt_rate === other.cache_write_prompt_rate &&
          tier.reasoning_completion_rate === other.reasoning_completion_rate
        );
      })
    );
  }
  if (a.kind === 'media' && b.kind === 'media') {
    return a.amount_units === b.amount_units && a.decimal_places === b.decimal_places;
  }
  return false;
}

export function parseCustomerDiscountInput(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (!/^\d+(\.\d{1,2})?$/.test(trimmed)) return null;
  const num = Number(trimmed);
  if (!Number.isFinite(num) || num <= 0 || num >= 100) return null;
  return num;
}

export function isOngoingEpoch(epochSeconds: string | number | null | undefined): boolean {
  const num = typeof epochSeconds === 'number' ? epochSeconds : Number(epochSeconds);
  return Number.isFinite(num) && num >= ONGOING_THRESHOLD_EPOCH;
}

export function inclusiveEndForDisplay(epochSeconds: number): number {
  if (!Number.isFinite(epochSeconds) || isOngoingEpoch(epochSeconds)) return epochSeconds;
  return epochSeconds > 0 && epochSeconds % 86_400 === 0 ? epochSeconds - 1 : epochSeconds;
}

export function formatUtcMonthDay(epochSeconds: number, locale: Locale, now: Date = new Date()): string {
  const dt = new Date(epochSeconds * 1000);
  if (!Number.isFinite(dt.getTime())) return '';
  const year = dt.getUTCFullYear();
  const month = dt.getUTCMonth() + 1;
  const day = dt.getUTCDate();
  const sameYear = year === now.getUTCFullYear();
  if (locale === 'zh-CN') {
    return sameYear ? `${month} 月 ${day} 日` : `${year} 年 ${month} 月 ${day} 日`;
  }
  return new Intl.DateTimeFormat('en-US', {
    timeZone: 'UTC',
    ...(sameYear ? {} : { year: 'numeric' }),
    month: 'short',
    day: 'numeric',
  }).format(dt);
}

export function formatUtcEndMonthDay(epochSeconds: number, locale: Locale, now: Date = new Date()): string {
  return formatUtcMonthDay(inclusiveEndForDisplay(epochSeconds), locale, now);
}

export function formatUtcIntervalRange(startEpoch: number, endEpoch: number, locale: Locale): string {
  const s = new Date(startEpoch * 1000);
  const e = new Date(inclusiveEndForDisplay(endEpoch) * 1000);
  if (!Number.isFinite(s.getTime()) || !Number.isFinite(e.getTime())) return '';
  if (locale === 'zh-CN') {
    const sameMonth =
      s.getUTCFullYear() === e.getUTCFullYear() && s.getUTCMonth() === e.getUTCMonth();
    if (sameMonth) {
      return `${s.getUTCMonth() + 1} 月 ${s.getUTCDate()} 日至 ${e.getUTCDate()} 日`;
    }
    return `${s.getUTCMonth() + 1} 月 ${s.getUTCDate()} 日至 ${e.getUTCMonth() + 1} 月 ${e.getUTCDate()} 日`;
  }
  const sLabel = new Intl.DateTimeFormat('en-US', { timeZone: 'UTC', month: 'short', day: 'numeric' }).format(s);
  const eLabel = new Intl.DateTimeFormat('en-US', { timeZone: 'UTC', month: 'short', day: 'numeric' }).format(e);
  return `${sLabel} – ${eLabel}`;
}

export function effectiveBaselineForWindow(
  row: CustomerModelPriceRow,
  windowFrom: number,
  windowUntil: number,
): CustomerActivePromotion | null {
  const candidates: CustomerActivePromotion[] =
    Array.isArray(row.agreements) && row.agreements.length > 0
      ? row.agreements
      : [
          ...(row.active_promotion ? [row.active_promotion] : []),
          ...(row.scheduled_promotions ?? (row.upcoming_promotion ? [row.upcoming_promotion] : [])),
        ];
  const covering = candidates.filter(a => {
    const from = Number(a.effective_from);
    const until = Number(a.effective_until);
    return Number.isFinite(from) && Number.isFinite(until) && from < windowUntil && until > windowFrom;
  });
  if (covering.length === 0) return null;
  covering.sort((a, b) => {
    const aCovers = Number(a.effective_from) <= windowFrom && Number(a.effective_until) >= windowUntil ? 1 : 0;
    const bCovers = Number(b.effective_from) <= windowFrom && Number(b.effective_until) >= windowUntil ? 1 : 0;
    if (bCovers !== aCovers) return bCovers - aCovers;
    return (b.priority ?? 0) - (a.priority ?? 0);
  });
  return covering[0] ?? null;
}

export function getRowScheduledPromotions(row: CustomerModelPriceRow): CustomerActivePromotion[] {
  if (Array.isArray(row.scheduled_promotions) && row.scheduled_promotions.length > 0) {
    return row.scheduled_promotions;
  }
  const single =
    row.upcoming_promotion ??
    (row.active_promotion?.state === 'scheduled' ? row.active_promotion : null);
  return single ? [single] : [];
}

export function isCurrentUtcCalendarMonthPromo(
  promo: CustomerActivePromotion,
  now: Date = new Date(),
): boolean {
  const untilSec = Number(promo.effective_until);
  if (!Number.isFinite(untilSec) || isOngoingEpoch(untilSec)) return false;
  const end = new Date(inclusiveEndForDisplay(untilSec) * 1000);
  return (
    end.getUTCFullYear() === now.getUTCFullYear() &&
    end.getUTCMonth() === now.getUTCMonth()
  );
}

export function isNextUtcCalendarMonthPromo(
  promo: CustomerActivePromotion,
  now: Date = new Date(),
): boolean {
  const fromSec = Number(promo.effective_from);
  const untilSec = Number(promo.effective_until);
  if (!Number.isFinite(fromSec) || !Number.isFinite(untilSec) || isOngoingEpoch(untilSec)) {
    return false;
  }
  const nextMonthIndex = now.getUTCMonth() + 1;
  const targetYear = now.getUTCFullYear() + Math.floor(nextMonthIndex / 12);
  const targetMonth = nextMonthIndex % 12;
  const s = new Date(fromSec * 1000);
  const e = new Date(inclusiveEndForDisplay(untilSec) * 1000);
  return (
    s.getUTCFullYear() === targetYear &&
    s.getUTCMonth() === targetMonth &&
    e.getUTCFullYear() === targetYear &&
    e.getUTCMonth() === targetMonth
  );
}

export function formatUtcMonthLabel(
  epochSeconds: number,
  locale: Locale,
  now: Date = new Date(),
): string {
  const dt = new Date(epochSeconds * 1000);
  if (!Number.isFinite(dt.getTime())) return '';
  const year = dt.getUTCFullYear();
  const month = dt.getUTCMonth() + 1;
  const monthsAhead =
    (year - now.getUTCFullYear()) * 12 + (dt.getUTCMonth() - now.getUTCMonth());
  const omitYear = monthsAhead >= 0 && monthsAhead <= 11;
  if (locale === 'zh-CN') {
    return omitYear ? `${month} 月` : `${year} 年 ${month} 月`;
  }
  return new Intl.DateTimeFormat('en-US', {
    timeZone: 'UTC',
    ...(omitYear ? {} : { year: 'numeric' }),
    month: 'short',
  }).format(dt);
}

export function formatUtcNearDate(
  epochSeconds: number,
  locale: Locale,
  now: Date = new Date(),
): string {
  const dt = new Date(epochSeconds * 1000);
  if (!Number.isFinite(dt.getTime())) return '';
  const year = dt.getUTCFullYear();
  const month = dt.getUTCMonth() + 1;
  const day = dt.getUTCDate();
  const monthsAhead =
    (year - now.getUTCFullYear()) * 12 + (dt.getUTCMonth() - now.getUTCMonth());
  const omitYear = monthsAhead >= 0 && monthsAhead <= 11;
  if (locale === 'zh-CN') {
    return omitYear ? `${month} 月 ${day} 日` : `${year} 年 ${month} 月 ${day} 日`;
  }
  return new Intl.DateTimeFormat('en-US', {
    timeZone: 'UTC',
    ...(omitYear ? {} : { year: 'numeric' }),
    month: 'short',
    day: 'numeric',
  }).format(dt);
}

export function formatPromotionRateLabel(
  standard: RetailSchedule,
  promo: CustomerActivePromotion,
  locale: Locale,
): string {
  const inferred = inferCustomerDiscountPercent(standard, promo.schedule);
  if (inferred !== null && inferred > 0 && inferred < 100) {
    return formatZheOrPercent(inferred, locale);
  }
  if (standard.kind === 'text' && promo.schedule.kind === 'text') {
    const stdIn = BigInt(standard.prompt_rate);
    const stdOut = BigInt(standard.completion_rate);
    const prIn = BigInt(promo.schedule.prompt_rate);
    const prOut = BigInt(promo.schedule.completion_rate);
    if (stdIn > 0n && prIn < stdIn && prOut === stdOut) {
      const pct = Math.round(Number((prIn * 10_000n) / stdIn)) / 100;
      return locale === 'zh-CN'
        ? `仅输入${formatZheOrPercent(pct, 'zh-CN')}`
        : `Input only ${formatZheOrPercent(pct, 'en')}`;
    }
    if (stdOut > 0n && prOut < stdOut && prIn === stdIn) {
      const pct = Math.round(Number((prOut * 10_000n) / stdOut)) / 100;
      return locale === 'zh-CN'
        ? `仅输出${formatZheOrPercent(pct, 'zh-CN')}`
        : `Output only ${formatZheOrPercent(pct, 'en')}`;
    }
  }
  return locale === 'zh-CN' ? '专属价' : 'Custom price';
}

export function formatScheduleCompact(schedule: RetailSchedule, currency: string): string {
  if (schedule.kind === 'text') {
    return `${formatPer1MShort(schedule.prompt_rate, currency)} / ${formatPer1MShort(schedule.completion_rate, currency)}`;
  }
  const amount = mediaAmount(schedule.amount_units, schedule.decimal_places);
  const symbol = currency === 'USD' ? '$' : currency === 'CNY' ? '¥' : currency === 'EUR' ? '€' : `${currency} `;
  return `${symbol}${amount}`;
}

export function formatDirectionalParts(
  schedule: RetailSchedule,
  currency: string,
): { input: string; output: string } | { unit: string } {
  if (schedule.kind === 'text') {
    return {
      input: formatPer1MShort(schedule.prompt_rate, currency),
      output: formatPer1MShort(schedule.completion_rate, currency),
    };
  }
  const amount = mediaAmount(schedule.amount_units, schedule.decimal_places);
  const symbol = currency === 'USD' ? '$' : currency === 'CNY' ? '¥' : currency === 'EUR' ? '€' : `${currency} `;
  return { unit: `${symbol}${amount}` };
}

export function formatCurrencyName(currency: string, locale: Locale): string {
  const upper = currency.toUpperCase();
  if (locale === 'zh-CN') {
    if (upper === 'USD') return '美元';
    if (upper === 'CNY') return '人民币';
    if (upper === 'EUR') return '欧元';
    return upper;
  }
  return upper;
}

export function formatEpochDate(seconds: string): string {
  if (!/^\d+$/.test(seconds)) return '';
  const num = Number(seconds);
  if (isOngoingEpoch(num)) {
    return readUILocale() === 'zh-CN' ? '长期有效' : 'Ongoing';
  }
  return formatUtcMonthDay(num, readUILocale());
}

export function formatZheOrPercent(percent: number, locale: Locale): string {
  const isZh = locale === 'zh-CN';
  if (!isZh) {
    const clean = Number.isInteger(percent) ? String(percent) : percent.toFixed(1).replace(/\.0$/, '');
    return `${clean}%`;
  }
  const zhe = percent / 10;
  const zhDigits: Record<number, string> = {
    1: '一', 2: '二', 3: '三', 4: '四', 5: '五', 6: '六', 7: '七', 8: '八', 9: '九',
  };
  const whole = Math.floor(zhe);
  const tenth = Math.round((zhe - whole) * 10);
  if (tenth === 0 && zhDigits[whole]) {
    return `${zhDigits[whole]}折`;
  }
  if (zhDigits[whole] && zhDigits[tenth]) {
    return `${zhDigits[whole]}${zhDigits[tenth]}折`;
  }
  return formatDiscountBadge(percent, true);
}

const ZH_DIGIT_MAP: Record<string, number> = {
  '一': 1, '二': 2, '两': 2, '兩': 2, '三': 3, '四': 4, '五': 5, '六': 6, '七': 7, '八': 8, '九': 9,
};

function parseZhZheNumber(token: string): number | null {
  const cleaned = token.trim();
  if (/^\d+(?:\.\d{1,2})?$/.test(cleaned)) {
    const n = Number(cleaned);
    if (n > 0 && n < 10) return Math.round(n * 100) / 10;
    if (n >= 10 && n < 100) return n;
    return null;
  }
  if (cleaned.length === 1 && ZH_DIGIT_MAP[cleaned] !== undefined) {
    return ZH_DIGIT_MAP[cleaned] * 10;
  }
  if (cleaned.length === 2 && ZH_DIGIT_MAP[cleaned[0]] !== undefined && ZH_DIGIT_MAP[cleaned[1]] !== undefined) {
    return ZH_DIGIT_MAP[cleaned[0]] * 10 + ZH_DIGIT_MAP[cleaned[1]];
  }
  if (cleaned.length === 3 && cleaned[1] === '点' && ZH_DIGIT_MAP[cleaned[0]] !== undefined && ZH_DIGIT_MAP[cleaned[2]] !== undefined) {
    return ZH_DIGIT_MAP[cleaned[0]] * 10 + ZH_DIGIT_MAP[cleaned[2]];
  }
  return null;
}

function parseZhSmallInt(token: string): number | null {
  const trimmed = token.trim();
  if (/^\d+$/.test(trimmed)) return Number(trimmed);
  if (trimmed === '半') return 0.5;
  if (trimmed === '十') return 10;
  if (ZH_DIGIT_MAP[trimmed] !== undefined) return ZH_DIGIT_MAP[trimmed];
  return null;
}

function startOfUtcMonth(year: number, month1: number): number {
  return Math.floor(Date.UTC(year, month1 - 1, 1, 0, 0, 0) / 1000);
}

// BD1 .139 (380): Half-open exclusive midnight UTC boundaries so a January-only override ends
// at February 1 00:00:00 UTC with zero 1-second gap or early transition!
function endOfUtcDay(year: number, month1: number, day: number): number {
  return Math.floor(Date.UTC(year, month1 - 1, day + 1, 0, 0, 0) / 1000);
}

function endOfUtcMonth(year: number, month1: number): number {
  return Math.floor(Date.UTC(year, month1, 1, 0, 0, 0) / 1000);
}

type SegmentDiscountHit = {
  percent: number;
  negated: boolean;
  direction: 'all' | 'input' | 'output';
};

function hasPrefixNegation(prefix: string): boolean {
  const p = prefix.trim().toLowerCase();
  if (!p) return false;
  // Direction-retention phrases like "输出不打折" are NOT a global discount negation.
  if (/(?:输入|输出|input|output)\s*(?:按原价|原价|不变|不打折|standard|unchanged)$/.test(p)) {
    return false;
  }
  return /(?:不要|不是|并非|别用|别给|不用|取消|已取消|撤销|已撤销|终止|已终止|作废|不再|不按|停止|不打|没有|无此|don't|do\s+not|not|no\s+longer|cancel(?:led|ed)?|revoke[d]?|stop(?:ped)?|instead\s+of|rather\s+than)\s*$/i.test(
    p,
  );
}

function hasSuffixNegationOrEnded(suffix: string): boolean {
  const s = suffix.trim().toLowerCase();
  if (!s) return false;
  return /^(?:的?(?:优惠|折扣|打折|方案|价格|约定))?\s*(?:已经?|都?已|早就)?\s*(?:取消|撤销|终止|作废|结束|到期|过期|失效|停止|废止|不再有效|不再生效|没了|没有了|作罢|(?:is|was|has\s+been)?\s*(?:cancel(?:led|ed)?|revoke[d]?|terminated|ended|expired|discontinued|void|no\s+longer\s+(?:valid|active)))/i.test(
    s,
  );
}

function segmentHasStandaloneCancellation(segment: string): boolean {
  const s = segment.trim();
  if (!s) return false;
  if (/(?:输入|输出|input|output)\s*(?:按原价|原价|不变|不打折|at\s+standard|unchanged)/i.test(s)) {
    return false;
  }
  return /(?:已经?取消|取消了|已?撤销|已经?终止|终止了|已?作废|停止(?:优惠|折扣|打折)|不再(?:享受|享有|打折|优惠)|恢复标准价|恢复原价|cancel(?:led|ed)?|revoke[d]?|terminated|no\s+longer\s+discounted|back\s+to\s+standard)/i.test(
    s,
  );
}

function segmentHasPastEndedStatement(segment: string): boolean {
  const s = segment.trim();
  if (!s) return false;
  return /(?:已于.{0,20}(?:结束|到期|截止|失效|终止|取消)|已经(?:结束|到期|过期|失效|终止)|(?:本月初|月初|昨天|昨日|前天|上周|上月底|上个月|之前|此前|早前).{0,8}(?:结束|到期|过期|失效|取消|终止)|(?:优惠|折扣|打折|活动)\s*已(?:结束|到期|过期|失效)|ended\s+(?:on|at|earlier|last)|already\s+(?:ended|expired)|expired\s+(?:on|at|earlier|last))/i.test(
    s,
  );
}

/** Extract all discount percentage mentions within one segment, marking negated vs affirmative and direction scope. */
function extractSegmentDiscounts(
  segment: string,
  inheritedDirection: 'all' | 'input' | 'output',
): { hits: SegmentDiscountHit[]; invalidRate: 'above_standard' | 'invalid_price' | null } {
  const hits: SegmentDiscountHit[] = [];
  let invalidRate: 'above_standard' | 'invalid_price' | null = null;

  const localDirection: 'all' | 'input' | 'output' =
    /(?:仅限输入|只限输入|仅输入|只对输入|输入仅|input\s+only|only\s+input)/i.test(segment)
      ? 'input'
      : /(?:仅限输出|只限输出|仅输出|只对输出|输出仅|output\s+only|only\s+output)/i.test(segment)
        ? 'output'
        : /(?:输入|input|prompt)/i.test(segment) && !/(?:输出|output|completion)/i.test(segment)
          ? 'input'
          : /(?:输出|output|completion)/i.test(segment) && !/(?:输入|input|prompt)/i.test(segment)
            ? 'output'
            : inheritedDirection;

  // Match all discount tokens in order inside this segment:
  // 1. "20% off" / "优惠 20%" / "下浮 20%" / "减免 20%"
  // 2. "便宜两成"
  // 3. "八折" / "8.5折" / "打八折"
  // 4. "八成"
  // 5. "80%"
  const tokenRe =
    /(?:(\d+(?:\.\d{1,2})?)\s*%\s*off\b|(?:优惠|减免|下浮|便宜|少收|降价|立减)\s*(?:百分之)?\s*(\d+(?:\.\d{1,2})?)\s*%?|(?:便宜|优惠|减免|下浮|少收|降)\s*([一二两兩三四五六七八九])\s*成|(?:打\s*)?([一二两兩三四五六七八九](?:点?[一二两兩三四五六七八九])?|\d(?:\.\d{1,2})?)\s*折|([一二两兩三四五六七八九])\s*成|(\d+(?:\.\d{1,2})?)\s*%)/gi;

  for (const match of segment.matchAll(tokenRe)) {
    const idx = match.index ?? 0;
    const endIdx = idx + match[0].length;
    const prefix = segment.slice(Math.max(0, idx - 14), idx);
    const suffix = segment.slice(endIdx, Math.min(segment.length, endIdx + 24));
    const negated =
      hasPrefixNegation(prefix) ||
      hasSuffixNegationOrEnded(suffix) ||
      (idx === 0 && hasPrefixNegation(segment));
    let pct: number | null = null;

    if (match[1] || match[2]) {
      const off = Number(match[1] ?? match[2]);
      if (Number.isFinite(off) && off > 0 && off < 100) {
        pct = Math.round((100 - off) * 100) / 100;
      } else {
        invalidRate = 'invalid_price';
      }
    } else if (match[3] && ZH_DIGIT_MAP[match[3]] !== undefined) {
      pct = 100 - ZH_DIGIT_MAP[match[3]] * 10;
    } else if (match[4]) {
      const parsed = parseZhZheNumber(match[4]);
      if (parsed !== null && parsed > 0 && parsed < 100) {
        pct = parsed;
      } else {
        invalidRate = 'invalid_price';
      }
    } else if (match[5] && ZH_DIGIT_MAP[match[5]] !== undefined) {
      pct = ZH_DIGIT_MAP[match[5]] * 10;
    } else if (match[6]) {
      const n = Number(match[6]);
      if (Number.isFinite(n) && n > 0 && n < 100) {
        pct = n;
      } else if (Number.isFinite(n) && n >= 100) {
        invalidRate = 'above_standard';
      } else {
        invalidRate = 'invalid_price';
      }
    }

    if (pct !== null) {
      // Also check immediate local prefix for "输入八折" vs "输出八折" inside a compound clause
      const dir = /(?:输入|input|prompt)\s*$/i.test(prefix)
        ? 'input'
        : /(?:输出|output|completion)\s*$/i.test(prefix)
          ? 'output'
          : localDirection;
      hits.push({ percent: pct, negated, direction: dir });
    }
  }

  return { hits, invalidRate };
}

export type ParsedCustomerAgreement =
  | {
      status: 'empty';
    }
  | {
      /** AY1 359: Pure cancellation / revocation when NO matching active discount exists. */
      status: 'no_op';
      messageZh: string;
      messageEn: string;
    }
  | {
      /** AY1 359: Pure cancellation / revocation matching the active promotion -> use restore flow! */
      status: 'restore_standard';
      messageZh: string;
      messageEn: string;
    }
  | {
      /** AY1 361: Valid commercial restriction that cannot yet be enforced automatically -> keep existing pricing intact! */
      status: 'unsupported';
      reasonKind: 'count_cap' | 'quota_cap' | 'unsupported_scope' | 'conditional_or_ambiguous' | 'past_only';
      messageZh: string;
      messageEn: string;
    }
  | {
      status: 'error';
      code:
        | 'missing_price'
        | 'missing_duration'
        | 'invalid_price'
        | 'above_standard'
        | 'incomplete_text_rates'
        | 'past_date'
        | 'batch_exact_unsupported'
        | 'batch_directional_unsupported';
      messageZh: string;
      messageEn: string;
    }
  | {
      status: 'ready';
      pricingKind: 'percent' | 'directional_percent' | 'exact';
      discountPercent: number | null;
      promptDiscountPercent: number | null;
      completionDiscountPercent: number | null;
      directionScope: 'all' | 'input_only' | 'output_only' | 'split';
      /** For single-model context, the concrete computed schedule. */
      schedule: RetailSchedule | null;
      effectiveFrom: number | null;
      effectiveUntil: number;
      validSeconds: number | null;
      isFutureStart: boolean;
      isOngoing: boolean;
      reusedExistingExpiry: boolean;
      unchanged: boolean;
      summaryHeadlineZh: string;
      summaryHeadlineEn: string;
      footnoteZh: string;
      footnoteEn: string;
      confirmLabelZh: string;
      confirmLabelEn: string;
      reason: string;
    };

/**
 * Parse natural-language or concrete-unit customer pricing agreement terms (AU1 .123/.124 + AY1 .132–134).
 * - Excludes negated prices ("不要八折，本月九折" -> 90%, NEVER 80%).
 * - Recognizes pure cancellations against active promotions (no-op vs restore standard).
 * - Preserves directional exclusions ("本月八折仅限输入，输出按原价" -> input 80%, output unchanged).
 * - Blocks count/volume caps, conditionals, past-only, and ambiguous ranges safely without dropping limits.
 * - Accepts durations with or without spaces ("九折 90 天", "90天九折", "下月八折").
 */
export function parseCustomerPriceAgreement(
  rawInput: string,
  options: {
    standardSchedule?: RetailSchedule | null;
    existingPromotion?: CustomerActivePromotion | null;
    isBatch?: boolean;
    now?: Date;
  } = {},
): ParsedCustomerAgreement {
  const raw = rawInput.trim();
  if (!raw) return { status: 'empty' };

  const now = options.now ?? new Date();
  const nowSec = Math.floor(now.getTime() / 1000);
  const normalized = raw.replace(/\s+/g, ' ').trim();
  const lower = normalized.toLowerCase();
  const existing = options.existingPromotion ?? null;

  // --- 0. Reject unsupported caps, quotas, conditionals, past-only, and ambiguous clauses FIRST (AY1 358–361) ---
  if (
    /(?:(?:限|仅限|只限)?\s*(?:首|前)\s*\d+\s*次|最多\s*\d+\s*次|前\s*[一二两兩三四五六七八九十百千万]+\s*次|first\s+\d+\s*(?:requests?|calls?)|up\s+to\s+\d+\s*(?:requests?|calls?))/i.test(
      normalized,
    )
  ) {
    return {
      status: 'unsupported',
      reasonKind: 'count_cap',
      messageZh: existing
        ? '当前无法按次数结算，现行价格保持不变。'
        : '当前无法按次数结算，仍按标准价计费。',
      messageEn: existing
        ? 'Request-count caps cannot be enforced yet; current pricing remains unchanged.'
        : 'Request-count caps cannot be enforced yet; standard pricing remains in effect.',
    };
  }

  if (
    /(?:(?:限|仅限|只限)?\s*(?:首|前)\s*\d+(?:\.\d+)?\s*(?:万|百万|k|m)?\s*(?:token|字|次)|每月最低消费|最低消费|保底|消费满|达到.*(?:返|折)|first\s+\d+(?:\.\d+)?\s*[km]?\s*tokens?|minimum\s+spend|after\s+\d+.*standard)/i.test(
      normalized,
    )
  ) {
    return {
      status: 'unsupported',
      reasonKind: 'quota_cap',
      messageZh: existing
        ? '当前无法按用量上限或阶梯自动结算，现行价格保持不变。'
        : '当前无法按用量上限或阶梯自动结算，仍按标准价计费。',
      messageEn: existing
        ? 'Volume caps or spend thresholds cannot be enforced automatically yet; current pricing remains unchanged.'
        : 'Volume caps or spend thresholds cannot be enforced automatically yet; standard pricing remains in effect.',
    };
  }

  if (
    /(?:仅限缓存|只限缓存|缓存除外|不含缓存|超长上下文除外|仅限图片|只限图片|图片除外|仅限视频|仅限音频|cached?\s+only|excluding\s+cache|images?\s+only)/i.test(
      normalized,
    )
  ) {
    return {
      status: 'unsupported',
      reasonKind: 'unsupported_scope',
      messageZh: existing
        ? '当前无法按该范围例外自动结算，现行价格保持不变。'
        : '当前无法按该范围例外自动结算，仍按标准价计费。',
      messageEn: existing
        ? 'That scope exclusion cannot be enforced automatically yet; current pricing remains unchanged.'
        : 'That scope exclusion cannot be enforced automatically yet; standard pricing remains in effect.',
    };
  }

  if (
    /(?:如果|要是|假如|前提是|满足.*才|达标.*才|取决于|\bif\s+|provided\s+that|subject\s+to)/i.test(
      normalized,
    )
  ) {
    return {
      status: 'unsupported',
      reasonKind: 'conditional_or_ambiguous',
      messageZh: existing
        ? '带前置条件的约定不能直接生效，现行价格保持不变。'
        : '带前置条件的约定不能直接生效，仍按标准价计费。',
      messageEn: existing
        ? 'Conditional terms cannot be activated directly; current pricing remains unchanged.'
        : 'Conditional terms cannot be activated directly; standard pricing remains in effect.',
    };
  }

  if (
    /(?:上个月|上月|去年|之前是|以前是|last\s+month|last\s+year)/i.test(normalized) &&
    !/(?:本月|下月|下个月|现在|长期|至\s*\d{4}|this\s+month|next\s+month|ongoing)/i.test(normalized)
  ) {
    return {
      status: 'unsupported',
      reasonKind: 'past_only',
      messageZh: existing
        ? '历史时段表述不会修改当前或后续价格，现行价格保持不变。'
        : '历史时段表述不会创建当前优惠，仍按标准价计费。',
      messageEn: existing
        ? 'Historical statements do not change current or future pricing.'
        : 'Historical statements cannot create an active promotion; standard pricing remains in effect.',
    };
  }

  if (
    /(?:大约|大概|左右|可能|待定|不确定|暂定|七到八折|八到九折|[1-9](?:\.\d)?\s*(?:到|至|-|~)\s*[1-9](?:\.\d)?\s*折|\d{1,2}\s*%\s*(?:to|-|~)\s*\d{1,2}\s*%)/i.test(
      normalized,
    )
  ) {
    return {
      status: 'unsupported',
      reasonKind: 'conditional_or_ambiguous',
      messageZh: '请填写明确的约定价格或折扣，不要使用区间或模糊表述。',
      messageEn: 'Enter a definite agreed price or discount without ranges or estimates.',
    };
  }

  // BA1 .132/.134 (369): A past-ended statement across clauses ("八折，已于本月初结束",
  // "20% off ended earlier this month") NEVER creates a new active discount.
  const clauses = normalized
    .split(/[，,；;。\n]+/)
    .map(c => c.trim())
    .filter(Boolean);

  const anyPastEndedClause = clauses.some(c => segmentHasPastEndedStatement(c));
  const anyFutureOrCorrectionAfterPastEnded =
    anyPastEndedClause &&
    clauses.some(
      (c, idx) =>
        idx > clauses.findIndex(cl => segmentHasPastEndedStatement(cl)) &&
        !segmentHasPastEndedStatement(c) &&
        !segmentHasStandaloneCancellation(c) &&
        /(?:改为|改成|现按|现在|下月|下个月|本月|起|长期|now|instead|next\s+month)/i.test(c),
    );
  if (anyPastEndedClause && !anyFutureOrCorrectionAfterPastEnded) {
    return {
      status: 'no_op',
      messageZh: existing
        ? '这项历史优惠已结束，现行价格保持不变。'
        : '这项优惠已结束。当前按标准价计费，无需更改。',
      messageEn: existing
        ? 'That historical promotion has already ended; current pricing remains unchanged.'
        : 'This promotion has already ended. Standard pricing is in effect; no change is needed.',
    };
  }

  let anyNegationOrCancel = false;
  const negatedPercents: number[] = [];

  // Detect global scope modifiers stated anywhere in the agreement ("仅限输入", "输出按原价")
  const globalInputOnly =
    /(?:仅限输入|只限输入|仅输入|只对输入|input\s+only|only\s+input)/i.test(normalized) ||
    /(?:输出\s*(?:按原价|原价|不变|不打折|按标准价)|output\s+(?:at\s+standard|unchanged|list\s+price))/i.test(
      normalized,
    );
  const globalOutputOnly =
    /(?:仅限输出|只限输出|仅输出|只对输出|output\s+only|only\s+output)/i.test(normalized) ||
    /(?:输入\s*(?:按原价|原价|不变|不打折|按标准价)|input\s+(?:at\s+standard|unchanged|list\s+price))/i.test(
      normalized,
    );

  // Check explicit concrete directional unit prices ("输入 $0.80 输出 $1.60")
  const inputRateMatch = normalized.match(
    /(?:输入|input|prompt)\s*(?:价|单价)?\s*[:：]?\s*[$¥€]?\s*(\d+(?:\.\d{1,6})?)/i,
  );
  const outputRateMatch = normalized.match(
    /(?:输出|output|completion)\s*(?:价|单价)?\s*[:：]?\s*[$¥€]?\s*(\d+(?:\.\d{1,6})?)/i,
  );
  const mediaRateMatch = normalized.match(
    /(?:单价|每次|每张|unit\s*price|per\s*unit)\s*[:：]?\s*[$¥€]?\s*(\d+(?:\.\d{1,6})?)/i,
  );

  let pricingKind: 'percent' | 'directional_percent' | 'exact' | null = null;
  let uniformPercent: number | null = null;
  let promptPercent: number | null = null;
  let completionPercent: number | null = null;
  let directionScope: 'all' | 'input_only' | 'output_only' | 'split' = 'all';
  let exactSchedule: RetailSchedule | null = null;

  if (inputRateMatch || outputRateMatch || mediaRateMatch) {
    if (options.isBatch) {
      return {
        status: 'error',
        code: 'batch_exact_unsupported',
        messageZh: '批量设价请填写统一折扣（例如「本月八折」）；如需指定具体单价，请单独编辑对应模型。',
        messageEn: 'Use a uniform discount (e.g. "20% off this month") for batch pricing; edit individual models for exact unit prices.',
      };
    }
    const standard = options.standardSchedule;
    if (standard?.kind === 'text') {
      if (!inputRateMatch || !outputRateMatch) {
        return {
          status: 'error',
          code: 'incomplete_text_rates',
          messageZh: '请同时填写输入与输出单价（例如「输入 $0.80 输出 $1.60，本月有效」），或填写折扣。',
          messageEn: 'Specify both input and output prices (e.g. "input $0.80 output $1.60 this month"), or enter a discount.',
        };
      }
      let promptNanos: string;
      let completionNanos: string;
      try {
        promptNanos = amountToNanos(inputRateMatch[1], true);
        completionNanos = amountToNanos(outputRateMatch[1], true);
      } catch {
        return {
          status: 'error',
          code: 'invalid_price',
          messageZh: '请输入有效的非负输入与输出单价。',
          messageEn: 'Enter valid non-negative input and output prices.',
        };
      }
      if (
        BigInt(promptNanos) > BigInt(standard.prompt_rate) ||
        BigInt(completionNanos) > BigInt(standard.completion_rate)
      ) {
        return {
          status: 'error',
          code: 'above_standard',
          messageZh: '客户专属价不能高于平台标准售价。',
          messageEn: 'Customer-specific prices cannot exceed the platform standard price.',
        };
      }
      const inferred = inferCustomerDiscountPercent(standard, {
        ...standard,
        prompt_rate: promptNanos,
        completion_rate: completionNanos,
      });
      const baseScale = inferred !== null && inferred > 0 && inferred < 100 ? inferred : 100;
      const scaled = discountRetailSchedule(standard, baseScale);
      exactSchedule =
        scaled.kind === 'text'
          ? { ...scaled, prompt_rate: promptNanos, completion_rate: completionNanos }
          : standard;
      pricingKind = 'exact';
      uniformPercent = inferred !== null && inferred > 0 && inferred < 100 ? inferred : null;
    } else if (standard?.kind === 'media') {
      const m = mediaRateMatch ?? inputRateMatch ?? outputRateMatch;
      if (!m) {
        return {
          status: 'error',
          code: 'invalid_price',
          messageZh: '请输入有效的单价。',
          messageEn: 'Enter a valid unit price.',
        };
      }
      let amountUnits: string;
      try {
        amountUnits = mediaAmountUnits(m[1], standard.decimal_places);
      } catch {
        return {
          status: 'error',
          code: 'invalid_price',
          messageZh: '请输入有效的非负单价。',
          messageEn: 'Enter a valid non-negative unit price.',
        };
      }
      if (BigInt(amountUnits) > BigInt(standard.amount_units)) {
        return {
          status: 'error',
          code: 'above_standard',
          messageZh: '客户专属价不能高于平台标准售价。',
          messageEn: 'Customer-specific prices cannot exceed the platform standard price.',
        };
      }
      exactSchedule = { ...standard, amount_units: amountUnits };
      pricingKind = 'exact';
      uniformPercent = inferCustomerDiscountPercent(standard, exactSchedule);
    }
  } else {
    const inheritedDir: 'all' | 'input' | 'output' =
      globalInputOnly && !globalOutputOnly
        ? 'input'
        : globalOutputOnly && !globalInputOnly
          ? 'output'
          : 'all';

    for (let cIdx = 0; cIdx < clauses.length; cIdx += 1) {
      const clause = clauses[cIdx];
      const standaloneCancel = segmentHasStandaloneCancellation(clause);
      if (standaloneCancel) {
        anyNegationOrCancel = true;
      }
      const { hits, invalidRate } = extractSegmentDiscounts(clause, inheritedDir);
      if (invalidRate === 'above_standard') {
        return {
          status: 'error',
          code: 'above_standard',
          messageZh: '专属价需低于平台标准售价（1%–99.9%）。',
          messageEn: 'Customer-specific discount must be between 1% and 99.9% of standard price.',
        };
      }
      if (invalidRate === 'invalid_price') {
        return {
          status: 'error',
          code: 'invalid_price',
          messageZh: '折扣需在 0.1 折到 9.9 折之间。',
          messageEn: 'Discount must be between 1% and 99.9% of standard price.',
        };
      }
      // BA1 369: If a trailing clause is a standalone cancellation ("八折，已经取消" / "20% off, cancelled")
      // with no affirmative rate of its own, it cancels the earlier mentioned rate!
      if (standaloneCancel && hits.every(h => h.negated)) {
        if (uniformPercent !== null) negatedPercents.push(uniformPercent);
        if (promptPercent !== null) negatedPercents.push(promptPercent);
        if (completionPercent !== null) negatedPercents.push(completionPercent);
        uniformPercent = null;
        promptPercent = null;
        completionPercent = null;
      }
      for (const hit of hits) {
        if (hit.negated) {
          anyNegationOrCancel = true;
          negatedPercents.push(hit.percent);
          continue;
        }
        // Affirmative proposal or correction replaces any earlier proposal!
        if (hit.direction === 'input') {
          promptPercent = hit.percent;
        } else if (hit.direction === 'output') {
          completionPercent = hit.percent;
        } else {
          uniformPercent = hit.percent;
          promptPercent = null;
          completionPercent = null;
        }
      }
    }

    if (promptPercent !== null || completionPercent !== null) {
      if (options.isBatch) {
        return {
          status: 'error',
          code: 'batch_directional_unsupported',
          messageZh: '批量设价仅支持统一折扣；如需仅限输入或分方向折扣，请单独编辑对应模型。',
          messageEn: 'Batch pricing supports uniform discounts only; edit individual models for direction-specific discounts.',
        };
      }
      pricingKind = 'directional_percent';
      if (promptPercent !== null && completionPercent !== null) {
        directionScope = 'split';
      } else if (promptPercent !== null) {
        directionScope = 'input_only';
      } else {
        directionScope = 'output_only';
      }
      uniformPercent = promptPercent ?? completionPercent;
    } else if (uniformPercent !== null) {
      if (globalInputOnly && !globalOutputOnly) {
        if (options.isBatch) {
          return {
            status: 'error',
            code: 'batch_directional_unsupported',
            messageZh: '批量设价仅支持统一折扣；如需仅限输入折扣，请单独编辑对应模型。',
            messageEn: 'Batch pricing supports uniform discounts only; edit individual models for input-only discounts.',
          };
        }
        pricingKind = 'directional_percent';
        directionScope = 'input_only';
        promptPercent = uniformPercent;
      } else if (globalOutputOnly && !globalInputOnly) {
        if (options.isBatch) {
          return {
            status: 'error',
            code: 'batch_directional_unsupported',
            messageZh: '批量设价仅支持统一折扣；如需仅限输出折扣，请单独编辑对应模型。',
            messageEn: 'Batch pricing supports uniform discounts only; edit individual models for output-only discounts.',
          };
        }
        pricingKind = 'directional_percent';
        directionScope = 'output_only';
        completionPercent = uniformPercent;
      } else {
        pricingKind = 'percent';
        directionScope = 'all';
      }
    }
  }

  // AY1 359: Pure negation / cancellation with NO affirmative replacement rate!
  if (!pricingKind && anyNegationOrCancel) {
    const activeInferred =
      existing && options.standardSchedule
        ? inferCustomerDiscountPercent(options.standardSchedule, existing.schedule)
        : null;
    const matchesActive =
      existing !== null &&
      (negatedPercents.length === 0 ||
        (activeInferred !== null &&
          negatedPercents.some(p => Math.abs(p - activeInferred) <= 0.5)));

    if (!matchesActive) {
      const targetZh =
        negatedPercents.length > 0 ? formatZheOrPercent(negatedPercents[0], 'zh-CN') : '';
      const targetEn =
        negatedPercents.length > 0 ? formatZheOrPercent(negatedPercents[0], 'en') : '';
      return {
        status: 'no_op',
        messageZh: existing
          ? targetZh
            ? `当前没有生效中的${targetZh}优惠，现行价格保持不变。`
            : '当前约定保持不变。'
          : '这项优惠已结束。当前按标准价计费，无需更改。',
        messageEn: existing
          ? targetEn
            ? `There is no active ${targetEn} discount; current pricing remains unchanged.`
            : 'Current pricing remains unchanged.'
          : 'This promotion has already ended. Standard pricing is in effect; no change is needed.',
      };
    }

    return {
      status: 'restore_standard',
      messageZh: '下一次调用起按标准价计费，已产生的费用不变。',
      messageEn: 'Standard pricing applies from the next request. Already settled charges remain unchanged.',
    };
  }

  // --- 2. Parse validity / start / expiry boundary (AY1 362–363) ---
  // Strip negated-only clauses so their time tokens don't conflict with the affirmative clause,
  // unless the affirmative clause itself has no time token (e.g. "本月已取消...").
  const affirmativeText =
    clauses.filter(c => !segmentHasStandaloneCancellation(c) && !/^(?:不要|不是|并非|别用)/.test(c)).join(' ') ||
    normalized;
  const timeSource = affirmativeText.trim() || normalized;

  let effectiveFrom: number | null = null;
  let effectiveUntil: number | null = null;
  let validSeconds: number | null = null;
  let isFutureStart = false;
  let isOngoing = false;
  let reusedExistingExpiry = false;
  let periodKind: 'this_month' | 'next_month' | 'relative' | 'explicit_date' | 'ongoing' | 'reused' = 'explicit_date';
  let relativeDurationZh = '';
  let relativeDurationEn = '';

  const explicitYmdMatch = timeSource.match(
    /(?:至|到|截至|到期|有效至|until|through|to|ends?)?\s*(\d{4})\s*[-/年.]\s*(\d{1,2})\s*[-/月.]\s*(\d{1,2})\s*日?/i,
  );
  const explicitMdMatch = timeSource.match(
    /(?:至|到|截至|到期|有效至)\s*(\d{1,2})\s*月\s*(\d{1,2})\s*日/,
  );

  // Strip explicit dates before checking relative duration words so "2026年12月31日" never matches "12月"/"31日"!
  const withoutExplicitDates = timeSource
    .replace(/\d{4}\s*[-/年.]\s*\d{1,2}\s*[-/月.]\s*\d{1,2}\s*日?/g, ' ')
    .replace(/\d{1,2}\s*月\s*\d{1,2}\s*日/g, ' ');

  if (explicitYmdMatch) {
    const year = Number(explicitYmdMatch[1]);
    const month = Number(explicitYmdMatch[2]);
    const day = Number(explicitYmdMatch[3]);
    const checkDate = new Date(Date.UTC(year, month - 1, day, 0, 0, 0));
    const candidate = endOfUtcDay(year, month, day);
    if (
      month < 1 ||
      month > 12 ||
      day < 1 ||
      day > 31 ||
      checkDate.getUTCMonth() + 1 !== month ||
      checkDate.getUTCDate() !== day
    ) {
      return {
        status: 'error',
        code: 'past_date',
        messageZh: '请输入有效的结束日期。',
        messageEn: 'Enter a valid end date.',
      };
    }
    if (candidate <= nowSec) {
      return {
        status: 'error',
        code: 'past_date',
        messageZh: '结束日期必须晚于当前时间。',
        messageEn: 'End date must be in the future.',
      };
    }
    effectiveUntil = candidate;
    periodKind = 'explicit_date';
  } else if (explicitMdMatch) {
    const month = Number(explicitMdMatch[1]);
    const day = Number(explicitMdMatch[2]);
    let year = now.getUTCFullYear();
    let candidate = endOfUtcDay(year, month, day);
    if (candidate <= nowSec) {
      year += 1;
      candidate = endOfUtcDay(year, month, day);
    }
    effectiveUntil = candidate;
    periodKind = 'explicit_date';
  } else if (/(?:长期|永久|无期限|ongoing|indefinite|no\s*expiry|no\s*end\s*date)/i.test(withoutExplicitDates)) {
    effectiveUntil = ONGOING_UNTIL_EPOCH;
    isOngoing = true;
    periodKind = 'ongoing';
    if (/(?:下个月起|下月起|次月起|starting\s+next\s+month|from\s+next\s+month)/i.test(withoutExplicitDates)) {
      effectiveFrom = startOfUtcMonth(now.getUTCFullYear(), now.getUTCMonth() + 2);
      isFutureStart = true;
    }
  } else if (/(?:下个月底|下月底|次月底|end\s+of\s+next\s+month)/i.test(withoutExplicitDates)) {
    effectiveUntil = endOfUtcMonth(now.getUTCFullYear(), now.getUTCMonth() + 2);
    periodKind = 'explicit_date';
  } else if (
    /(?:下个月|下月|次月|next\s+month)/i.test(withoutExplicitDates) &&
    !/(?:下个月起|下月起|次月起|starting\s+next\s+month|from\s+next\s+month)/i.test(withoutExplicitDates)
  ) {
    // AY1 .134 (363): "下月八折" -> exact next calendar month in UTC, current month unchanged!
    effectiveFrom = startOfUtcMonth(now.getUTCFullYear(), now.getUTCMonth() + 2);
    effectiveUntil = endOfUtcMonth(now.getUTCFullYear(), now.getUTCMonth() + 2);
    isFutureStart = true;
    periodKind = 'next_month';
  } else if (/(?:本月|当月|这个月|月底|this\s+month|end\s+of\s+(?:the\s+)?month)/i.test(withoutExplicitDates)) {
    effectiveUntil = endOfUtcMonth(now.getUTCFullYear(), now.getUTCMonth() + 1);
    periodKind = 'this_month';
  } else if (/(?:本季度|本季|这季度|this\s+quarter|end\s+of\s+quarter)/i.test(withoutExplicitDates)) {
    const qEndMonth = (Math.floor(now.getUTCMonth() / 3) + 1) * 3;
    effectiveUntil = endOfUtcMonth(now.getUTCFullYear(), qEndMonth);
    periodKind = 'explicit_date';
  } else if (/(?:今年|年底|this\s+year|end\s+of\s+(?:the\s+)?year)/i.test(withoutExplicitDates)) {
    effectiveUntil = endOfUtcDay(now.getUTCFullYear(), 12, 31);
    periodKind = 'explicit_date';
  } else if (/(?:半年|6\s*months?)/i.test(withoutExplicitDates)) {
    validSeconds = 180 * 86_400;
    effectiveUntil = nowSec + validSeconds;
    periodKind = 'relative';
    relativeDurationZh = '半年';
    relativeDurationEn = '6 months';
  } else {
    // AY1 .134 (362): Support ordinary durations WITH or WITHOUT spaces ("九折 90 天", "90天", "90 days").
    // NEVER put `\b` after CJK units (`天`/`日`/`月`/`年`) because CJK chars are non-word in JS regex!
    const daysMatch =
      withoutExplicitDates.match(/(\d+|[一二两兩三四五六七八九十])\s*(?:天|日)/) ??
      withoutExplicitDates.match(/(\d+)\s*days?\b/i);
    const monthsMatch =
      withoutExplicitDates.match(/(\d+|[一二两兩三四五六七八九十])\s*个\s*月/) ??
      withoutExplicitDates.match(/(\d+)\s*months?\b/i);
    const yearsMatch =
      withoutExplicitDates.match(/(\d+|[一二两兩三四五六七八九十])\s*年/) ??
      withoutExplicitDates.match(/(\d+)\s*years?\b/i);

    if (daysMatch) {
      const count = parseZhSmallInt(daysMatch[1]);
      if (count && count >= 1 && count <= 3650) {
        validSeconds = Math.round(count * 86_400);
        effectiveUntil = nowSec + validSeconds;
        periodKind = 'relative';
        relativeDurationZh = `${count} 天`;
        relativeDurationEn = count === 1 ? '1 day' : `${count} days`;
      }
    } else if (monthsMatch) {
      const count = parseZhSmallInt(monthsMatch[1]);
      if (count && count >= 1 && count <= 120) {
        const d = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() + count, now.getUTCDate(), 23, 59, 59));
        effectiveUntil = Math.floor(d.getTime() / 1000);
        validSeconds = Math.max(86_400, effectiveUntil - nowSec);
        periodKind = 'relative';
        relativeDurationZh = `${count} 个月`;
        relativeDurationEn = count === 1 ? '1 month' : `${count} months`;
      }
    } else if (yearsMatch) {
      const count = parseZhSmallInt(yearsMatch[1]);
      if (count && count >= 1 && count <= 20) {
        const d = new Date(Date.UTC(now.getUTCFullYear() + count, now.getUTCMonth(), now.getUTCDate(), 23, 59, 59));
        effectiveUntil = Math.floor(d.getTime() / 1000);
        validSeconds = Math.max(86_400, effectiveUntil - nowSec);
        periodKind = 'relative';
        relativeDurationZh = `${count} 年`;
        relativeDurationEn = count === 1 ? '1 year' : `${count} years`;
      }
    }
  }

  // On edit of an existing promotion:
  // - If user only edited the duration, reuse existing schedule.
  // - If user only edited the price, reuse existing exact effective_until.
  if (!pricingKind && existing && effectiveUntil !== null) {
    pricingKind = 'exact';
    exactSchedule = existing.schedule;
    uniformPercent = options.standardSchedule
      ? inferCustomerDiscountPercent(options.standardSchedule, existing.schedule)
      : null;
  }

  if (!pricingKind) {
    return {
      status: 'error',
      code: 'missing_price',
      messageZh: '请填写约定的价格或折扣（例如「本月八折」或「输入 $0.80 输出 $1.60，本月有效」）。',
      messageEn: 'Enter the agreed price or discount (e.g. "20% off this month" or "input $0.80 output $1.60 this month").',
    };
  }

  if (effectiveUntil === null) {
    if (existing && /^\d+$/.test(existing.effective_until)) {
      effectiveUntil = Number(existing.effective_until);
      isOngoing = isOngoingEpoch(effectiveUntil);
      reusedExistingExpiry = true;
      periodKind = isOngoing ? 'ongoing' : 'reused';
    } else {
      return {
        status: 'error',
        code: 'missing_duration',
        messageZh: '请补充有效期（例如「本月」「90 天」「至 2026-12-31」或「长期」）。',
        messageEn: 'Specify the agreed duration (e.g. "this month", "90 days", "until 2026-12-31", or "ongoing").',
      };
    }
  }

  // Compute concrete schedule for single-model context
  let resolvedSchedule: RetailSchedule | null = null;
  if (pricingKind === 'exact') {
    resolvedSchedule = exactSchedule;
  } else if (pricingKind === 'directional_percent' && options.standardSchedule) {
    resolvedSchedule = discountRetailScheduleByDirection(options.standardSchedule, {
      promptPercent,
      completionPercent,
    });
  } else if (pricingKind === 'percent' && options.standardSchedule && uniformPercent !== null) {
    resolvedSchedule = discountRetailSchedule(options.standardSchedule, uniformPercent);
  }

  // Never restart a relative duration or allow saving when the edit makes no effective change!
  const existingUntilNum =
    existing && /^\d+$/.test(existing.effective_until) ? Number(existing.effective_until) : null;
  const existingFromNum =
    existing && /^\d+$/.test(existing.effective_from) ? Number(existing.effective_from) : null;
  const sameReasonText = existing ? existing.reason.trim().toLowerCase() === lower : false;
  const sameSchedule =
    existing && resolvedSchedule ? schedulesEqual(resolvedSchedule, existing.schedule) : false;
  const sameStart =
    !isFutureStart ||
    (existingFromNum !== null && effectiveFrom !== null && Math.abs(effectiveFrom - existingFromNum) <= 60);
  const sameExpiry =
    existingUntilNum !== null &&
    (reusedExistingExpiry || Math.abs(effectiveUntil - existingUntilNum) <= 86_400);
  const unchanged = Boolean(existing && sameSchedule && sameStart && (sameExpiry || sameReasonText));

  if (existing && sameReasonText && existingUntilNum !== null) {
    effectiveUntil = existingUntilNum;
    isOngoing = isOngoingEpoch(existingUntilNum);
    reusedExistingExpiry = true;
    validSeconds = null;
  }

  // Build crisp read-back headline, footnote, and confirmation label matching AY1 358, 360, 362, 363!
  const rateLabelZh =
    directionScope === 'input_only' && promptPercent !== null
      ? `仅输入${formatZheOrPercent(promptPercent, 'zh-CN')}`
      : directionScope === 'output_only' && completionPercent !== null
        ? `仅输出${formatZheOrPercent(completionPercent, 'zh-CN')}`
        : directionScope === 'split' && promptPercent !== null && completionPercent !== null
          ? `输入${formatZheOrPercent(promptPercent, 'zh-CN')} · 输出${formatZheOrPercent(completionPercent, 'zh-CN')}`
          : uniformPercent !== null
            ? formatZheOrPercent(uniformPercent, 'zh-CN')
            : '专属价';
  const rateLabelEn =
    directionScope === 'input_only' && promptPercent !== null
      ? `Input only ${formatZheOrPercent(promptPercent, 'en')}`
      : directionScope === 'output_only' && completionPercent !== null
        ? `Output only ${formatZheOrPercent(completionPercent, 'en')}`
        : directionScope === 'split' && promptPercent !== null && completionPercent !== null
          ? `Input ${formatZheOrPercent(promptPercent, 'en')} · Output ${formatZheOrPercent(completionPercent, 'en')}`
          : uniformPercent !== null
            ? formatZheOrPercent(uniformPercent, 'en')
            : 'Custom price';

  let summaryHeadlineZh: string;
  let summaryHeadlineEn: string;
  let footnoteZh: string;
  let footnoteEn: string;
  let confirmLabelZh = existing ? '确认修改' : '确认设价';
  let confirmLabelEn = existing ? 'Confirm edit' : 'Confirm price';

  if (periodKind === 'next_month' && effectiveFrom !== null) {
    const rangeZh = formatUtcIntervalRange(effectiveFrom, effectiveUntil, 'zh-CN');
    const rangeEn = formatUtcIntervalRange(effectiveFrom, effectiveUntil, 'en');
    summaryHeadlineZh = `${rangeZh}${rateLabelZh} · 本月价格不变`;
    summaryHeadlineEn = `${rateLabelEn} for ${rangeEn} · current month unchanged`;
    footnoteZh = '按 UTC 切换。到期自动恢复标准价。';
    footnoteEn = 'Switches automatically in UTC. Returns to standard pricing after expiry.';
    confirmLabelZh = '确认下月生效';
    confirmLabelEn = 'Confirm next month';
  } else if (periodKind === 'this_month') {
    const endZh = formatUtcEndMonthDay(effectiveUntil, 'zh-CN', now);
    const endEn = formatUtcEndMonthDay(effectiveUntil, 'en', now);
    summaryHeadlineZh = `本月${rateLabelZh} · ${endZh}结束`;
    summaryHeadlineEn = `${rateLabelEn} this month · ends ${endEn}`;
    footnoteZh = '从下一次调用起生效，按 UTC 计算。到期自动恢复标准价。';
    footnoteEn = 'Applies from the next request (UTC). Returns to standard pricing after expiry.';
  } else if (periodKind === 'relative') {
    summaryHeadlineZh = `${rateLabelZh} · 从生效时起持续 ${relativeDurationZh}`;
    summaryHeadlineEn = `${rateLabelEn} · lasts ${relativeDurationEn} from activation`;
    footnoteZh = '下一次调用按新价计费。到期自动恢复标准价。';
    footnoteEn = 'Applies from the next request. Returns to standard pricing after expiry.';
  } else if (isOngoing) {
    summaryHeadlineZh = isFutureStart && effectiveFrom !== null
      ? `${formatUtcMonthDay(effectiveFrom, 'zh-CN', now)}起长期${rateLabelZh}`
      : `长期${rateLabelZh}`;
    summaryHeadlineEn = isFutureStart && effectiveFrom !== null
      ? `${rateLabelEn} ongoing from ${formatUtcMonthDay(effectiveFrom, 'en', now)}`
      : `${rateLabelEn} · ongoing`;
    footnoteZh = isFutureStart
      ? '按 UTC 切换，变更前持续生效。'
      : '下一次调用起长期生效，已产生的费用不变。';
    footnoteEn = isFutureStart
      ? 'Switches automatically in UTC and continues until changed.'
      : 'Applies from the next request and remains ongoing until changed.';
  } else {
    const endZh = formatUtcEndMonthDay(effectiveUntil, 'zh-CN', now);
    const endEn = formatUtcEndMonthDay(effectiveUntil, 'en', now);
    summaryHeadlineZh = `${rateLabelZh} · ${endZh}结束`;
    summaryHeadlineEn = `${rateLabelEn} · ends ${endEn}`;
    footnoteZh = '从下一次调用起生效，按 UTC 计算。到期自动恢复标准价。';
    footnoteEn = 'Applies from the next request (UTC). Returns to standard pricing after expiry.';
  }

  return {
    status: 'ready',
    pricingKind,
    discountPercent: uniformPercent,
    promptDiscountPercent: promptPercent,
    completionDiscountPercent: completionPercent,
    directionScope,
    schedule: resolvedSchedule,
    effectiveFrom,
    effectiveUntil,
    validSeconds,
    isFutureStart,
    isOngoing,
    reusedExistingExpiry,
    unchanged,
    summaryHeadlineZh,
    summaryHeadlineEn,
    footnoteZh,
    footnoteEn,
    confirmLabelZh,
    confirmLabelEn,
    reason: raw,
  };
}

/** Reconstruct initial edit text from an existing active promotion without inventing defaults. */
export function initialEditAgreementText(
  row: CustomerModelPriceRow,
  locale: Locale,
): string {
  const promo = row.active_promotion;
  if (!promo) return '';
  const trimmedReason = promo.reason?.trim() ?? '';
  if (
    trimmedReason &&
    !/^Customer (?:price|discount)/i.test(trimmedReason) &&
    !/^Custom customer price$/i.test(trimmedReason)
  ) {
    const check = parseCustomerPriceAgreement(trimmedReason, {
      standardSchedule: row.standard_schedule,
      existingPromotion: promo,
    });
    if (check.status === 'ready') {
      return trimmedReason;
    }
  }
  const pct = inferCustomerDiscountPercent(row.standard_schedule, promo.schedule);
  const untilNum = Number(promo.effective_until);
  const ongoing = isOngoingEpoch(untilNum);
  const expiryStr = ongoing
    ? locale === 'zh-CN'
      ? '长期'
      : 'ongoing'
    : Number.isFinite(untilNum)
      ? (() => {
          const d = new Date(inclusiveEndForDisplay(untilNum) * 1000);
          const iso = `${d.getUTCFullYear()}-${String(d.getUTCMonth() + 1).padStart(2, '0')}-${String(d.getUTCDate()).padStart(2, '0')}`;
          return locale === 'zh-CN' ? `至 ${iso}` : `until ${iso}`;
        })()
      : '';
  if (pct !== null && pct > 0 && pct < 100) {
    if (locale === 'zh-CN') {
      return ongoing ? `长期${formatZheOrPercent(pct, 'zh-CN')}` : `${formatZheOrPercent(pct, 'zh-CN')} ${expiryStr}`.trim();
    }
    return `${formatZheOrPercent(pct, 'en')} ${expiryStr}`.trim();
  }
  if (promo.schedule.kind === 'text') {
    const inp = amountFromNanos(promo.schedule.prompt_rate);
    const out = amountFromNanos(promo.schedule.completion_rate);
    return locale === 'zh-CN'
      ? `输入 $${inp} 输出 $${out} ${expiryStr}`.trim()
      : `input $${inp} output $${out} ${expiryStr}`.trim();
  }
  return '';
}

/** Load platform standard prices paired with this customer's active discounts and org name in 1 request. */
export async function loadCustomerPricingSnapshot(
  token: string,
  organizationId: string,
  signal?: AbortSignal,
): Promise<CustomerPricingSnapshot> {
  const path = `/api/v1/admin/customers/${encodeURIComponent(organizationId)}/pricing`;
  const payload = await request<CustomerPricingPayload>(token, path, 'GET', undefined, signal);
  return {
    organization_id: payload.data?.organization_id ?? organizationId,
    organization_name: payload.data?.organization_name ?? '',
    as_of: payload.data?.as_of ?? '',
    items: Array.isArray(payload.data?.items) ? payload.data.items : [],
  };
}

/** Load all platform standard prices paired with this customer's active discounts in 1 request. */
export async function loadCustomerPricingRows(
  token: string,
  organizationId: string,
  signal?: AbortSignal,
): Promise<CustomerModelPriceRow[]> {
  const snap = await loadCustomerPricingSnapshot(token, organizationId, signal);
  return snap.items;
}

/** Atomically update or reset 1 or more models' customer-specific pricing in 1 request. */
export async function setCustomerPricingBatch(
  token: string,
  organizationId: string,
  items: CustomerPricingUpdateItem[],
): Promise<void> {
  const path = `/api/v1/admin/customers/${encodeURIComponent(organizationId)}/pricing`;
  await request(token, path, 'PUT', { items });
}

/** Reset one model's active customer-specific discount or cancel one exact scheduled promotion (BA1 .136). */
export async function resetCustomerModelDiscount(
  token: string,
  organizationId: string,
  priceId: string,
  expectedVersion?: number,
  options?: { promotionId?: string; requireScheduled?: boolean },
): Promise<void> {
  const params = new URLSearchParams();
  if (typeof expectedVersion === 'number' && Number.isFinite(expectedVersion)) {
    params.set('expected_version', String(expectedVersion));
  }
  if (options?.promotionId) {
    params.set('promotion_id', options.promotionId);
  }
  if (options?.requireScheduled) {
    params.set('require_scheduled', 'true');
  }
  const qs = params.toString() ? `?${params.toString()}` : '';
  const path = `/api/v1/admin/customers/${encodeURIComponent(organizationId)}/pricing/${encodeURIComponent(priceId)}${qs}`;
  await request(token, path, 'DELETE');
}
