import { parsePer1MAmountToNanos } from './upstream-pricing';

export type OfficialProviderId = 'openai' | 'anthropic' | 'google' | 'qwen' | 'glm' | 'volcengine';

export type OfficialReferencePriceEntry = {
  /** Canonical upstream model identifier (without provider prefix or snapshot date). */
  model: string;
  /** Optional alias prefixes/patterns matching imported model names. */
  matchPrefixes?: string[];
  /** Standard list prices per 1M tokens in the provider's listed currency. */
  rates: Partial<
    Record<
      'USD' | 'CNY',
      {
        input: string;
        output: string;
        cachedInput?: string;
        cacheWriteInput?: string;
        reasoningOutput?: string;
      }
    >
  >;
};

export type OfficialReferenceCatalog = {
  providerId: OfficialProviderId;
  providerLabel: string;
  sourceUrl: string;
  snapshotDate: string;
  defaultCurrency: 'USD' | 'CNY';
  models: OfficialReferencePriceEntry[];
};

export type MatchedOfficialReferencePrice = {
  providerId: OfficialProviderId;
  providerLabel: string;
  sourceUrl: string;
  snapshotDate: string;
  matchedModel: string;
  currency: 'USD' | 'CNY';
  input: string;
  output: string;
  cachedInput: string | null;
  cacheWriteInput: string | null;
  reasoningOutput: string | null;
  inputPer1MNanos: string;
  outputPer1MNanos: string;
  cachedInputPer1MNanos: string | null;
  cacheWriteInputPer1MNanos: string | null;
  reasoningOutputPer1MNanos: string | null;
};

export const OFFICIAL_REFERENCE_SNAPSHOT_DATE = '2026-12-01';

/**
 * Curated, dated operator-reviewed reference prices for first-party Official Providers.
 * Niu NEVER auto-publishes or silently infers these rates — operators review, adjust,
 * and explicitly confirm publication through the versioned pricing APIs.
 */
export const OFFICIAL_PROVIDER_CATALOGS: Record<OfficialProviderId, OfficialReferenceCatalog> = {
  openai: {
    providerId: 'openai',
    providerLabel: 'OpenAI',
    sourceUrl: 'https://platform.openai.com/docs/pricing',
    snapshotDate: OFFICIAL_REFERENCE_SNAPSHOT_DATE,
    defaultCurrency: 'USD',
    models: [
      { model: 'gpt-5.4', rates: { USD: { input: '2.50', output: '15.00', cachedInput: '0.25' } } },
      { model: 'gpt-5.4-mini', rates: { USD: { input: '0.75', output: '4.50', cachedInput: '0.075' } } },
      { model: 'gpt-5.4-nano', rates: { USD: { input: '0.20', output: '1.25', cachedInput: '0.02' } } },
      { model: 'gpt-5', rates: { USD: { input: '1.25', output: '10.00', cachedInput: '0.125' } } },
      { model: 'gpt-5-mini', rates: { USD: { input: '0.25', output: '2.00', cachedInput: '0.025' } } },
      { model: 'gpt-5-nano', rates: { USD: { input: '0.05', output: '0.40', cachedInput: '0.005' } } },
      { model: 'gpt-4.1', rates: { USD: { input: '2.00', output: '8.00', cachedInput: '0.50' } } },
      { model: 'gpt-4.1-mini', rates: { USD: { input: '0.40', output: '1.60', cachedInput: '0.10' } } },
      { model: 'gpt-4.1-nano', rates: { USD: { input: '0.10', output: '0.40', cachedInput: '0.025' } } },
      { model: 'gpt-4o', rates: { USD: { input: '2.50', output: '10.00', cachedInput: '1.25' } } },
      { model: 'gpt-4o-mini', rates: { USD: { input: '0.15', output: '0.60', cachedInput: '0.075' } } },
      { model: 'o3', rates: { USD: { input: '2.00', output: '8.00', cachedInput: '0.50' } } },
      { model: 'o3-mini', rates: { USD: { input: '1.10', output: '4.40', cachedInput: '0.55' } } },
      { model: 'o4-mini', rates: { USD: { input: '1.10', output: '4.40', cachedInput: '0.275' } } },
    ],
  },
  anthropic: {
    providerId: 'anthropic',
    providerLabel: 'Anthropic',
    sourceUrl: 'https://docs.anthropic.com/en/docs/about-claude/pricing',
    snapshotDate: OFFICIAL_REFERENCE_SNAPSHOT_DATE,
    defaultCurrency: 'USD',
    models: [
      {
        model: 'claude-opus-4-6',
        rates: { USD: { input: '5.00', output: '25.00', cachedInput: '0.50', cacheWriteInput: '6.25' } },
      },
      {
        model: 'claude-sonnet-4-6',
        rates: { USD: { input: '3.00', output: '15.00', cachedInput: '0.30', cacheWriteInput: '3.75' } },
      },
      {
        model: 'claude-opus-4-5',
        rates: { USD: { input: '5.00', output: '25.00', cachedInput: '0.50', cacheWriteInput: '6.25' } },
      },
      {
        model: 'claude-sonnet-4-5',
        rates: { USD: { input: '3.00', output: '15.00', cachedInput: '0.30', cacheWriteInput: '3.75' } },
      },
      {
        model: 'claude-haiku-4-5',
        rates: { USD: { input: '1.00', output: '5.00', cachedInput: '0.10', cacheWriteInput: '1.25' } },
      },
      {
        model: 'claude-opus-4-1',
        rates: { USD: { input: '15.00', output: '75.00', cachedInput: '1.50', cacheWriteInput: '18.75' } },
      },
      {
        model: 'claude-sonnet-4',
        matchPrefixes: ['claude-sonnet-4-0'],
        rates: { USD: { input: '3.00', output: '15.00', cachedInput: '0.30', cacheWriteInput: '3.75' } },
      },
      {
        model: 'claude-3-7-sonnet',
        rates: { USD: { input: '3.00', output: '15.00', cachedInput: '0.30', cacheWriteInput: '3.75' } },
      },
      {
        model: 'claude-3-5-sonnet',
        rates: { USD: { input: '3.00', output: '15.00', cachedInput: '0.30', cacheWriteInput: '3.75' } },
      },
      {
        model: 'claude-3-5-haiku',
        rates: { USD: { input: '0.80', output: '4.00', cachedInput: '0.08', cacheWriteInput: '1.00' } },
      },
    ],
  },
  google: {
    providerId: 'google',
    providerLabel: 'Google AI Studio',
    sourceUrl: 'https://ai.google.dev/gemini-api/docs/pricing',
    snapshotDate: OFFICIAL_REFERENCE_SNAPSHOT_DATE,
    defaultCurrency: 'USD',
    models: [
      { model: 'gemini-3-pro', matchPrefixes: ['gemini-3.0-pro'], rates: { USD: { input: '2.00', output: '12.00', cachedInput: '0.20' } } },
      { model: 'gemini-3-flash', matchPrefixes: ['gemini-3.0-flash'], rates: { USD: { input: '0.50', output: '3.00', cachedInput: '0.05' } } },
      { model: 'gemini-2.5-pro', rates: { USD: { input: '1.25', output: '10.00', cachedInput: '0.125' } } },
      { model: 'gemini-2.5-flash', rates: { USD: { input: '0.30', output: '2.50', cachedInput: '0.03' } } },
      { model: 'gemini-2.5-flash-lite', rates: { USD: { input: '0.10', output: '0.40', cachedInput: '0.01' } } },
      { model: 'gemini-2.0-flash', rates: { USD: { input: '0.10', output: '0.40', cachedInput: '0.025' } } },
      { model: 'gemini-2.0-flash-lite', rates: { USD: { input: '0.075', output: '0.30' } } },
    ],
  },
  qwen: {
    providerId: 'qwen',
    providerLabel: 'Qwen (Alibaba Cloud Model Studio)',
    sourceUrl: 'https://help.aliyun.com/zh/model-studio/models',
    snapshotDate: OFFICIAL_REFERENCE_SNAPSHOT_DATE,
    defaultCurrency: 'CNY',
    models: [
      {
        model: 'qwen3-max',
        rates: {
          CNY: { input: '6.00', output: '24.00', cachedInput: '1.20' },
          USD: { input: '1.20', output: '6.00', cachedInput: '0.24' },
        },
      },
      {
        model: 'qwen-max',
        rates: {
          CNY: { input: '2.40', output: '9.60', cachedInput: '0.48' },
          USD: { input: '1.60', output: '6.40', cachedInput: '0.32' },
        },
      },
      {
        model: 'qwen-plus',
        rates: {
          CNY: { input: '0.80', output: '2.00', cachedInput: '0.16' },
          USD: { input: '0.40', output: '1.20', cachedInput: '0.08' },
        },
      },
      {
        model: 'qwen-turbo',
        rates: {
          CNY: { input: '0.30', output: '0.60', cachedInput: '0.06' },
          USD: { input: '0.05', output: '0.20', cachedInput: '0.01' },
        },
      },
      {
        model: 'qwen3-coder-plus',
        rates: {
          CNY: { input: '4.00', output: '16.00', cachedInput: '0.80' },
          USD: { input: '1.00', output: '5.00', cachedInput: '0.20' },
        },
      },
      {
        model: 'qwq-plus',
        rates: {
          CNY: { input: '1.60', output: '4.00' },
          USD: { input: '0.80', output: '2.40' },
        },
      },
      {
        model: 'qwen-long',
        rates: {
          CNY: { input: '0.50', output: '2.00' },
          USD: { input: '0.07', output: '0.28' },
        },
      },
    ],
  },
  glm: {
    providerId: 'glm',
    providerLabel: 'GLM (Zhipu AI)',
    sourceUrl: 'https://open.bigmodel.cn/pricing',
    snapshotDate: OFFICIAL_REFERENCE_SNAPSHOT_DATE,
    defaultCurrency: 'CNY',
    models: [
      {
        model: 'glm-5',
        rates: {
          CNY: { input: '4.00', output: '16.00', cachedInput: '0.80' },
          USD: { input: '0.80', output: '2.56', cachedInput: '0.16' },
        },
      },
      {
        model: 'glm-4.5',
        rates: {
          CNY: { input: '3.00', output: '14.00', cachedInput: '0.60' },
          USD: { input: '0.60', output: '2.20', cachedInput: '0.11' },
        },
      },
      {
        model: 'glm-4.5-air',
        rates: {
          CNY: { input: '0.80', output: '2.00', cachedInput: '0.16' },
          USD: { input: '0.20', output: '1.10', cachedInput: '0.03' },
        },
      },
      {
        model: 'glm-4-plus',
        rates: {
          CNY: { input: '5.00', output: '5.00' },
          USD: { input: '0.70', output: '0.70' },
        },
      },
      {
        model: 'glm-4-air',
        rates: {
          CNY: { input: '0.50', output: '0.50' },
          USD: { input: '0.07', output: '0.07' },
        },
      },
      {
        model: 'glm-4-flash',
        rates: {
          CNY: { input: '0.10', output: '0.10' },
          USD: { input: '0.015', output: '0.015' },
        },
      },
      {
        model: 'glm-z1-air',
        rates: {
          CNY: { input: '0.50', output: '0.50' },
          USD: { input: '0.07', output: '0.07' },
        },
      },
    ],
  },
  volcengine: {
    providerId: 'volcengine',
    providerLabel: 'Volcengine Ark',
    sourceUrl: 'https://www.volcengine.com/docs/82379',
    snapshotDate: OFFICIAL_REFERENCE_SNAPSHOT_DATE,
    defaultCurrency: 'CNY',
    models: [
      {
        model: 'doubao-seed-1-6',
        matchPrefixes: ['doubao-seed-1.6'],
        rates: {
          CNY: { input: '0.80', output: '8.00', cachedInput: '0.16' },
          USD: { input: '0.12', output: '1.15', cachedInput: '0.024' },
        },
      },
      {
        model: 'doubao-seed-1-6-flash',
        matchPrefixes: ['doubao-seed-1.6-flash'],
        rates: {
          CNY: { input: '0.15', output: '1.50', cachedInput: '0.03' },
          USD: { input: '0.025', output: '0.22', cachedInput: '0.005' },
        },
      },
      {
        model: 'doubao-1-5-pro-32k',
        matchPrefixes: ['doubao-1.5-pro-32k'],
        rates: {
          CNY: { input: '0.80', output: '2.00' },
          USD: { input: '0.11', output: '0.28' },
        },
      },
      {
        model: 'doubao-1-5-pro-256k',
        matchPrefixes: ['doubao-1.5-pro-256k'],
        rates: {
          CNY: { input: '5.00', output: '9.00' },
          USD: { input: '0.70', output: '1.25' },
        },
      },
      {
        model: 'doubao-1-5-lite-32k',
        matchPrefixes: ['doubao-1.5-lite-32k'],
        rates: {
          CNY: { input: '0.30', output: '0.60' },
          USD: { input: '0.04', output: '0.09' },
        },
      },
      {
        model: 'doubao-1-5-thinking-pro',
        matchPrefixes: ['doubao-1.5-thinking-pro'],
        rates: {
          CNY: { input: '4.00', output: '16.00' },
          USD: { input: '0.56', output: '2.25' },
        },
      },
      {
        model: 'deepseek-r1',
        rates: {
          CNY: { input: '4.00', output: '16.00' },
          USD: { input: '0.55', output: '2.19' },
        },
      },
      {
        model: 'deepseek-v3',
        rates: {
          CNY: { input: '2.00', output: '8.00' },
          USD: { input: '0.27', output: '1.10' },
        },
      },
    ],
  },
};

export const OFFICIAL_PROVIDER_IDS = new Set<string>(Object.keys(OFFICIAL_PROVIDER_CATALOGS));

const OFFICIAL_MANUAL_PRICING_IDS = new Set<string>([...OFFICIAL_PROVIDER_IDS, 'minimax', 'minimax-cn', 'typesafe']);

export function isOfficialManualPricingProvider(idOrSlug: string | null | undefined): boolean {
  if (!idOrSlug) return false;
  return OFFICIAL_MANUAL_PRICING_IDS.has(idOrSlug.trim().toLowerCase());
}

/** Detect an official Provider catalog from provider slug, integration type, or API base URL. */
export function resolveOfficialProviderCatalog({
  providerSlug,
  integrationType,
  apiBases = [],
}: {
  providerSlug?: string | null;
  integrationType?: string | null;
  apiBases?: string[];
}): OfficialReferenceCatalog | null {
  for (const candidate of [integrationType, providerSlug]) {
    const normalized = candidate?.trim().toLowerCase();
    if (normalized && isOfficialManualPricingProvider(normalized)) {
      return OFFICIAL_PROVIDER_CATALOGS[normalized as OfficialProviderId] ?? null;
    }
  }
  for (const rawBase of apiBases) {
    const base = rawBase.toLowerCase();
    if (base.includes('api.openai.com')) return OFFICIAL_PROVIDER_CATALOGS.openai;
    if (base.includes('api.anthropic.com')) return OFFICIAL_PROVIDER_CATALOGS.anthropic;
    if (base.includes('generativelanguage.googleapis.com')) return OFFICIAL_PROVIDER_CATALOGS.google;
    if (base.includes('dashscope')) return OFFICIAL_PROVIDER_CATALOGS.qwen;
    if (base.includes('open.bigmodel.cn') || base.includes('api.z.ai')) return OFFICIAL_PROVIDER_CATALOGS.glm;
    if (base.includes('volces.com')) return OFFICIAL_PROVIDER_CATALOGS.volcengine;
  }
  return null;
}

function normalizeModelLookupKey(raw: string): string {
  let key = raw.trim().toLowerCase();
  // Strip leading `models/` (Gemini) or `<provider>/` prefix.
  if (key.startsWith('models/')) key = key.slice('models/'.length);
  const slash = key.indexOf('/');
  if (slash !== -1) key = key.slice(slash + 1);
  // Strip `@latest` / `:latest` tags.
  key = key.replace(/[@:](latest|preview|exp)$/i, '');
  // Strip common date snapshot suffixes: -20250514, -2025-04-14, -001, -preview-05-06.
  key = key
    .replace(/-(20\d{2}-\d{2}-\d{2}|20\d{6})(?:-[a-z0-9]+)?$/i, '')
    .replace(/-(preview|exp)(?:-\d{2}-\d{2})?$/i, '')
    .replace(/-\d{3}$/i, '');
  return key;
}

function matchEntryInCatalog(
  catalog: OfficialReferenceCatalog,
  candidates: string[],
): OfficialReferencePriceEntry | null {
  const normalizedCandidates = candidates
    .map(c => c.trim())
    .filter(Boolean)
    .flatMap(c => {
      const lower = c.toLowerCase();
      const withoutPrefix = lower.includes('/') ? lower.slice(lower.indexOf('/') + 1) : lower;
      const stripped = normalizeModelLookupKey(c);
      return [withoutPrefix, stripped];
    });

  // Pass 1: exact normalized match.
  for (const cand of normalizedCandidates) {
    for (const entry of catalog.models) {
      const keys = [entry.model, ...(entry.matchPrefixes ?? [])];
      if (keys.some(k => k.toLowerCase() === cand)) return entry;
    }
  }
  // Pass 2: longest prefix match bounded by `-` or `.` (avoids gpt-4.1 matching gpt-4.1-mini).
  let best: { entry: OfficialReferencePriceEntry; len: number } | null = null;
  for (const cand of normalizedCandidates) {
    for (const entry of catalog.models) {
      const keys = [entry.model, ...(entry.matchPrefixes ?? [])];
      for (const rawKey of keys) {
        const key = rawKey.toLowerCase();
        if (cand.startsWith(`${key}-`) || cand.startsWith(`${key}.`)) {
          if (!best || key.length > best.len) {
            best = { entry, len: key.length };
          }
        }
      }
    }
  }
  return best?.entry ?? null;
}

/**
 * Look up a curated dated reference price for a model in an Official Provider catalog.
 * Prefers the platform's currency when available in the template, falling back to the
 * provider's default listed currency (labeled explicitly on the returned record).
 */
export function matchOfficialReferencePrice({
  catalog,
  alias,
  upstreamModel,
  platformCurrency,
}: {
  catalog: OfficialReferenceCatalog | null;
  alias: string;
  upstreamModel?: string | null;
  platformCurrency?: string | null;
}): MatchedOfficialReferencePrice | null {
  if (!catalog) return null;
  const entry = matchEntryInCatalog(catalog, [upstreamModel ?? '', alias]);
  if (!entry) return null;

  const preferred = platformCurrency?.toUpperCase() === 'CNY' ? 'CNY' : platformCurrency?.toUpperCase() === 'USD' ? 'USD' : null;
  const chosenCurrency: 'USD' | 'CNY' | null =
    (preferred && entry.rates[preferred] ? preferred : null) ??
    (entry.rates[catalog.defaultCurrency] ? catalog.defaultCurrency : null) ??
    (entry.rates.USD ? 'USD' : entry.rates.CNY ? 'CNY' : null);
  if (!chosenCurrency) return null;

  const rate = entry.rates[chosenCurrency];
  if (!rate) return null;

  const inputPer1MNanos = parsePer1MAmountToNanos(rate.input);
  const outputPer1MNanos = parsePer1MAmountToNanos(rate.output);
  if (!inputPer1MNanos || !outputPer1MNanos) return null;

  const cachedInputPer1MNanos = rate.cachedInput ? parsePer1MAmountToNanos(rate.cachedInput) : null;
  const cacheWriteInputPer1MNanos = rate.cacheWriteInput ? parsePer1MAmountToNanos(rate.cacheWriteInput) : null;
  const reasoningOutputPer1MNanos = rate.reasoningOutput ? parsePer1MAmountToNanos(rate.reasoningOutput) : null;

  return {
    providerId: catalog.providerId,
    providerLabel: catalog.providerLabel,
    sourceUrl: catalog.sourceUrl,
    snapshotDate: catalog.snapshotDate,
    matchedModel: entry.model,
    currency: chosenCurrency,
    input: rate.input,
    output: rate.output,
    cachedInput: rate.cachedInput ?? null,
    cacheWriteInput: rate.cacheWriteInput ?? null,
    reasoningOutput: rate.reasoningOutput ?? null,
    inputPer1MNanos,
    outputPer1MNanos,
    cachedInputPer1MNanos,
    cacheWriteInputPer1MNanos,
    reasoningOutputPer1MNanos,
  };
}

/**
 * Convert nanounits per 1M tokens in platform currency to Credits atoms per 1M tokens
 * given an operator-chosen `creditsPerCurrencyUnit` (e.g., `100` Credits = 1.00 USD) and
 * the Credit unit's `atomsPerUnit` (typically `1000000000` for 9-decimal atoms).
 */
export function convertCurrencyNanosToCreditAtoms(
  currencyNanos: string,
  creditsPerCurrencyUnit: string,
  atomsPerUnit: string,
): string | null {
  const trimmed = creditsPerCurrencyUnit.trim();
  if (!/^\d+(\.\d{1,6})?$/.test(trimmed)) return null;
  const [whole, frac = ''] = trimmed.split('.');
  try {
    const rateDigits = BigInt(whole + frac);
    const rateDenom = 10n ** BigInt(frac.length);
    const nanos = BigInt(currencyNanos);
    const atomsUnit = BigInt(atomsPerUnit);
    if (nanos < 0n || rateDigits <= 0n || atomsUnit <= 0n) return null;
    if (nanos === 0n) return '0';
    // atoms = nanos / 1e9 * creditsPerCurrencyUnit * atomsPerUnit
    const numerator = nanos * rateDigits * atomsUnit;
    const denominator = 1_000_000_000n * rateDenom;
    const rounded = (numerator + denominator / 2n) / denominator;
    const clamped = rounded === 0n ? 1n : rounded;
    if (clamped > 1_000_000_000_000_000n) return null;
    return clamped.toString();
  } catch {
    return null;
  }
}
