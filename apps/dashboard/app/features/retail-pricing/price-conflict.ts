import type { ContextPriceTier, RetailPriceRecord, RetailSchedule } from '@niu-io/sdk/admin';
import { amountFromNanos, amountToNanos, formatStatementMoney } from '@/lib/money';
import { compactMediaAmount, mediaAmountUnits, mediaQuantity, mediaQuantityInput } from '@/lib/media-price';
import { formatLocalizedMessage, translateUI, type Locale } from '@/shell/ui-locale';
import { computeTextScheduleChanges } from './price-impact';
import { categories, checkedRates, checkedTiers, ratesFrom, type RateKey, type Rates, type TextSchedule, type Tier } from './text-terms';

export type MediaSchedule = Extract<RetailSchedule, { kind: 'media' }>;

function sameOptionalBigInt(a: string | null | undefined, b: string | null | undefined): boolean {
  if (a == null && b == null) return true;
  if (a == null || b == null) return false;
  return BigInt(a) === BigInt(b);
}

export function sameContextTiers(
  a: ReadonlyArray<ContextPriceTier>,
  b: ReadonlyArray<ContextPriceTier>,
): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (BigInt(a[i].minimum_input_tokens) !== BigInt(b[i].minimum_input_tokens)) return false;
    if (BigInt(a[i].prompt_rate) !== BigInt(b[i].prompt_rate)) return false;
    if (BigInt(a[i].completion_rate) !== BigInt(b[i].completion_rate)) return false;
    if (!sameOptionalBigInt(a[i].cached_prompt_rate, b[i].cached_prompt_rate)) return false;
    if (!sameOptionalBigInt(a[i].cache_write_prompt_rate, b[i].cache_write_prompt_rate)) return false;
    if (!sameOptionalBigInt(a[i].reasoning_completion_rate, b[i].reasoning_completion_rate)) return false;
  }
  return true;
}

function parseOptionalRateNanos(key: RateKey, raw: string): { ok: true; value: string | null } | { ok: false } {
  const trimmed = raw.trim();
  if (!trimmed) {
    if (key === 'prompt_rate' || key === 'completion_rate') return { ok: false };
    return { ok: true, value: null };
  }
  try {
    return { ok: true, value: amountToNanos(trimmed, true) };
  } catch {
    return { ok: false };
  }
}

function parseRequiredNanos(raw: string): { ok: true; value: string } | { ok: false } {
  try {
    return { ok: true, value: amountToNanos(raw, true) };
  } catch {
    return { ok: false };
  }
}

function tiersToFormState(tiers: ReadonlyArray<ContextPriceTier>): Tier[] {
  return tiers.map(tier => ({
    minimum_input_tokens: tier.minimum_input_tokens,
    rates: ratesFrom(tier),
  }));
}

/**
 * BU1 (446): Concise localized summary of what changed on the server so the
 * operator immediately sees the new active baseline and knows their draft was
 * not published.
 */
export function summarizeTextServerUpdate(
  oldSchedule: TextSchedule | null,
  newSchedule: TextSchedule,
  currency: string,
  locale: Locale,
): string {
  if (!oldSchedule) {
    return translateUI('Current price has been updated. Your changes have not been published.', locale);
  }
  const changed: Array<{ key: string; value: string }> = [];
  const inputFallback = translateUI('Standard input rate', locale);
  const outputFallback = translateUI('Standard output rate', locale);

  if (BigInt(oldSchedule.prompt_rate) !== BigInt(newSchedule.prompt_rate)) {
    changed.push({
      key: 'prompt_rate',
      value: formatStatementMoney(newSchedule.prompt_rate, currency),
    });
  }
  if (BigInt(oldSchedule.completion_rate) !== BigInt(newSchedule.completion_rate)) {
    changed.push({
      key: 'completion_rate',
      value: formatStatementMoney(newSchedule.completion_rate, currency),
    });
  }
  if (!sameOptionalBigInt(oldSchedule.cached_prompt_rate, newSchedule.cached_prompt_rate)) {
    changed.push({
      key: 'cached_prompt_rate',
      value:
        newSchedule.cached_prompt_rate == null
          ? inputFallback
          : formatStatementMoney(newSchedule.cached_prompt_rate, currency),
    });
  }
  if (!sameOptionalBigInt(oldSchedule.cache_write_prompt_rate, newSchedule.cache_write_prompt_rate)) {
    changed.push({
      key: 'cache_write_prompt_rate',
      value:
        newSchedule.cache_write_prompt_rate == null
          ? inputFallback
          : formatStatementMoney(newSchedule.cache_write_prompt_rate, currency),
    });
  }
  if (
    !sameOptionalBigInt(
      oldSchedule.reasoning_completion_rate,
      newSchedule.reasoning_completion_rate,
    )
  ) {
    changed.push({
      key: 'reasoning_completion_rate',
      value:
        newSchedule.reasoning_completion_rate == null
          ? outputFallback
          : formatStatementMoney(newSchedule.reasoning_completion_rate, currency),
    });
  }
  if (BigInt(oldSchedule.request_fee_nanos) !== BigInt(newSchedule.request_fee_nanos)) {
    changed.push({
      key: 'request_fee_nanos',
      value: formatStatementMoney(newSchedule.request_fee_nanos, currency),
    });
  }
  if (BigInt(oldSchedule.minimum_charge_nanos) !== BigInt(newSchedule.minimum_charge_nanos)) {
    changed.push({
      key: 'minimum_charge_nanos',
      value: formatStatementMoney(newSchedule.minimum_charge_nanos, currency),
    });
  }
  if (!sameContextTiers(oldSchedule.context_tiers, newSchedule.context_tiers)) {
    changed.push({ key: 'context_tiers', value: '' });
  }

  if (changed.length === 1) {
    const only = changed[0];
    switch (only.key) {
      case 'prompt_rate':
        return formatLocalizedMessage(
          'Input rate is now {0}. Your changes have not been published.',
          [only.value],
          locale,
        );
      case 'completion_rate':
        return formatLocalizedMessage(
          'Output rate is now {0}. Your changes have not been published.',
          [only.value],
          locale,
        );
      case 'cached_prompt_rate':
        return formatLocalizedMessage(
          'Cache read rate is now {0}. Your changes have not been published.',
          [only.value],
          locale,
        );
      case 'cache_write_prompt_rate':
        return formatLocalizedMessage(
          'Cache write rate is now {0}. Your changes have not been published.',
          [only.value],
          locale,
        );
      case 'reasoning_completion_rate':
        return formatLocalizedMessage(
          'Reasoning rate is now {0}. Your changes have not been published.',
          [only.value],
          locale,
        );
      case 'request_fee_nanos':
        return formatLocalizedMessage(
          'Request fee is now {0}. Your changes have not been published.',
          [only.value],
          locale,
        );
      case 'minimum_charge_nanos':
        return formatLocalizedMessage(
          'Minimum charge is now {0}. Your changes have not been published.',
          [only.value],
          locale,
        );
      default:
        break;
    }
  }
  return translateUI('Current price has been updated. Your changes have not been published.', locale);
}

export type TextConflictReconciliation =
  | {
      status: 'incompatible';
      reason: 'missing' | 'identity_changed' | 'scope_changed';
    }
  | {
      status: 'already_effective';
      latestRecord: RetailPriceRecord;
      rebasedRates: Rates;
      rebasedFee: string;
      rebasedMinimum: string;
      rebasedTiers: Tier[];
    }
  | {
      status: 'divergent';
      latestRecord: RetailPriceRecord;
      rebasedRates: Rates;
      rebasedFee: string;
      rebasedMinimum: string;
      rebasedTiers: Tier[];
      incompatibleTiers: boolean;
      notice: string;
    };

/**
 * BU1 (446–447): Three-way rebase for a standard text price draft after an
 * optimistic-concurrency conflict (HTTP 409).
 * - Revalidates price identity, model alias, currency, and schedule kind.
 * - Preserves only edits attributable to this draft and adopts untouched fields
 *   (including hidden billing terms) from the current server version.
 * - Never invents unit conversions or merges incompatible context tiers.
 * - Detects when the desired target schedule is already effective on the server.
 */
export function reconcileTextPriceConflict(params: {
  previousBaseline: RetailPriceRecord | null;
  latestRecord: RetailPriceRecord | null;
  expectedIdentity: { model_alias: string; currency: string };
  draft: { rates: Rates; fee: string; minimum: string; tiers: Tier[] };
  locale: Locale;
}): TextConflictReconciliation {
  const { previousBaseline, latestRecord, expectedIdentity, draft, locale } = params;
  if (!latestRecord) {
    return { status: 'incompatible', reason: 'missing' };
  }
  if (
    latestRecord.schedule.kind !== 'text' ||
    latestRecord.model_alias !== expectedIdentity.model_alias ||
    latestRecord.currency !== expectedIdentity.currency
  ) {
    return { status: 'incompatible', reason: 'scope_changed' };
  }
  if (previousBaseline && latestRecord.price_id !== previousBaseline.price_id) {
    return { status: 'incompatible', reason: 'identity_changed' };
  }

  const oldSchedule =
    previousBaseline?.schedule.kind === 'text' ? previousBaseline.schedule : null;
  const newSchedule = latestRecord.schedule;
  const serverRates = ratesFrom(newSchedule);
  const rebasedRates: Rates = { ...serverRates };

  for (const [field] of categories) {
    const rawDraft = draft.rates[field];
    if (!oldSchedule) {
      // First-time publication race: keep user-supplied values, adopt server values for omitted optional fields.
      if (rawDraft.trim() !== '') {
        rebasedRates[field] = rawDraft;
      }
      continue;
    }
    const parsedDraft = parseOptionalRateNanos(field, rawDraft);
    const oldValue = oldSchedule[field] ?? null;
    if (!parsedDraft.ok) {
      // Preserve invalid user input so the user never loses text.
      rebasedRates[field] = rawDraft;
    } else if (!sameOptionalBigInt(parsedDraft.value, oldValue)) {
      // Attributable edit from this draft -> preserve verbatim.
      rebasedRates[field] = rawDraft;
    } else {
      // Untouched in this draft -> adopt the current server value (including hidden rates).
      rebasedRates[field] = serverRates[field];
    }
  }

  const rebasedFee = (() => {
    const oldFee = oldSchedule?.request_fee_nanos ?? '0';
    const parsed = parseRequiredNanos(draft.fee);
    if (!parsed.ok) return draft.fee;
    if (BigInt(parsed.value) !== BigInt(oldFee)) return draft.fee;
    return amountFromNanos(newSchedule.request_fee_nanos);
  })();

  const rebasedMinimum = (() => {
    const oldMinimum = oldSchedule?.minimum_charge_nanos ?? '0';
    const parsed = parseRequiredNanos(draft.minimum);
    if (!parsed.ok) return draft.minimum;
    if (BigInt(parsed.value) !== BigInt(oldMinimum)) return draft.minimum;
    return amountFromNanos(newSchedule.minimum_charge_nanos);
  })();

  let draftParsedTiers: ContextPriceTier[] | null = null;
  try {
    draftParsedTiers = checkedTiers(draft.tiers);
  } catch {
    draftParsedTiers = null;
  }

  const oldTiers = oldSchedule?.context_tiers ?? [];
  const draftTouchedTiers =
    draftParsedTiers == null ? true : !sameContextTiers(draftParsedTiers, oldTiers);
  const serverTouchedTiers = !sameContextTiers(newSchedule.context_tiers, oldTiers);

  let rebasedTiers: Tier[];
  let incompatibleTiers = false;
  if (!draftTouchedTiers) {
    rebasedTiers = tiersToFormState(newSchedule.context_tiers);
  } else if (!serverTouchedTiers) {
    rebasedTiers = draft.tiers;
  } else if (draftParsedTiers != null && sameContextTiers(draftParsedTiers, newSchedule.context_tiers)) {
    rebasedTiers = tiersToFormState(newSchedule.context_tiers);
  } else {
    // Both sides changed context tiers differently — never invent a tier merge!
    rebasedTiers = draft.tiers;
    incompatibleTiers = true;
  }

  let rebasedSchedule: TextSchedule | null = null;
  try {
    rebasedSchedule = {
      kind: 'text',
      ...checkedRates(rebasedRates),
      request_fee_nanos: amountToNanos(rebasedFee, true),
      minimum_charge_nanos: amountToNanos(rebasedMinimum, true),
      context_tiers: checkedTiers(rebasedTiers),
    };
  } catch {
    rebasedSchedule = null;
  }

  if (
    !incompatibleTiers &&
    rebasedSchedule != null &&
    computeTextScheduleChanges(newSchedule, rebasedSchedule, latestRecord.currency, locale).length === 0
  ) {
    return {
      status: 'already_effective',
      latestRecord,
      rebasedRates,
      rebasedFee,
      rebasedMinimum,
      rebasedTiers,
    };
  }

  return {
    status: 'divergent',
    latestRecord,
    rebasedRates,
    rebasedFee,
    rebasedMinimum,
    rebasedTiers,
    incompatibleTiers,
    notice: summarizeTextServerUpdate(oldSchedule, newSchedule, latestRecord.currency, locale),
  };
}

function sameMediaAmount(
  aUnits: string,
  aPlaces: number,
  bUnits: string,
  bPlaces: number,
): boolean {
  const aScale = 10n ** BigInt(Math.max(0, bPlaces - aPlaces));
  const bScale = 10n ** BigInt(Math.max(0, aPlaces - bPlaces));
  return BigInt(aUnits) * aScale === BigInt(bUnits) * bScale;
}

function sameRational(
  a: { numerator: string; denominator: string },
  b: { numerator: string; denominator: string },
): boolean {
  return (
    BigInt(a.numerator) * BigInt(b.denominator) ===
    BigInt(b.numerator) * BigInt(a.denominator)
  );
}

function sameMediaDimensions(
  a: MediaSchedule['dimensions'],
  b: MediaSchedule['dimensions'],
): boolean {
  return (
    a.model === b.model &&
    a.channel === b.channel &&
    a.resolution === b.resolution &&
    a.reference_video === b.reference_video
  );
}

export type MediaConflictReconciliation =
  | {
      status: 'incompatible';
      reason: 'missing' | 'identity_changed' | 'scope_changed';
    }
  | {
      status: 'already_effective';
      latestRecord: RetailPriceRecord;
      rebasedPrice: string;
      rebasedPer: string;
      rebasedMinimum: string;
    }
  | {
      status: 'divergent';
      latestRecord: RetailPriceRecord;
      rebasedPrice: string;
      rebasedPer: string;
      rebasedMinimum: string;
      notice: string;
    };

/**
 * BU1 (446–447): Three-way rebase for a standard media price draft after HTTP 409.
 * Revalidates exact dimensions, meter, currency, and rounding rule before keeping
 * draft edits and adopting untouched server fields.
 */
export function reconcileMediaPriceConflict(params: {
  previousBaseline: RetailPriceRecord | null;
  latestRecord: RetailPriceRecord | null;
  expectedIdentity: {
    model_alias: string;
    currency: string;
    dimensions: MediaSchedule['dimensions'];
    meter: string;
    rounding: MediaSchedule['rounding'];
  };
  draft: { price: string; per: string; minimum: string };
  locale: Locale;
}): MediaConflictReconciliation {
  const { previousBaseline, latestRecord, expectedIdentity, draft, locale } = params;
  if (!latestRecord) {
    return { status: 'incompatible', reason: 'missing' };
  }
  if (
    latestRecord.schedule.kind !== 'media' ||
    latestRecord.model_alias !== expectedIdentity.model_alias ||
    latestRecord.currency !== expectedIdentity.currency ||
    latestRecord.schedule.meter !== expectedIdentity.meter ||
    latestRecord.schedule.rounding !== expectedIdentity.rounding ||
    !sameMediaDimensions(latestRecord.schedule.dimensions, expectedIdentity.dimensions)
  ) {
    return { status: 'incompatible', reason: 'scope_changed' };
  }
  if (previousBaseline && latestRecord.price_id !== previousBaseline.price_id) {
    return { status: 'incompatible', reason: 'identity_changed' };
  }

  const oldSchedule =
    previousBaseline?.schedule.kind === 'media' ? previousBaseline.schedule : null;
  const newSchedule = latestRecord.schedule;
  const serverPriceStr = compactMediaAmount(newSchedule.amount_units, newSchedule.decimal_places);
  const serverPerStr = mediaQuantityInput(newSchedule.per_quantity);
  const serverMinStr = mediaQuantityInput(newSchedule.minimum_quantity);

  const fraction = /^\d+(?:\.(\d+))?$/.exec(draft.price.trim())?.[1]?.replace(/0+$/, '') ?? '';
  const draftPlaces = Math.min(9, Math.max(oldSchedule?.decimal_places ?? 9, fraction.length));

  const rebasedPrice = (() => {
    if (!oldSchedule) return draft.price.trim() ? draft.price : serverPriceStr;
    try {
      const units = mediaAmountUnits(draft.price, draftPlaces);
      if (sameMediaAmount(units, draftPlaces, oldSchedule.amount_units, oldSchedule.decimal_places)) {
        return serverPriceStr;
      }
      return draft.price;
    } catch {
      return draft.price;
    }
  })();

  const rebasedPer = (() => {
    if (!oldSchedule) return draft.per.trim() ? draft.per : serverPerStr;
    try {
      const qty = mediaQuantity(draft.per, false);
      if (sameRational(qty, oldSchedule.per_quantity)) {
        return serverPerStr;
      }
      return draft.per;
    } catch {
      return draft.per;
    }
  })();

  const rebasedMinimum = (() => {
    if (!oldSchedule) return draft.minimum.trim() ? draft.minimum : serverMinStr;
    try {
      const qty = mediaQuantity(draft.minimum, true);
      if (sameRational(qty, oldSchedule.minimum_quantity)) {
        return serverMinStr;
      }
      return draft.minimum;
    } catch {
      return draft.minimum;
    }
  })();

  let alreadyEffective = false;
  try {
    const nextFraction = /^\d+(?:\.(\d+))?$/.exec(rebasedPrice.trim())?.[1]?.replace(/0+$/, '') ?? '';
    const nextPlaces = Math.min(9, Math.max(newSchedule.decimal_places, nextFraction.length));
    const nextUnits = mediaAmountUnits(rebasedPrice, nextPlaces);
    const nextPer = mediaQuantity(rebasedPer, false);
    const nextMin = mediaQuantity(rebasedMinimum, true);
    alreadyEffective =
      sameMediaAmount(nextUnits, nextPlaces, newSchedule.amount_units, newSchedule.decimal_places) &&
      sameRational(nextPer, newSchedule.per_quantity) &&
      sameRational(nextMin, newSchedule.minimum_quantity);
  } catch {
    alreadyEffective = false;
  }

  if (alreadyEffective) {
    return {
      status: 'already_effective',
      latestRecord,
      rebasedPrice,
      rebasedPer,
      rebasedMinimum,
    };
  }

  return {
    status: 'divergent',
    latestRecord,
    rebasedPrice,
    rebasedPer,
    rebasedMinimum,
    notice: translateUI('Current price has been updated. Your changes have not been published.', locale),
  };
}
