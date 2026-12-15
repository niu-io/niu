import type {
  ProviderProcurementTermsListResponse,
} from '@/features/providers/api';
import { formatLocalizedMessage, type Locale } from '@/shell/ui-locale';
import { formatAgreementShortTerm, recordToCurrentActiveAgreement } from './agreement-conflict';
import {
  buildAgreementScopeSummary,
  resolveScopedDiscoveredModels,
} from './agreement-scope';

export type KeyAgreementReadinessFact =
  | 'awaiting_official_reference'
  | 'checking_pricing'
  | 'verifying'
  | 'ready'
  | 'awaiting_selling_price'
  | 'missing_agreement'
  | 'none';

export type KeyAgreementReadback = {
  matchedAccountScopeKey: string | null;
  hasAgreement: boolean;
  /** Short term name, e.g. "官方价八折" / "80% of official list". */
  agreementShortTerm: string | null;
  /** Applicable scope label, e.g. "Qwen2.5 0.5B Instruct" or "2 个模型". */
  scopeLabel: string | null;
  /** Visible readable model names under the scope label when multiple models apply. */
  scopeVisibleNames: string[];
  /** Additional readable model names revealed in place for long model lists (5+). */
  scopeHiddenNames: string[];
  /** Current coverage distinction for broader contractual scopes (never shows unknown as 0). */
  scopeCoverageNote: string | null;
  /** Combined display line for Key Details, e.g. "官方价八折 · Qwen2.5 0.5B Instruct". */
  agreementLine: string | null;
  /** Optional schedule / future-effective / period note derived from server timestamps. */
  scheduleNote: string | null;
  /** Optional exception summary when `exclude_models` is non-empty. */
  exceptionNote: string | null;
  /** Authoritative readiness fact strictly for THIS key + credential revision. */
  readinessFact: KeyAgreementReadinessFact;
  /** True ONLY when the server has a durable scheduled retry timestamp (`pricing_next_check_at`). */
  hasScheduledRetry: boolean;
  /** Latest durable server timestamp of an automatic pricing check on this key/revision (BZ1 457). */
  pricingCheckedAt: string | null;
  /** Earliest durable server timestamp of the next scheduled pricing check on this key/revision (BZ1 457). */
  pricingNextCheckAt: string | null;
};

function formatDateShort(iso: string | null | undefined, locale: Locale): string | null {
  if (!iso) return null;
  const dt = new Date(iso);
  if (!Number.isFinite(dt.getTime())) return null;
  return new Intl.DateTimeFormat(locale, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
  }).format(dt);
}

/**
 * BZ1 (.163, 457): Format a durable server check timestamp concisely:
 * - Same calendar day -> `HH:MM` (e.g. `09:53`)
 * - Different calendar day -> localized date + `HH:MM` (e.g. `12 月 14 日 23:55` / `Dec 14, 23:55`)
 */
export function formatDurableCheckTime(
  iso: string | null | undefined,
  locale: Locale,
  nowMs: number = Date.now(),
): string | null {
  if (!iso) return null;
  const dt = new Date(iso);
  if (!Number.isFinite(dt.getTime())) return null;
  const now = new Date(nowMs);
  const sameDay =
    dt.getFullYear() === now.getFullYear() &&
    dt.getMonth() === now.getMonth() &&
    dt.getDate() === now.getDate();
  const hh = String(dt.getHours()).padStart(2, '0');
  const mm = String(dt.getMinutes()).padStart(2, '0');
  if (sameDay) {
    return `${hh}:${mm}`;
  }
  if (locale === 'zh-CN') {
    const yearPrefix = dt.getFullYear() !== now.getFullYear() ? `${dt.getFullYear()} 年 ` : '';
    return `${yearPrefix}${dt.getMonth() + 1} 月 ${dt.getDate()} 日 ${hh}:${mm}`;
  }
  return new Intl.DateTimeFormat(locale, {
    ...(dt.getFullYear() !== now.getFullYear() ? { year: 'numeric' as const } : {}),
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(dt);
}

/**
 * BV1 (.163, 448–449): Resolve authoritative purchase agreement, scope, schedule,
 * and readiness facts strictly from server data for one exact `(vendorId, credentialVersion)`
 * and its server-assigned `account_scope_key`.
 * - Honors active status, supersession (highest version per scope), current vs future
 *   effective windows, exceptions (`exclude_models`), and discount vs fixed net cost.
 * - NEVER borrows agreements from a sibling key, stale credential revision, or local draft.
 */
export function resolveKeyAgreementReadback(params: {
  termsResponse: ProviderProcurementTermsListResponse | null | undefined;
  vendorId: string;
  credentialVersion?: number | null;
  locale: Locale;
  nowMs?: number;
}): KeyAgreementReadback {
  const { termsResponse, vendorId, credentialVersion, locale, nowMs = Date.now() } = params;
  const empty: KeyAgreementReadback = {
    matchedAccountScopeKey: null,
    hasAgreement: false,
    agreementShortTerm: null,
    scopeLabel: null,
    scopeVisibleNames: [],
    scopeHiddenNames: [],
    scopeCoverageNote: null,
    agreementLine: null,
    scheduleNote: null,
    exceptionNote: null,
    readinessFact: 'none',
    hasScheduledRetry: false,
    pricingCheckedAt: null,
    pricingNextCheckAt: null,
  };
  if (!termsResponse || !vendorId) return empty;

  const allKeys = Array.isArray(termsResponse.keys)
    ? termsResponse.keys
    : Array.isArray(termsResponse.enabled_keys)
      ? termsResponse.enabled_keys
      : [];
  const matchedKey = allKeys.find(k => k.vendor_id === vendorId) ?? null;
  if (!matchedKey) return empty;
  if (
    credentialVersion != null &&
    matchedKey.credential_version != null &&
    matchedKey.credential_version !== credentialVersion
  ) {
    // Stale client key snapshot — never attribute a different credential revision's agreement.
    return empty;
  }

  const accountScopeKey =
    matchedKey.account_scope_key || `vendor:${matchedKey.vendor_id}:rev:${matchedKey.credential_version}`;

  const scopedModels = (Array.isArray(termsResponse.discovered_models)
    ? termsResponse.discovered_models
    : []
  ).filter(
    m =>
      m.vendor_id === vendorId &&
      (m.credential_version == null || m.credential_version === matchedKey.credential_version),
  );

  // Filter strictly to active terms for THIS exact account_scope_key and resolve
  // highest version per scope_key (honoring supersession).
  const activeForAccount = (Array.isArray(termsResponse.data) ? termsResponse.data : []).filter(
    term => term.status === 'active' && term.account_scope_key === accountScopeKey,
  );

  const liveActive = activeForAccount
    .filter(term => {
      const fromMs = Date.parse(term.effective_from);
      const untilMs = term.effective_until ? Date.parse(term.effective_until) : null;
      const started = !Number.isFinite(fromMs) || fromMs <= nowMs;
      const notEnded = untilMs == null || !Number.isFinite(untilMs) || untilMs > nowMs;
      return started && notEnded;
    })
    .sort((a, b) => b.version - a.version);

  const futureScheduled = activeForAccount
    .filter(term => {
      const fromMs = Date.parse(term.effective_from);
      return Number.isFinite(fromMs) && fromMs > nowMs;
    })
    .sort((a, b) => Date.parse(a.effective_from) - Date.parse(b.effective_from) || b.version - a.version);

  const primaryTerm = liveActive[0] ?? futureScheduled[0] ?? null;

  const pricingCheckedAt =
    scopedModels
      .map(m => m.pricing_checked_at)
      .filter((ts): ts is string => typeof ts === 'string' && ts.length > 0 && Number.isFinite(Date.parse(ts)))
      .sort((a, b) => Date.parse(b) - Date.parse(a))[0] ?? null;
  const pricingNextCheckAt =
    scopedModels
      .map(m => m.pricing_next_check_at)
      .filter((ts): ts is string => typeof ts === 'string' && ts.length > 0 && Number.isFinite(Date.parse(ts)))
      .sort((a, b) => Date.parse(a) - Date.parse(b))[0] ?? null;
  const hasScheduledRetry = Boolean(pricingNextCheckAt);
  const readinessFact: KeyAgreementReadinessFact = (() => {
    if (
      scopedModels.some(
        m =>
          m.pricing_status === 'awaiting_official_reference' ||
          m.error_code === 'awaiting_official_reference_price',
      )
    ) {
      return 'awaiting_official_reference';
    }
    if (scopedModels.some(m => m.stage === 'checking_pricing')) {
      return 'checking_pricing';
    }
    if (scopedModels.some(m => m.stage === 'verifying')) {
      return 'verifying';
    }
    if (scopedModels.some(m => m.stage === 'ready')) {
      return 'ready';
    }
    if (scopedModels.some(m => m.stage === 'pricing_required')) {
      return 'awaiting_selling_price';
    }
    if (
      !primaryTerm &&
      scopedModels.some(
        m => m.stage === 'awaiting_pricing' || m.pricing_status === 'terms_required',
      )
    ) {
      return 'missing_agreement';
    }
    if (
      primaryTerm &&
      (primaryTerm.basis_kind === 'discount_off_official' || primaryTerm.basis_kind === 'official_list') &&
      scopedModels.some(m => m.stage === 'awaiting_pricing')
    ) {
      return 'awaiting_official_reference';
    }
    return 'none';
  })();

  if (!primaryTerm) {
    return {
      ...empty,
      matchedAccountScopeKey: accountScopeKey,
      readinessFact,
      hasScheduledRetry,
      pricingCheckedAt,
      pricingNextCheckAt,
    };
  }

  const normalized = recordToCurrentActiveAgreement(primaryTerm);
  const agreementShortTerm = formatAgreementShortTerm(normalized, locale, 'full');
  const dedupedScopedModels = resolveScopedDiscoveredModels({
    discoveredModels: scopedModels,
    vendorId,
    credentialVersion: matchedKey.credential_version,
    keys: allKeys,
  });
  const scopeSummary = buildAgreementScopeSummary({
    modelScope: primaryTerm.model_scope ?? null,
    scopedModels: dedupedScopedModels,
    locale,
    includeAppliesPrefix: false,
  });
  const scopeLabel = scopeSummary.headline;
  const agreementLine = scopeLabel ? `${agreementShortTerm} · ${scopeLabel}` : agreementShortTerm;

  let scheduleNote: string | null = null;
  const fromMs = Date.parse(primaryTerm.effective_from);
  if (Number.isFinite(fromMs) && fromMs > nowMs) {
    const startLabel = formatDateShort(primaryTerm.effective_from, locale);
    if (startLabel) {
      scheduleNote = formatLocalizedMessage('Takes effect on {0}', [startLabel], locale);
    }
  } else if (primaryTerm.effective_until) {
    const endLabel = formatDateShort(primaryTerm.effective_until, locale);
    if (endLabel) {
      scheduleNote = formatLocalizedMessage('Ends before {0}', [endLabel], locale);
    }
  } else if (futureScheduled.length > 0 && liveActive.length > 0) {
    const nextStart = formatDateShort(futureScheduled[0].effective_from, locale);
    const nextTerm = formatAgreementShortTerm(
      recordToCurrentActiveAgreement(futureScheduled[0]),
      locale,
      'full',
    );
    if (nextStart) {
      scheduleNote = formatLocalizedMessage('{0} starting {1}', [nextTerm, nextStart], locale);
    }
  }

  const exceptionNote = scopeSummary.exclusionsLine;

  return {
    matchedAccountScopeKey: accountScopeKey,
    hasAgreement: true,
    agreementShortTerm,
    scopeLabel,
    scopeVisibleNames: scopeSummary.visibleNames,
    scopeHiddenNames: scopeSummary.hiddenNames,
    scopeCoverageNote: scopeSummary.coverageLine,
    agreementLine,
    scheduleNote,
    exceptionNote,
    readinessFact,
    hasScheduledRetry,
    pricingCheckedAt,
    pricingNextCheckAt,
  };
}
