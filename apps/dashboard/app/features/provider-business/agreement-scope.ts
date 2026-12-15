import type {
  ProviderKeyAccount,
  ProviderProcurementTermsListResponse,
  ProviderProcurementTermsPreviewResponse,
} from '@/features/providers/api';
import { formatLocalizedMessage, translateUI, type Locale } from '@/shell/ui-locale';

export type ResolvedScopeModel = {
  canonicalModelId: string;
  displayName: string;
};

export type AgreementScopeSummary = {
  /** Primary scope line, e.g. "适用于 Qwen2.5 0.5B Instruct" or "适用于 2 个模型" or "适用于标准文本模型". */
  headline: string | null;
  /** Readable model names displayed inline under the headline (for 2+ models). */
  visibleNames: string[];
  /** Remaining readable model names revealed in place via `<details>` for long lists (5+). */
  hiddenNames: string[];
  /** Present for broader contractual scopes to distinguish current discovered coverage without showing unknown as 0. */
  coverageLine: string | null;
  /** Present when explicit model exclusions apply (`exclude_models`). */
  exclusionsLine: string | null;
  /** Total distinct canonical models currently covered (null if unknown / unconfirmed). */
  knownCount: number | null;
  /** True when the contractual scope is broader than an explicit fixed model list. */
  isBroaderContractualScope: boolean;
};

const INLINE_LIST_THRESHOLD = 4;
const LONG_LIST_PREVIEW_COUNT = 3;

export function isAwaitingOfficialReferenceModel(item: {
  pricing_status?: string | null;
  error_code?: string | null;
}): boolean {
  return (
    item.pricing_status === 'awaiting_official_reference' ||
    item.error_code === 'awaiting_official_reference_price'
  );
}

/**
 * BY1 / BV1 (.85 / .163): Separate missing procurement agreements (`terms_required`) from
 * models that ALREADY have a saved discount/official-list agreement and are waiting for
 * official publisher pricing (`awaiting_official_reference`). Never ask the admin to
 * re-enter an agreement that is already saved!
 */
export function isMissingProcurementAgreementModel(item: {
  stage?: string | null;
  pricing_status?: string | null;
  error_code?: string | null;
}): boolean {
  if (isAwaitingOfficialReferenceModel(item)) return false;
  return (
    item.stage === 'awaiting_pricing' ||
    item.pricing_status === 'terms_required' ||
    item.pricing_status === 'procurement_terms_required'
  );
}

export function joinReadableNames(names: ReadonlyArray<string>, locale: Locale): string {
  return names.join(locale === 'zh-CN' ? '、' : ', ');
}

function normalizeHintSuffix(hint: string | null | undefined): string | null {
  if (!hint) return null;
  const cleaned = hint.replace(/[•·.*\s-]/g, '').trim().toLowerCase();
  if (!cleaned) return null;
  return cleaned.length > 4 ? cleaned.slice(-4) : cleaned;
}

/**
 * BY1 (.166, 454): Return true ONLY when two or more persisted keys under the provider
 * share the same visible masked suffix (e.g. Key 2 and Key 3 both ending in `ac19`),
 * so the added timestamp is displayed to disambiguate colliding suffixes.
 */
export function hasCollidingKeySuffix(
  targetHint: string | null | undefined,
  keys: ReadonlyArray<Pick<ProviderKeyAccount, 'vendor_id' | 'credential_hint'>>,
): boolean {
  const targetSuffix = normalizeHintSuffix(targetHint);
  if (!targetSuffix || keys.length < 2) return false;
  let matches = 0;
  for (const key of keys) {
    if (normalizeHintSuffix(key.credential_hint) === targetSuffix) {
      matches += 1;
      if (matches >= 2) return true;
    }
  }
  return false;
}

/**
 * BY1 (.166, 455): Filter discovered models strictly to one resolved `(vendorId, credentialVersion)`
 * and deduplicate by canonical model ID (case-insensitive), keeping readable display names.
 * NEVER collapses sibling keys' entries into inflated counts (e.g. 3 keys sharing 1 model -> 1 model).
 */
export function resolveScopedDiscoveredModels(params: {
  discoveredModels: ProviderProcurementTermsListResponse['discovered_models'] | null | undefined;
  vendorId: string | null | undefined;
  credentialVersion?: number | null;
  keys?: ReadonlyArray<ProviderKeyAccount> | null;
}): ResolvedScopeModel[] {
  const { discoveredModels, vendorId, credentialVersion, keys = [] } = params;
  if (!Array.isArray(discoveredModels) || discoveredModels.length === 0) {
    return [];
  }
  const resolvedVendorId = vendorId?.trim() || '';
  if (!resolvedVendorId) {
    // Ambiguous / unselected key under multi-key provider -> never silently merge sibling keys.
    return [];
  }
  const matchedKey = keys?.find(k => k.vendor_id === resolvedVendorId) ?? null;
  const effectiveVersion =
    credentialVersion ?? matchedKey?.credential_version ?? null;

  const seen = new Map<string, ResolvedScopeModel>();
  for (const item of discoveredModels) {
    if (item.vendor_id !== resolvedVendorId) continue;
    if (
      effectiveVersion != null &&
      item.credential_version != null &&
      item.credential_version !== effectiveVersion
    ) {
      continue;
    }
    const canonical = (item.canonical_model_id || item.upstream_model || '').trim();
    if (!canonical) continue;
    const key = canonical.toLowerCase();
    const display = (item.display_name || '').trim() || canonical;
    const existing = seen.get(key);
    if (!existing || (existing.displayName === existing.canonicalModelId && display !== canonical)) {
      seen.set(key, { canonicalModelId: canonical, displayName: display });
    }
  }

  return Array.from(seen.values()).sort((a, b) =>
    a.displayName.localeCompare(b.displayName, undefined, { sensitivity: 'base' }),
  );
}

function dedupeModels(
  items: ReadonlyArray<{ canonicalModelId: string; displayName?: string | null }>,
  nameLookup: ReadonlyMap<string, string>,
): ResolvedScopeModel[] {
  const seen = new Map<string, ResolvedScopeModel>();
  for (const item of items) {
    const canonical = item.canonicalModelId.trim();
    if (!canonical) continue;
    const key = canonical.toLowerCase();
    const display =
      (item.displayName || '').trim() || nameLookup.get(key) || canonical;
    if (!seen.has(key)) {
      seen.set(key, { canonicalModelId: canonical, displayName: display });
    }
  }
  return Array.from(seen.values());
}

function splitInlineAndHidden(names: ReadonlyArray<string>): {
  visibleNames: string[];
  hiddenNames: string[];
} {
  if (names.length <= INLINE_LIST_THRESHOLD) {
    return { visibleNames: [...names], hiddenNames: [] };
  }
  return {
    visibleNames: names.slice(0, LONG_LIST_PREVIEW_COUNT),
    hiddenNames: names.slice(LONG_LIST_PREVIEW_COUNT),
  };
}

/**
 * BY1 (.166, 454–455): Build exact, readable scope display from authoritative server preview
 * or persisted term scope + strictly scoped per-key discovered models.
 * - 1 model: "适用于 Qwen2.5 0.5B Instruct" / "Applies to Qwen2.5 0.5B Instruct"
 * - 2–4 models: "适用于 2 个模型" + "Qwen2.5 0.5B Instruct、Qwen2.5 1.5B Instruct"
 * - 5+ models: "适用于 N 个模型" + first 3 + remaining in `hiddenNames` for in-place disclosure
 * - Broader contractual scope: names the contractual scope AND distinguishes current coverage
 *   without ever displaying unknown coverage as zero.
 */
export function buildAgreementScopeSummary(params: {
  preview?: ProviderProcurementTermsPreviewResponse['data'] | null;
  modelScope?: Record<string, unknown> | null;
  scopedModels: ReadonlyArray<ResolvedScopeModel>;
  locale: Locale;
  /** Set to false when used in a compact readback (e.g. Key Details) where "Applies to" prefix is omitted. */
  includeAppliesPrefix?: boolean;
}): AgreementScopeSummary {
  const {
    preview = null,
    modelScope = preview?.model_scope ?? null,
    scopedModels,
    locale,
    includeAppliesPrefix = true,
  } = params;

  const nameLookup = new Map<string, string>();
  for (const m of scopedModels) {
    nameLookup.set(m.canonicalModelId.toLowerCase(), m.displayName);
  }
  if (Array.isArray(preview?.covered_models)) {
    for (const cm of preview.covered_models) {
      const canonical = (cm.canonical_model_id || cm.upstream_model || '').trim();
      const display = (cm.display_name || '').trim();
      if (canonical && display) {
        nameLookup.set(canonical.toLowerCase(), display);
      }
    }
  }

  const scope = (modelScope ?? null) as
    | {
        kind?: unknown;
        models?: unknown;
        families?: unknown;
        exclude_models?: unknown;
      }
    | null;
  const scopeKind = typeof scope?.kind === 'string' ? scope.kind : '';
  const rawExclusions = Array.isArray(scope?.exclude_models)
    ? scope.exclude_models.filter((v): v is string => typeof v === 'string' && v.trim().length > 0)
    : [];
  const excludedSet = new Set(rawExclusions.map(v => v.trim().toLowerCase()));
  const exclusionNames = Array.from(
    new Set(rawExclusions.map(id => nameLookup.get(id.trim().toLowerCase()) || id.trim())),
  );
  const exclusionsLine =
    exclusionNames.length > 0
      ? formatLocalizedMessage('Excludes {0}', [joinReadableNames(exclusionNames, locale)], locale)
      : null;

  // Resolve currently covered discovered models on this exact key/revision.
  const coveredModels: ResolvedScopeModel[] = (() => {
    if (preview && Array.isArray(preview.covered_models)) {
      return dedupeModels(
        preview.covered_models
          .filter(cm => {
            const key = (cm.canonical_model_id || cm.upstream_model || '').trim().toLowerCase();
            return key.length > 0 && !excludedSet.has(key);
          })
          .map(cm => ({
            canonicalModelId: cm.canonical_model_id || cm.upstream_model,
            displayName: cm.display_name,
          })),
        nameLookup,
      );
    }
    if (scopeKind === 'models' && Array.isArray(scope?.models)) {
      const explicitIds = scope.models.filter(
        (v): v is string => typeof v === 'string' && v.trim().length > 0,
      );
      return dedupeModels(
        explicitIds
          .filter(id => !excludedSet.has(id.trim().toLowerCase()))
          .map(id => ({ canonicalModelId: id })),
        nameLookup,
      );
    }
    return scopedModels.filter(m => !excludedSet.has(m.canonicalModelId.toLowerCase()));
  })();

  const isBroader =
    scopeKind === 'standard_text' ||
    scopeKind === 'all_discovered_account' ||
    scopeKind === 'family';

  if (isBroader) {
    const scopeName = (() => {
      if (scopeKind === 'standard_text') {
        return translateUI('Standard text models', locale);
      }
      if (scopeKind === 'all_discovered_account') {
        return translateUI('All account models', locale);
      }
      const families = Array.isArray(scope?.families)
        ? scope.families.filter((f): f is string => typeof f === 'string' && f.trim().length > 0)
        : [];
      if (families.length > 0) {
        return formatLocalizedMessage('{0} family models', [joinReadableNames(families, locale)], locale);
      }
      return translateUI('Covered account models', locale);
    })();

    const headline = includeAppliesPrefix
      ? formatLocalizedMessage('Applies to {0}', [scopeName], locale)
      : scopeName;

    if (coveredModels.length === 0) {
      return {
        headline,
        visibleNames: [],
        hiddenNames: [],
        coverageLine: translateUI('Current covered models pending confirmation', locale),
        exclusionsLine,
        knownCount: null,
        isBroaderContractualScope: true,
      };
    }

    if (coveredModels.length === 1) {
      return {
        headline,
        visibleNames: [],
        hiddenNames: [],
        coverageLine: formatLocalizedMessage(
          'Currently covers {0}',
          [coveredModels[0].displayName],
          locale,
        ),
        exclusionsLine,
        knownCount: 1,
        isBroaderContractualScope: true,
      };
    }

    const { visibleNames, hiddenNames } = splitInlineAndHidden(
      coveredModels.map(m => m.displayName),
    );
    return {
      headline,
      visibleNames,
      hiddenNames,
      coverageLine: formatLocalizedMessage(
        'Currently covers {0} models',
        [coveredModels.length],
        locale,
      ),
      exclusionsLine,
      knownCount: coveredModels.length,
      isBroaderContractualScope: true,
    };
  }

  // Exact model list (or pre-preview scoped models on the target key)
  if (coveredModels.length === 0) {
    return {
      headline: null,
      visibleNames: [],
      hiddenNames: [],
      coverageLine: null,
      exclusionsLine,
      knownCount: null,
      isBroaderContractualScope: false,
    };
  }

  if (coveredModels.length === 1) {
    const name = coveredModels[0].displayName;
    return {
      headline: includeAppliesPrefix
        ? formatLocalizedMessage('Applies to {0}', [name], locale)
        : name,
      visibleNames: [],
      hiddenNames: [],
      coverageLine: null,
      exclusionsLine,
      knownCount: 1,
      isBroaderContractualScope: false,
    };
  }

  const { visibleNames, hiddenNames } = splitInlineAndHidden(
    coveredModels.map(m => m.displayName),
  );
  return {
    headline: includeAppliesPrefix
      ? formatLocalizedMessage('Applies to {0} models', [coveredModels.length], locale)
      : formatLocalizedMessage('{0} models', [coveredModels.length], locale),
    visibleNames,
    hiddenNames,
    coverageLine: null,
    exclusionsLine,
    knownCount: coveredModels.length,
    isBroaderContractualScope: false,
  };
}
