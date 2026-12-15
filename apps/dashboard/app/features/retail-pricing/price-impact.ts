import type { KeyboardEvent as ReactKeyboardEvent } from 'react';
import type { ContextPriceTier, RetailLatestCharge } from '@niu-io/sdk/admin';
import { formatStatementMoney } from '@/lib/money';
import { formatLocalizedMessage, translateUI, type Locale } from '@/shell/ui-locale';
import type { TextSchedule } from './text-terms';

export type TextScheduleChangeItem = {
  key: string;
  summary: string;
};

export type TextUsageComparison = {
  promptTokens: string;
  completionTokens: string;
  cachedTokens: string | null;
  oldAmountNanos: string;
  newAmountNanos: string;
};

/**
 * BS1 (.159 P0): Block implicit form submission when pressing Enter inside any
 * price input/textarea (including IME composition). Publication must only happen
 * via explicit activation of the dedicated Publish button.
 */
export function preventImplicitPriceFormSubmit(
  event: ReactKeyboardEvent<HTMLElement>,
): void {
  if (event.key !== 'Enter') return;
  const target = event.target as HTMLElement | null;
  if (!target) return;
  const tag = target.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA') {
    event.preventDefault();
  }
}

export function blockRepeatedButtonActivation(
  event: ReactKeyboardEvent<HTMLButtonElement>,
): void {
  if (event.repeat && (event.key === 'Enter' || event.key === ' ')) {
    event.preventDefault();
  }
}

function currencyDisplayName(currency: string, locale: Locale): string {
  try {
    const names = new Intl.DisplayNames([locale], { type: 'currency' });
    const label = names.of(currency);
    if (label && label.toUpperCase() !== currency.toUpperCase()) {
      return label;
    }
  } catch {
    /* fall back to ISO code */
  }
  return currency;
}

export function formatCurrencyPerMillion(currency: string, locale: Locale): string {
  const name = currencyDisplayName(currency, locale);
  return formatLocalizedMessage('{0} / per million tokens', [name], locale);
}

function formatOptionalRate(
  nanos: string | null | undefined,
  currency: string,
  fallbackLabel: string,
): string {
  if (nanos == null) return fallbackLabel;
  return formatStatementMoney(nanos, currency);
}

function sameOptionalBigInt(a: string | null | undefined, b: string | null | undefined): boolean {
  if (a == null && b == null) return true;
  if (a == null || b == null) return false;
  return BigInt(a) === BigInt(b);
}

function sameTiers(a: ContextPriceTier[], b: ContextPriceTier[]): boolean {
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

export function countActiveExtraTextTerms(schedule: Pick<
  TextSchedule,
  | 'cached_prompt_rate'
  | 'cache_write_prompt_rate'
  | 'reasoning_completion_rate'
  | 'request_fee_nanos'
  | 'minimum_charge_nanos'
  | 'context_tiers'
>): number {
  let count = 0;
  if (schedule.cached_prompt_rate != null) count += 1;
  if (schedule.cache_write_prompt_rate != null) count += 1;
  if (schedule.reasoning_completion_rate != null) count += 1;
  if (BigInt(schedule.request_fee_nanos || '0') > 0n) count += 1;
  if (BigInt(schedule.minimum_charge_nanos || '0') > 0n) count += 1;
  count += schedule.context_tiers.length;
  return count;
}

/**
 * BS1 (441): List ONLY changed dimensions between `original` and `draft`,
 * using exact BigInt comparison so formatting differences (`1` vs `1.00`) are
 * never treated as changes.
 */
export function computeTextScheduleChanges(
  original: TextSchedule,
  draft: TextSchedule,
  currency: string,
  locale: Locale,
): TextScheduleChangeItem[] {
  const changes: TextScheduleChangeItem[] = [];
  const inputFallback = translateUI('Standard input rate', locale);
  const outputFallback = translateUI('Standard output rate', locale);

  if (BigInt(original.prompt_rate) !== BigInt(draft.prompt_rate)) {
    changes.push({
      key: 'prompt_rate',
      summary: formatLocalizedMessage(
        'Input rate changed from {0} to {1}',
        [
          formatStatementMoney(original.prompt_rate, currency),
          formatStatementMoney(draft.prompt_rate, currency),
        ],
        locale,
      ),
    });
  }
  if (BigInt(original.completion_rate) !== BigInt(draft.completion_rate)) {
    changes.push({
      key: 'completion_rate',
      summary: formatLocalizedMessage(
        'Output rate changed from {0} to {1}',
        [
          formatStatementMoney(original.completion_rate, currency),
          formatStatementMoney(draft.completion_rate, currency),
        ],
        locale,
      ),
    });
  }
  if (!sameOptionalBigInt(original.cached_prompt_rate, draft.cached_prompt_rate)) {
    changes.push({
      key: 'cached_prompt_rate',
      summary: formatLocalizedMessage(
        'Cache read rate changed from {0} to {1}',
        [
          formatOptionalRate(original.cached_prompt_rate, currency, inputFallback),
          formatOptionalRate(draft.cached_prompt_rate, currency, inputFallback),
        ],
        locale,
      ),
    });
  }
  if (!sameOptionalBigInt(original.cache_write_prompt_rate, draft.cache_write_prompt_rate)) {
    changes.push({
      key: 'cache_write_prompt_rate',
      summary: formatLocalizedMessage(
        'Cache write rate changed from {0} to {1}',
        [
          formatOptionalRate(original.cache_write_prompt_rate, currency, inputFallback),
          formatOptionalRate(draft.cache_write_prompt_rate, currency, inputFallback),
        ],
        locale,
      ),
    });
  }
  if (!sameOptionalBigInt(original.reasoning_completion_rate, draft.reasoning_completion_rate)) {
    changes.push({
      key: 'reasoning_completion_rate',
      summary: formatLocalizedMessage(
        'Reasoning rate changed from {0} to {1}',
        [
          formatOptionalRate(original.reasoning_completion_rate, currency, outputFallback),
          formatOptionalRate(draft.reasoning_completion_rate, currency, outputFallback),
        ],
        locale,
      ),
    });
  }
  if (BigInt(original.request_fee_nanos) !== BigInt(draft.request_fee_nanos)) {
    changes.push({
      key: 'request_fee_nanos',
      summary: formatLocalizedMessage(
        'Request fee changed from {0} to {1}',
        [
          formatStatementMoney(original.request_fee_nanos, currency),
          formatStatementMoney(draft.request_fee_nanos, currency),
        ],
        locale,
      ),
    });
  }
  if (BigInt(original.minimum_charge_nanos) !== BigInt(draft.minimum_charge_nanos)) {
    changes.push({
      key: 'minimum_charge_nanos',
      summary: formatLocalizedMessage(
        'Minimum charge changed from {0} to {1}',
        [
          formatStatementMoney(original.minimum_charge_nanos, currency),
          formatStatementMoney(draft.minimum_charge_nanos, currency),
        ],
        locale,
      ),
    });
  }
  if (!sameTiers(original.context_tiers, draft.context_tiers)) {
    changes.push({
      key: 'context_tiers',
      summary: formatLocalizedMessage(
        'Context tiers updated ({0} → {1})',
        [original.context_tiers.length, draft.context_tiers.length],
        locale,
      ),
    });
  }
  return changes;
}

function selectContextTier(
  tiers: ReadonlyArray<ContextPriceTier>,
  promptTokens: bigint,
): ContextPriceTier | null {
  let chosen: ContextPriceTier | null = null;
  for (const tier of tiers) {
    const threshold = BigInt(tier.minimum_input_tokens);
    if (threshold <= promptTokens) {
      if (!chosen || threshold > BigInt(chosen.minimum_input_tokens)) {
        chosen = tier;
      }
    }
  }
  return chosen;
}

/**
 * Exact BigInt mirror of `AttemptCustomerTariff::compute_charge_nanos` in
 * `crates/storage/src/billing.rs` (context tier selection, disjoint category
 * billing, ceiling nanounit rounding, request fee, and minimum charge).
 * Returns `null` whenever a rate requires a token category not present in the snapshot.
 */
export function computeExactTextScheduleChargeNanos(
  schedule: TextSchedule,
  usage: {
    promptTokens: bigint;
    completionTokens: bigint;
    cachedInputTokens: bigint | null;
    cacheWriteInputTokens: bigint | null;
    reasoningOutputTokens: bigint | null;
  },
): bigint | null {
  if (usage.promptTokens < 0n || usage.completionTokens < 0n) return null;
  const tier = selectContextTier(schedule.context_tiers, usage.promptTokens);
  const promptRate = BigInt(tier ? tier.prompt_rate : schedule.prompt_rate);
  const completionRate = BigInt(tier ? tier.completion_rate : schedule.completion_rate);
  const cachedRateRaw = tier ? tier.cached_prompt_rate : schedule.cached_prompt_rate;
  const writeRateRaw = tier ? tier.cache_write_prompt_rate : schedule.cache_write_prompt_rate;
  const reasoningRateRaw = tier
    ? tier.reasoning_completion_rate
    : schedule.reasoning_completion_rate;

  let cachedTokens = 0n;
  let cachedRate = 0n;
  if (cachedRateRaw != null) {
    if (usage.cachedInputTokens == null) return null;
    cachedTokens = usage.cachedInputTokens;
    cachedRate = BigInt(cachedRateRaw);
  }

  let writeTokens = 0n;
  let writeRate = 0n;
  if (writeRateRaw != null) {
    if (usage.cacheWriteInputTokens == null) return null;
    writeTokens = usage.cacheWriteInputTokens;
    writeRate = BigInt(writeRateRaw);
  }

  let reasoningTokens = 0n;
  let reasoningRate = 0n;
  if (reasoningRateRaw != null) {
    if (usage.reasoningOutputTokens == null) return null;
    reasoningTokens = usage.reasoningOutputTokens;
    reasoningRate = BigInt(reasoningRateRaw);
  }

  const ordinaryInput = usage.promptTokens - cachedTokens - writeTokens;
  const ordinaryOutput = usage.completionTokens - reasoningTokens;
  if (ordinaryInput < 0n || ordinaryOutput < 0n) return null;

  const totalExact =
    ordinaryInput * promptRate +
    cachedTokens * cachedRate +
    writeTokens * writeRate +
    ordinaryOutput * completionRate +
    reasoningTokens * reasoningRate;
  const tokenCharge = (totalExact + 999_999n) / 1_000_000n;
  const withFee = tokenCharge + BigInt(schedule.request_fee_nanos || '0');
  const minimum = BigInt(schedule.minimum_charge_nanos || '0');
  return withFee > minimum ? withFee : minimum;
}

/**
 * BS1 (441): Compute an exact before/after charge comparison ONLY from a
 * recent compatible standard-rate usage snapshot. Never invents quantities or
 * estimates; omits the comparison whenever any required token category is
 * missing or the current-revision baseline does not reconcile identically.
 */
export function computeUsageImpactComparison(
  original: TextSchedule,
  draft: TextSchedule,
  latestCharge: RetailLatestCharge | null | undefined,
  expectedCurrency?: string,
): TextUsageComparison | null {
  if (!latestCharge || !latestCharge.breakdown || latestCharge.breakdown.lines.length === 0) {
    return null;
  }
  if (expectedCurrency && latestCharge.currency && latestCharge.currency !== expectedCurrency) {
    return null;
  }
  let promptTokens = 0n;
  let completionTokens = 0n;
  let cachedInputTokens: bigint | null = null;
  let cacheWriteInputTokens: bigint | null = null;
  let reasoningOutputTokens: bigint | null = null;

  for (const line of latestCharge.breakdown.lines) {
    const qty = line.tokens ? BigInt(line.tokens) : 0n;
    switch (line.kind) {
      case 'input':
        promptTokens += qty;
        if (line.cached_tokens_included_at_same_rate != null) {
          cachedInputTokens = BigInt(line.cached_tokens_included_at_same_rate);
        }
        break;
      case 'cached_input':
        promptTokens += qty;
        cachedInputTokens = qty;
        break;
      case 'cache_write_input':
        promptTokens += qty;
        cacheWriteInputTokens = qty;
        break;
      case 'output':
        completionTokens += qty;
        break;
      case 'reasoning_output':
        completionTokens += qty;
        reasoningOutputTokens = qty;
        break;
      default:
        break;
    }
  }
  if (
    cachedInputTokens == null &&
    latestCharge.breakdown.cached_prompt_tokens_included_in_input != null
  ) {
    cachedInputTokens = BigInt(latestCharge.breakdown.cached_prompt_tokens_included_in_input);
  }
  if (promptTokens === 0n && completionTokens === 0n) return null;

  const usage = {
    promptTokens,
    completionTokens,
    cachedInputTokens,
    cacheWriteInputTokens,
    reasoningOutputTokens,
  };
  const oldCharge = computeExactTextScheduleChargeNanos(original, usage);
  const newCharge = computeExactTextScheduleChargeNanos(draft, usage);
  if (oldCharge == null || newCharge == null) return null;

  // Verify exact parity with the real settled debit when the snapshot was billed
  // under this exact revision — never show an unreconciled comparison!
  if (
    latestCharge.matches_current_revision &&
    oldCharge !== BigInt(latestCharge.amount_nanos)
  ) {
    return null;
  }

  return {
    promptTokens: promptTokens.toString(),
    completionTokens: completionTokens.toString(),
    cachedTokens: cachedInputTokens != null && cachedInputTokens > 0n ? cachedInputTokens.toString() : null,
    oldAmountNanos: oldCharge.toString(),
    newAmountNanos: newCharge.toString(),
  };
}
