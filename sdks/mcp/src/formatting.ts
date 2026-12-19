/**
 * Exact BigInt nanounit-to-decimal formatters and customer-facing diagnostic
 * augmenters for Niu MCP tools and resources.
 *
 * All functions preserve every original raw `*_nanos` / nanounit field verbatim
 * while adding lossless human-readable decimal strings alongside them.
 */

export function formatNanosToDecimal(raw: unknown, minDecimals = 2): string | null {
  let nanos: bigint;
  if (typeof raw === "string") {
    const trimmed = raw.trim();
    if (!/^-?\d+$/.test(trimmed)) return null;
    nanos = BigInt(trimmed);
  } else if (typeof raw === "number" && Number.isSafeInteger(raw)) {
    nanos = BigInt(raw);
  } else {
    return null;
  }
  const negative = nanos < 0n;
  const abs = negative ? -nanos : nanos;
  const whole = abs / 1_000_000_000n;
  const fracFull = (abs % 1_000_000_000n).toString().padStart(9, "0");
  let frac = fracFull.replace(/0+$/, "");
  if (frac.length < minDecimals) {
    frac = frac.padEnd(minDecimals, "0");
  }
  const sign = negative ? "-" : "";
  return frac.length > 0 ? `${sign}${whole}.${frac}` : `${sign}${whole}`;
}

export type FormattedCreditAccount = Record<string, unknown> & {
  currency: string;
  available_balance: string | null;
  ledger_balance: string | null;
  reserved_balance: string | null;
  credit_limit: string | null;
};

export function formatCreditAccount(account: unknown): unknown {
  if (account === null || typeof account !== "object" || Array.isArray(account)) {
    return account;
  }
  const rec = account as Record<string, unknown>;
  const availableBalance = formatNanosToDecimal(rec.available_nanos);
  const ledgerBalance = formatNanosToDecimal(rec.balance_nanos);
  const reservedBalance = formatNanosToDecimal(rec.reserved_nanos);
  const creditLimit =
    rec.unlimited_credit === true
      ? "unlimited"
      : formatNanosToDecimal(rec.credit_limit_nanos);
  const warningThreshold =
    rec.warning_threshold_nanos === null || rec.warning_threshold_nanos === undefined
      ? null
      : formatNanosToDecimal(rec.warning_threshold_nanos);
  const outstandingBalance =
    rec.outstanding_nanos !== undefined ? formatNanosToDecimal(rec.outstanding_nanos) : undefined;

  return {
    ...rec,
    available_balance: availableBalance,
    ledger_balance: ledgerBalance,
    reserved_balance: reservedBalance,
    credit_limit: creditLimit,
    ...(rec.warning_threshold_nanos !== undefined ? { warning_threshold: warningThreshold } : {}),
    ...(outstandingBalance !== undefined ? { outstanding_balance: outstandingBalance } : {}),
  };
}

export function formatCreditsPayload(raw: unknown): unknown {
  if (raw === null || typeof raw !== "object" || Array.isArray(raw)) {
    return raw;
  }
  const record = raw as Record<string, unknown>;
  if (!Array.isArray(record.data)) return raw;
  return {
    ...record,
    data: record.data.map(formatCreditAccount),
  };
}

function formatPriceTier(tier: unknown): unknown {
  if (tier === null || typeof tier !== "object" || Array.isArray(tier)) return tier;
  const rec = tier as Record<string, unknown>;
  const promptPerMillion = formatNanosToDecimal(rec.prompt_rate);
  const completionPerMillion = formatNanosToDecimal(rec.completion_rate);
  const explicitCached =
    rec.cached_prompt_rate === null || rec.cached_prompt_rate === undefined
      ? null
      : formatNanosToDecimal(rec.cached_prompt_rate);
  const cachedPromptPerMillion =
    explicitCached !== null ? explicitCached : promptPerMillion;
  const cachedPromptRateSource =
    explicitCached !== null
      ? "explicit"
      : promptPerMillion !== null
        ? "inherits_prompt"
        : undefined;
  const explicitCacheWrite =
    rec.cache_write_prompt_rate === null || rec.cache_write_prompt_rate === undefined
      ? null
      : formatNanosToDecimal(rec.cache_write_prompt_rate);
  const cacheWritePromptPerMillion =
    explicitCacheWrite !== null ? explicitCacheWrite : promptPerMillion;
  const cacheWritePromptRateSource =
    explicitCacheWrite !== null
      ? "explicit"
      : promptPerMillion !== null
        ? "inherits_prompt"
        : undefined;
  const explicitReasoning =
    rec.reasoning_completion_rate === null || rec.reasoning_completion_rate === undefined
      ? null
      : formatNanosToDecimal(rec.reasoning_completion_rate);
  const reasoningCompletionPerMillion =
    explicitReasoning !== null ? explicitReasoning : completionPerMillion;
  const reasoningCompletionRateSource =
    explicitReasoning !== null
      ? "explicit"
      : completionPerMillion !== null
        ? "inherits_completion"
        : undefined;

  return {
    ...rec,
    ...(promptPerMillion !== null ? { prompt_per_million: promptPerMillion } : {}),
    ...(completionPerMillion !== null ? { completion_per_million: completionPerMillion } : {}),
    ...(cachedPromptPerMillion !== null
      ? { cached_prompt_per_million: cachedPromptPerMillion }
      : rec.cached_prompt_rate !== undefined
        ? { cached_prompt_per_million: null }
        : {}),
    ...(cachedPromptRateSource !== undefined
      ? { cached_prompt_rate_source: cachedPromptRateSource }
      : {}),
    ...(cacheWritePromptPerMillion !== null
      ? { cache_write_prompt_per_million: cacheWritePromptPerMillion }
      : rec.cache_write_prompt_rate !== undefined
        ? { cache_write_prompt_per_million: null }
        : {}),
    ...(cacheWritePromptRateSource !== undefined
      ? { cache_write_prompt_rate_source: cacheWritePromptRateSource }
      : {}),
    ...(reasoningCompletionPerMillion !== null
      ? { reasoning_completion_per_million: reasoningCompletionPerMillion }
      : rec.reasoning_completion_rate !== undefined
        ? { reasoning_completion_per_million: null }
        : {}),
    ...(reasoningCompletionRateSource !== undefined
      ? { reasoning_completion_rate_source: reasoningCompletionRateSource }
      : {}),
  };
}

export function formatPricingSchedule(pricing: unknown): unknown {
  if (pricing === null || typeof pricing !== "object" || Array.isArray(pricing)) {
    return pricing;
  }
  const rec = pricing as Record<string, unknown>;
  const base = formatPriceTier(rec) as Record<string, unknown>;
  const requestFee =
    rec.request_fee_nanos !== undefined ? formatNanosToDecimal(rec.request_fee_nanos) : undefined;
  const minimumCharge =
    rec.minimum_charge_nanos !== undefined
      ? formatNanosToDecimal(rec.minimum_charge_nanos)
      : undefined;
  const contextTiers = Array.isArray(rec.context_tiers)
    ? rec.context_tiers.map(formatPriceTier)
    : undefined;

  return {
    ...base,
    ...(requestFee !== undefined ? { request_fee: requestFee } : {}),
    ...(minimumCharge !== undefined ? { minimum_charge: minimumCharge } : {}),
    ...(contextTiers !== undefined ? { context_tiers: contextTiers } : {}),
  };
}

export function augmentModelsPricing(result: unknown): unknown {
  if (result === null || typeof result !== "object" || Array.isArray(result)) {
    return result;
  }
  const record = result as Record<string, unknown>;
  if (!Array.isArray(record.data)) return result;
  return {
    ...record,
    data: record.data.map((item) => {
      if (item === null || typeof item !== "object" || Array.isArray(item)) return item;
      const model = item as Record<string, unknown>;
      if (model.customer_pricing === undefined || model.customer_pricing === null) {
        return model;
      }
      return {
        ...model,
        customer_pricing: formatPricingSchedule(model.customer_pricing),
      };
    }),
  };
}

export function formatCustomerCharge(charge: unknown): unknown {
  if (charge === null || typeof charge !== "object" || Array.isArray(charge)) {
    return charge;
  }
  const rec = charge as Record<string, unknown>;
  const status = typeof rec.status === "string" ? rec.status : "unknown";
  const currency = typeof rec.currency === "string" ? rec.currency : null;
  const amount = formatNanosToDecimal(rec.amount_nanos);

  let display: string;
  if (status === "charged" && amount !== null) {
    display = currency ? `${amount} ${currency}` : amount;
  } else if (status === "owner_funded") {
    display =
      "Owner-funded (not billed to customer balance; provider usage is funded by the workspace/platform owner)";
  } else if (status === "not_charged") {
    display = "Not charged (no monetary customer charge applied)";
  } else if (status === "pending") {
    display = "Pending settlement (final customer charge has not yet been posted)";
  } else if (status === "unpriced") {
    display = "Unpriced (no customer selling price configured; does not indicate zero upstream cost)";
  } else if (amount !== null) {
    display = `${amount}${currency ? ` ${currency}` : ""} (${status})`;
  } else {
    display = `${status} (no monetary customer charge recorded)`;
  }

  return {
    ...rec,
    amount,
    display,
  };
}

function augmentGenerationRecord(entry: unknown): unknown {
  if (entry === null || typeof entry !== "object" || Array.isArray(entry)) {
    return entry;
  }
  const rec = entry as Record<string, unknown>;
  if (rec.customer_charge === undefined) return rec;
  return {
    ...rec,
    customer_charge: formatCustomerCharge(rec.customer_charge),
  };
}

export function augmentGenerationPayload(result: unknown): unknown {
  if (result === null || typeof result !== "object" || Array.isArray(result)) {
    return result;
  }
  const rec = result as Record<string, unknown>;
  if (Array.isArray(rec.data)) {
    return {
      ...rec,
      data: rec.data.map(augmentGenerationRecord),
    };
  }
  if (rec.data !== null && typeof rec.data === "object") {
    return {
      ...rec,
      data: augmentGenerationRecord(rec.data),
    };
  }
  return augmentGenerationRecord(rec);
}

export function augmentKeySpendingLimits(keyData: unknown): unknown {
  if (keyData === null || typeof keyData !== "object" || Array.isArray(keyData)) {
    return keyData;
  }
  const rec = keyData as Record<string, unknown>;
  if (!Array.isArray(rec.spending_limits)) return keyData;
  return {
    ...rec,
    spending_limits: rec.spending_limits.map((item) => {
      if (item === null || typeof item !== "object" || Array.isArray(item)) return item;
      const limitObj = item as Record<string, unknown>;
      const remainingRaw =
        limitObj.remaining_nanos !== undefined
          ? limitObj.remaining_nanos
          : limitObj.remaining_allowance_nanos;
      return {
        ...limitObj,
        ...(limitObj.limit_nanos !== undefined
          ? { limit: formatNanosToDecimal(limitObj.limit_nanos) }
          : {}),
        ...(limitObj.committed_nanos !== undefined
          ? { committed: formatNanosToDecimal(limitObj.committed_nanos) }
          : {}),
        ...(remainingRaw !== undefined ? { remaining: formatNanosToDecimal(remainingRaw) } : {}),
      };
    }),
  };
}
