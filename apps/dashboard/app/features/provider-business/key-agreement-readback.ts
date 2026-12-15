import type {
  ProviderProcurementTermsListResponse,
  ProviderProcurementTermsRecord,
} from '@/features/providers/api';
import { formatLocalizedMessage, translateUI, type Locale } from '@/shell/ui-locale';
import { formatAgreementShortTerm, recordToCurrentActiveAgreement } from './agreement-conflict';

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
  /** Applicable scope label, e.g. "Qwen2.5 0.5B Instruct" or "All text models". */
  scopeLabel: string | null;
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

function formatScopeLabel(
  term: ProviderProcurementTermsRecord,
  scopedModels: ReadonlyArray<{ canonical_model_id: string; display_name?: string | null }>,
  locale: Locale,
): string | null {
  const scope = term.model_scope as
    | { kind?: string; models?: unknown; families?: unknown }
    | null
    | undefined;
  const kind = scope?.kind ?? '';
  if (kind === 'models' && Array.isArray(scope?.models)) {
    const ids = scope.models.filter((m): m is string => typeof m === 'string' && m.trim().length > 0);
    if (ids.length === 1) {
      const matched = scopedModels.find(
        m => m.canonical_model_id.toLowerCase() === ids[0].toLowerCase(),
      );
      return matched?.display_name || ids[0];
    }
    if (ids.length > 1) {
      return formatLocalizedMessage('{0} models', [ids.length], locale);
    }
  }
  if (kind === 'family' && Array.isArray(scope?.families)) {
    const fams = scope.families.filter((f): f is string => typeof f === 'string' && f.trim().length > 0);
    if (fams.length > 0) return fams.join(', ');
  }
  if (scopedModels.length === 1) {
    return scopedModels[0].display_name || scopedModels[0].canonical_model_id;
  }
  if (kind === 'standard_text') {
    return translateUI('Standard text models', locale);
  }
  if (kind === 'all_discovered_account') {
    return translateUI('All account models', locale);
  }
  return null;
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
    agreementLine: null,
    scheduleNote: null,
    exceptionNote: null,
    readinessFact: 'none',
    hasScheduledRetry: false,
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

  const hasScheduledRetry = scopedModels.some(m => Boolean(m.pricing_next_check_at));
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
    };
  }

  const normalized = recordToCurrentActiveAgreement(primaryTerm);
  const agreementShortTerm = formatAgreementShortTerm(normalized, locale, 'full');
  const scopeLabel = formatScopeLabel(primaryTerm, scopedModels, locale);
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

  const excluded = Array.isArray((primaryTerm.model_scope as { exclude_models?: unknown })?.exclude_models)
    ? ((primaryTerm.model_scope as { exclude_models?: unknown[] }).exclude_models ?? []).filter(
        (v): v is string => typeof v === 'string' && v.trim().length > 0,
      )
    : [];
  const exceptionNote =
    excluded.length > 0
      ? formatLocalizedMessage('Excludes {0}', [excluded.join(', ')], locale)
      : null;

  return {
    matchedAccountScopeKey: accountScopeKey,
    hasAgreement: true,
    agreementShortTerm,
    scopeLabel,
    agreementLine,
    scheduleNote,
    exceptionNote,
    readinessFact,
    hasScheduledRetry,
  };
}
