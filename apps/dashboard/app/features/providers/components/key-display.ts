import { formatLocalizedMessage, translateUI, type Locale } from '@/shell/ui-locale';
import type {
  PresetKeyConnectResponse,
  ProviderConnection,
  ReplaceKeyResponse,
  ResumeKeyResponse,
} from '../api';

export function isZhLocale(locale: Locale | string): boolean {
  return locale.toLowerCase().startsWith('zh');
}

export function formatShortClock(iso: string | null | undefined, locale: string): string {
  if (!iso) return '';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  return date.toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit', hour12: false });
}

export function formatCreatedStamp(iso: string | null | undefined, locale: string): string {
  if (!iso) return '';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  if (isZhLocale(locale)) {
    const month = date.getMonth() + 1;
    const day = date.getDate();
    const clock = formatShortClock(iso, locale);
    return `${month} 月 ${day} 日 ${clock}`;
  }
  return date.toLocaleString(locale, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
}

export function formatLastUsedStamp(iso: string | null | undefined, locale: Locale): string {
  if (!iso) return '';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  const diffMs = Date.now() - date.getTime();
  if (diffMs >= 0 && diffMs < 90_000) {
    return translateUI('just now', locale);
  }
  const now = new Date();
  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate();
  if (sameDay) {
    return formatShortClock(iso, locale);
  }
  return formatCreatedStamp(iso, locale);
}

export function keyOrdinal(connection: Pick<ProviderConnection, 'key_ordinal'>, fallbackIndex = 1): number {
  return typeof connection.key_ordinal === 'number' && connection.key_ordinal >= 1
    ? connection.key_ordinal
    : Math.max(1, fallbackIndex);
}

export function formatKeyIdentity(
  connection: Pick<ProviderConnection, 'key_ordinal' | 'credential_hint' | 'has_credential'>,
  locale: Locale,
  fallbackIndex = 1,
): string {
  const ordinal = keyOrdinal(connection, fallbackIndex);
  if (!connection.has_credential) {
    return formatLocalizedMessage('Key {0} · Not configured', [ordinal], locale);
  }
  if (connection.credential_hint) {
    return formatLocalizedMessage('Key {0} · {1}', [ordinal, connection.credential_hint], locale);
  }
  return formatLocalizedMessage('Key {0} · Saved · suffix unavailable', [ordinal], locale);
}

export function hasDuplicateSuffix(
  connection: Pick<ProviderConnection, 'id' | 'credential_hint' | 'has_credential'>,
  siblings: ReadonlyArray<Pick<ProviderConnection, 'id' | 'credential_hint' | 'has_credential'>>,
): boolean {
  if (!connection.has_credential || !connection.credential_hint) return false;
  return siblings.some(
    other =>
      other.id !== connection.id &&
      other.has_credential &&
      other.credential_hint === connection.credential_hint,
  );
}

export function isKeyVerifying(connection: ProviderConnection): boolean {
  if (connection.pending_operation) return true;
  if (connection.verification_status === 'verifying') return true;
  if (
    connection.active_job &&
    ['queued', 'running'].includes(connection.active_job.status)
  ) {
    return true;
  }
  return false;
}

export function optionalOperationalNote(
  connection: Pick<ProviderConnection, 'name' | 'key_ordinal'>,
  providerName?: string | null,
): string | null {
  const trimmed = connection.name?.trim();
  if (!trimmed) return null;
  if (!providerName?.trim()) return null;
  const base = providerName.trim();
  if (trimmed.toLowerCase() === base.toLowerCase()) return null;
  const ordinal = connection.key_ordinal ?? 1;
  if (trimmed.toLowerCase() === `${base} #${ordinal}`.toLowerCase()) return null;
  if (/^.+ #\d+$/.test(trimmed) && trimmed.toLowerCase().startsWith(`${base.toLowerCase()} #`)) {
    return null;
  }
  return trimmed;
}

/** True ONLY when the provider explicitly rejected or disabled the credential itself. */
export function isExplicitInvalidKeyCode(code: string | null | undefined): boolean {
  return code === 'credential_rejected' || code === 'credential_disabled';
}

/**
 * Localize structured backend credential error codes strictly into the active UI
 * locale — NEVER concatenates raw English backend `last_verification_error` /
 * `pending_error` strings onto localized status lines, and ONLY suggests
 * replacing the key on explicit `credential_rejected` / `credential_disabled`.
 */
export function localizeCredentialErrorCode(
  code: string | null | undefined,
  locale: Locale,
  context: { operation?: 'connect' | 'replace' | 'resume'; paused?: boolean } = {},
): string | null {
  if (!code) return null;
  switch (code) {
    case 'credential_rejected':
      if (context.operation === 'connect') {
        return translateUI(
          'The provider rejected this API key; no record was created. Check the key and paste again.',
          locale,
        );
      }
      if (context.operation === 'replace') {
        return translateUI(
          context.paused
            ? 'Verification failed. This key remains paused and unchanged.'
            : 'Verification failed. The current key and service state are unchanged.',
          locale,
        );
      }
      return translateUI('The provider rejected this API key. Please replace the key.', locale);
    case 'credential_disabled':
      return translateUI('This API key is disabled at the provider. Please replace the key.', locale);
    case 'region_or_access_restricted':
      return translateUI(
        context.operation === 'connect'
          ? 'Provider access is restricted in this deployment region or network policy. This does not indicate an invalid key.'
          : 'Provider access is restricted in this deployment region or network policy. Saved state is unchanged.',
        locale,
      );
    case 'credential_scope_insufficient':
      return translateUI(
        context.operation === 'replace'
          ? 'The candidate key lacks access to all active models; the current key and service state are unchanged.'
          : 'This key lacks access to all active models; saved state is unchanged.',
        locale,
      );
    case 'credential_quota_or_account_blocked':
      return translateUI(
        context.operation === 'connect'
          ? 'Upstream account quota or billing is unavailable; no record was created.'
          : 'Upstream account quota or billing is unavailable; service state is unchanged.',
        locale,
      );
    case 'probe_execution_uncertain':
      return translateUI(
        'A model check did not confirm its outcome after sending; service is unchanged and no duplicate check was sent.',
        locale,
      );
    case 'verification_budget_exceeded':
      return translateUI(
        'Verification reached its safety spend limit; service state is unchanged.',
        locale,
      );
    case 'retry_exhausted':
      return translateUI(
        'Upstream did not respond across scheduled checks; service state is unchanged and automatic checks have paused.',
        locale,
      );
    case 'upstream_rate_limited':
      return translateUI('Upstream temporarily rate-limited verification; automatic retry is scheduled.', locale);
    case 'upstream_timeout':
      return translateUI('Upstream verification timed out; automatic retry is scheduled.', locale);
    case 'upstream_unreachable':
      return translateUI('Upstream could not be reached; automatic retry is scheduled.', locale);
    case 'upstream_access_temporarily_restricted':
      return translateUI('Upstream temporarily restricted verification; automatic retry is scheduled.', locale);
    case 'upstream_forbidden_unconfirmed':
      return translateUI(
        'Upstream returned an unconfirmed access restriction; service is unchanged and automatic retry is scheduled.',
        locale,
      );
    case 'credential_verification_unconfirmed':
      return translateUI(
        'This endpoint serves its catalog without validating keys; automatic confirmation was skipped and service is unchanged.',
        locale,
      );
    default:
      return translateUI('Verification is pending background confirmation; service state is unchanged.', locale);
  }
}

export type KeyStatusPresentation = {
  primaryLine: string;
  secondaryLine?: string;
  tone: 'default' | 'verifying' | 'paused' | 'warning' | 'danger';
};

/**
 * Derive factual, server-backed, fully localized status copy for one key row:
 * - Uses structured `pending_error_code` / `last_verification_error_code` /
 *   `active_job.last_error_code` exclusively (never raw English strings).
 * - Suggests replacing the key ONLY on explicit `credential_rejected` or
 *   `credential_disabled` — never on HTTP 451 regional restrictions, quota,
 *   scope, uncertain probes, or exhausted retries.
 * - Cooldown expiry states next eligible check time only (never promises recovery).
 * - Displays a scheduled check time ONLY when returned by the server.
 */
export function describeKeyStatus(
  connection: ProviderConnection,
  siblings: ReadonlyArray<ProviderConnection>,
  locale: Locale,
  options: { omitAddedTimestamp?: boolean; nowMs?: number } = {},
): KeyStatusPresentation {
  const colliding = hasDuplicateSuffix(connection, siblings);
  const missingHint = connection.has_credential && !connection.credential_hint;
  const createdStamp = formatCreatedStamp(connection.created_at, locale);
  const createdLabel =
    !options.omitAddedTimestamp && createdStamp
      ? formatLocalizedMessage('Added {0}', [createdStamp], locale)
      : '';
  const scheduledIso =
    connection.pending_next_check_at ||
    connection.next_verification_at ||
    (connection.active_job && ['queued', 'transient_error'].includes(connection.active_job.status)
      ? connection.active_job.next_attempt_at
      : null);
  const scheduledClock = formatShortClock(scheduledIso, locale);

  // Strictly separate the CURRENT EFFECTIVE KEY's own status from a failed
  // candidate replacement attempt (`niu-b5il.48`): a rejected replacement
  // candidate (`active_job.operation === 'replace'`) NEVER implies the current
  // effective key is invalid, never triggers a red alert, and never tells the
  // operator to replace an active working key.
  const hasFailedReplacementAttempt =
    !connection.pending_operation &&
    ((connection.active_job?.operation === 'replace' &&
      connection.active_job.status === 'failed') ||
      (Boolean(connection.pending_error_code) &&
        connection.active_job?.operation === 'replace'));
  const failedReplacementNote = hasFailedReplacementAttempt
    ? translateUI('Last replacement did not pass; current key is unchanged.', locale)
    : null;

  // Current effective key's OWN error code ONLY (never pulled from a `replace` candidate job).
  const currentKeyErrorCode =
    connection.last_verification_error_code ||
    (!hasFailedReplacementAttempt &&
    connection.pending_operation !== 'replace' &&
    connection.active_job?.operation !== 'replace'
      ? connection.pending_error_code || null
      : null);
  const currentKeyErrorOp =
    connection.active_job?.operation === 'connect' || connection.active_job?.operation === 'resume'
      ? connection.active_job.operation
      : undefined;
  const localizedCurrentKeyError = localizeCredentialErrorCode(currentKeyErrorCode, locale, {
    operation: currentKeyErrorOp,
    paused: !connection.enabled,
  });
  const explicitKeyInvalid =
    isExplicitInvalidKeyCode(currentKeyErrorCode) ||
    (connection.verification_status === 'failed' && !currentKeyErrorCode);

  const combineSecondary = (...parts: Array<string | null | undefined>): string | undefined => {
    const filtered = parts.filter((p): p is string => Boolean(p && p.trim()));
    return filtered.length ? filtered.join(' · ') : undefined;
  };

  if (!connection.has_credential) {
    return {
      primaryLine: translateUI('API key not configured', locale),
      tone: 'warning',
    };
  }

  // Active pending replacement, connect, or resume verification
  if (isKeyVerifying(connection)) {
    const startedClock = formatShortClock(
      connection.pending_started_at ||
        connection.verification_started_at ||
        connection.active_job?.started_at,
      locale,
    );
    const pendingOp = (connection.pending_operation || connection.active_job?.operation || undefined) as
      | 'connect'
      | 'replace'
      | 'resume'
      | undefined;
    const opLabel =
      pendingOp === 'replace'
        ? translateUI('Verifying new key', locale)
        : pendingOp === 'resume'
          ? translateUI('Verifying before resume', locale)
          : translateUI('Verifying', locale);
    const parts = [opLabel];
    if (startedClock) {
      parts.push(formatLocalizedMessage('started {0}', [startedClock], locale));
    }
    if (scheduledClock) {
      parts.push(formatLocalizedMessage('next check {0}', [scheduledClock], locale));
    }
    const inFlightError = localizeCredentialErrorCode(
      connection.pending_error_code || connection.active_job?.last_error_code || null,
      locale,
      { operation: pendingOp, paused: !connection.enabled },
    );
    const secondaryParts: string[] = [];
    if (pendingOp === 'replace') {
      secondaryParts.push(
        translateUI(
          connection.enabled ? 'Current key stays active' : 'Key stays paused while verifying',
          locale,
        ),
      );
    }
    if (inFlightError) {
      secondaryParts.push(inFlightError);
    } else if ((colliding || missingHint) && createdLabel) {
      secondaryParts.push(createdLabel);
    }
    return {
      primaryLine: parts.join(' · '),
      secondaryLine: secondaryParts.length ? secondaryParts.join(' · ') : undefined,
      tone: 'verifying',
    };
  }

  // Explicitly paused credential (or connect key awaiting confirmation)
  if (!connection.enabled) {
    if (connection.verification_status === 'transient_error') {
      const parts = [translateUI('Not active yet · awaiting upstream confirmation', locale)];
      if (scheduledClock) {
        parts.push(formatLocalizedMessage('next check {0}', [scheduledClock], locale));
      } else {
        parts.push(translateUI('automatic checks paused', locale));
      }
      return {
        primaryLine: parts.join(' · '),
        secondaryLine: combineSecondary(
          localizedCurrentKeyError || createdLabel,
          failedReplacementNote,
        ),
        tone: 'warning',
      };
    }
    if (explicitKeyInvalid) {
      return {
        primaryLine: translateUI('Paused · key rejected, replace key', locale),
        secondaryLine: combineSecondary(
          localizedCurrentKeyError || createdLabel,
          failedReplacementNote,
        ),
        tone: 'danger',
      };
    }
    const parts = [translateUI('Paused · not receiving new requests', locale)];
    if ((colliding || missingHint) && createdLabel) {
      parts.push(createdLabel);
    }
    return {
      primaryLine: parts.join(' · '),
      secondaryLine: combineSecondary(localizedCurrentKeyError, failedReplacementNote),
      tone: localizedCurrentKeyError ? 'warning' : 'paused',
    };
  }

  // Enabled key with explicit credential rejection of the CURRENT EFFECTIVE KEY ONLY
  if (explicitKeyInvalid) {
    return {
      primaryLine: translateUI('Key rejected · replace key', locale),
      secondaryLine: combineSecondary(
        localizedCurrentKeyError || createdLabel,
        failedReplacementNote,
      ),
      tone: 'danger',
    };
  }

  // Enabled key isolated or cooling down (AV1 .127: use durable revalidation_next_check_at,
  // NEVER show an elapsed time as next check, and never conflate with 6h discovery schedule).
  if (connection.cooling_down) {
    const nowMs = options.nowMs ?? Date.now();
    const revalIso = connection.revalidation_next_check_at ?? null;
    const revalMs = revalIso ? Date.parse(revalIso) : Number.NaN;
    const revalDue = Number.isFinite(revalMs) && revalMs <= nowMs + 1000;
    const isAuthRejected = connection.isolation_cause === 'authentication_rejected';
    const nextClock = !revalDue ? formatShortClock(revalIso, locale) : '';
    const fallbackCooldownIso =
      !connection.requires_recovery_evidence && !revalIso ? connection.cooldown_until ?? null : null;
    const fallbackMs = fallbackCooldownIso ? Date.parse(fallbackCooldownIso) : Number.NaN;
    const fallbackClock =
      Number.isFinite(fallbackMs) && fallbackMs > nowMs + 1000
        ? formatShortClock(fallbackCooldownIso, locale)
        : '';
    const primaryLine =
      connection.revalidation_checking || revalDue
        ? isAuthRejected
          ? translateUI('Verification failed · re-checking automatically now', locale)
          : translateUI('Re-checking automatically now', locale)
        : nextClock
          ? isAuthRejected
            ? formatLocalizedMessage('Verification failed · auto re-check {0}', [nextClock], locale)
            : formatLocalizedMessage('Cooling down · auto re-check {0}', [nextClock], locale)
          : fallbackClock
            ? formatLocalizedMessage('Cooling down · next check {0}', [fallbackClock], locale)
            : isAuthRejected
              ? translateUI('Verification failed · awaiting automatic re-check', locale)
              : translateUI('Cooling down', locale);
    return {
      primaryLine,
      secondaryLine: combineSecondary(
        localizedCurrentKeyError || ((colliding || missingHint) && createdLabel ? createdLabel : null),
        failedReplacementNote,
      ),
      tone: isAuthRejected ? 'danger' : 'warning',
    };
  }

  // AV1 .127 (342): Distinguish durable automatic revalidation pass from an older discovery time.
  const revalPassedClock =
    connection.last_revalidation_outcome === 'recovered' && connection.last_revalidation_at
      ? formatShortClock(connection.last_revalidation_at, locale)
      : '';
  const revalPassedLabel = revalPassedClock
    ? formatLocalizedMessage('Automatic re-check passed at {0}', [revalPassedClock], locale)
    : null;
  const revalAtMs = connection.last_revalidation_at ? Date.parse(connection.last_revalidation_at) : Number.NaN;
  const usedAtMs = connection.last_used_at ? Date.parse(connection.last_used_at) : Number.NaN;

  // Active healthy key: show business last_used_at separately from verification
  if (connection.last_used_at) {
    if (revalPassedLabel && Number.isFinite(revalAtMs) && Number.isFinite(usedAtMs) && revalAtMs > usedAtMs) {
      return {
        primaryLine: revalPassedLabel,
        secondaryLine: combineSecondary(
          formatLocalizedMessage('Last used · {0}', [formatLastUsedStamp(connection.last_used_at, locale)], locale),
          localizedCurrentKeyError,
          failedReplacementNote,
        ),
        tone: localizedCurrentKeyError ? 'warning' : 'default',
      };
    }
    const used = formatLastUsedStamp(connection.last_used_at, locale);
    const parts = [formatLocalizedMessage('Last used · {0}', [used], locale)];
    if ((colliding || missingHint) && createdLabel) {
      parts.push(createdLabel);
    }
    return {
      primaryLine: parts.join(' · '),
      secondaryLine: combineSecondary(revalPassedLabel, localizedCurrentKeyError, failedReplacementNote),
      tone: localizedCurrentKeyError ? 'warning' : 'default',
    };
  }

  if (revalPassedLabel) {
    return {
      primaryLine: revalPassedLabel,
      secondaryLine: combineSecondary(
        (colliding || missingHint) && createdLabel ? createdLabel : null,
        localizedCurrentKeyError,
        failedReplacementNote,
      ),
      tone: localizedCurrentKeyError ? 'warning' : 'default',
    };
  }

  if (colliding || missingHint) {
    const parts: string[] = [];
    if (createdLabel) parts.push(createdLabel);
    parts.push(
      translateUI(
        connection.verification_status === 'verified'
          ? 'Verified · no business calls yet'
          : 'Saved · no business calls yet',
        locale,
      ),
    );
    return {
      primaryLine: parts.join(' · '),
      secondaryLine: combineSecondary(localizedCurrentKeyError, failedReplacementNote),
      tone: localizedCurrentKeyError ? 'warning' : 'default',
    };
  }

  if (connection.verification_status === 'verified') {
    return {
      primaryLine: translateUI('Verified · no business calls yet', locale),
      secondaryLine: combineSecondary(localizedCurrentKeyError, failedReplacementNote),
      tone: localizedCurrentKeyError ? 'warning' : 'default',
    };
  }

  return {
    primaryLine: createdLabel
      ? `${createdLabel} · ${translateUI('Saved · no business calls yet', locale)}`
      : translateUI('Saved · no business calls yet', locale),
    secondaryLine: combineSecondary(localizedCurrentKeyError, failedReplacementNote),
    tone: localizedCurrentKeyError ? 'warning' : 'default',
  };
}

/**
 * AV1 .126 (339): Report a duplicate replacement candidate by its authorized key label
 * and masked hint, disambiguating suffix collisions with creation time.
 */
export function formatDuplicateKeyFeedback(
  matched: Pick<ProviderConnection, 'id' | 'key_ordinal' | 'credential_hint' | 'created_at'> | null | undefined,
  locale: Locale,
  options: { includeDisambiguation?: boolean } = {},
): string {
  if (!matched) {
    return translateUI(
      'This API key is already saved on this provider. Original key and current service are unchanged.',
      locale,
    );
  }
  const ordinal = typeof matched.key_ordinal === 'number' && matched.key_ordinal > 0 ? matched.key_ordinal : null;
  const hint = matched.credential_hint?.trim() || '';
  const added = options.includeDisambiguation && matched.created_at
    ? formatCreatedStamp(matched.created_at, locale)
    : '';
  if (ordinal && hint) {
    return added
      ? formatLocalizedMessage(
          'Already saved as Key {0}, suffix {1} (added {2}). Original key is unchanged.',
          [ordinal, hint, added],
          locale,
        )
      : formatLocalizedMessage(
          'Already saved as Key {0}, suffix {1}. Original key is unchanged.',
          [ordinal, hint],
          locale,
        );
  }
  if (ordinal) {
    return added
      ? formatLocalizedMessage(
          'Already saved as Key {0} (added {1}). Original key is unchanged.',
          [ordinal, added],
          locale,
        )
      : formatLocalizedMessage('Already saved as Key {0}. Original key is unchanged.', [ordinal], locale);
  }
  return translateUI(
    'This API key is already saved on this provider. Original key and current service are unchanged.',
    locale,
  );
}

/**
 * AV1 .126 (340): Localize rejected replacement candidate error classes cleanly without
 * ever leaking raw English backend messages into the localized UI.
 */
export function localizeReplaceCandidateError(
  errorCode: string | null | undefined,
  providerName: string | null | undefined,
  locale: Locale,
): string {
  const name = providerName?.trim() || '';
  switch (errorCode) {
    case 'credential_rejected':
    case 'authentication_rejected':
    case 'invalid_api_key':
      return name
        ? formatLocalizedMessage('{0} rejected the new key. Original key is unchanged.', [name], locale)
        : translateUI('The provider rejected the new key. Original key is unchanged.', locale);
    case 'credential_disabled':
      return name
        ? formatLocalizedMessage('This new key is disabled at {0}. Original key is unchanged.', [name], locale)
        : translateUI('This new key is disabled at the provider. Original key is unchanged.', locale);
    case 'credential_scope_insufficient':
      return translateUI(
        'The candidate key lacks access to all active models; the current key and service state are unchanged.',
        locale,
      );
    case 'region_or_access_restricted':
      return translateUI(
        'Provider access is restricted in this deployment region or network policy. Saved state is unchanged.',
        locale,
      );
    case 'credential_quota_or_account_blocked':
      return translateUI(
        'Upstream account quota or billing is unavailable; service state is unchanged.',
        locale,
      );
    case 'upstream_rate_limited':
    case 'rate_limited':
      return translateUI(
        'Upstream temporarily rate-limited verification. Original key is unchanged; try again shortly.',
        locale,
      );
    case 'upstream_timeout':
    case 'upstream_unreachable':
      return translateUI(
        'Could not reach the provider to verify the new key. Original key is unchanged.',
        locale,
      );
    case 'probe_execution_uncertain':
      return translateUI(
        'A model check did not confirm its outcome after sending; service is unchanged and no duplicate check was sent.',
        locale,
      );
    default:
      return name
        ? formatLocalizedMessage('{0} did not accept the new key. Original key is unchanged.', [name], locale)
        : translateUI('The new key could not be verified. Original key is unchanged.', locale);
  }
}

export type CredentialFeedback = {
  banner?: string;
  error?: string;
  highlightConnectionId?: string | null;
};

/**
 * Derive factual user feedback for connect/replace/resume responses strictly from
 * returned job terminal status and real server vendor state — NEVER treating
 * `outcome === 'idempotent'` as success on its own, and NEVER claiming a paused
 * key is continuing service while verifying replacement.
 */
export function resolveConnectFeedback(
  providerName: string,
  result: PresetKeyConnectResponse,
  locale: Locale,
): CredentialFeedback {
  if (result.outcome === 'duplicate' || result.duplicate) {
    return {
      banner:
        typeof result.data?.key_ordinal === 'number' && result.data.key_ordinal > 0
          ? formatDuplicateKeyFeedback(result.data, locale, { includeDisambiguation: true })
          : translateUI('This key already exists; no changes were made.', locale),
      highlightConnectionId: result.data?.id ?? null,
    };
  }
  const jobStatus = result.job?.status;
  if (
    result.outcome === 'created' ||
    (result.outcome === 'idempotent' && jobStatus === 'succeeded')
  ) {
    return {
      banner: formatLocalizedMessage('{0} connected.', [providerName], locale),
      highlightConnectionId: null,
    };
  }
  if (result.outcome === 'idempotent' && jobStatus === 'failed') {
    const localized = localizeCredentialErrorCode(result.job?.last_error_code, locale, {
      operation: 'connect',
    });
    return {
      error:
        localized ??
        translateUI(
          'The provider rejected this API key; no record was created. Check the key and paste again.',
          locale,
        ),
      highlightConnectionId: null,
    };
  }
  if (result.outcome === 'idempotent' && jobStatus === 'canceled') {
    return {
      banner: translateUI(
        'This submission was superseded by a newer change. Review the latest state before submitting again.',
        locale,
      ),
      highlightConnectionId: null,
    };
  }
  if (result.outcome === 'verification_uncertain') {
    return {
      banner: translateUI(
        'A model check did not confirm its outcome after sending; service is unchanged and no duplicate check was sent.',
        locale,
      ),
      highlightConnectionId: null,
    };
  }
  if (
    result.outcome === 'pending_verification' ||
    result.outcome === 'in_progress' ||
    (result.outcome === 'idempotent' &&
      (jobStatus === 'queued' || jobStatus === 'running' || jobStatus === 'transient_error'))
  ) {
    return {
      banner: formatLocalizedMessage(
        '{0} key submitted and queued for automatic verification.',
        [providerName],
        locale,
      ),
      highlightConnectionId: null,
    };
  }
  if (result.data?.has_credential && result.data.enabled && !isKeyVerifying(result.data)) {
    return {
      banner: formatLocalizedMessage('{0} connected.', [providerName], locale),
      highlightConnectionId: null,
    };
  }
  return {
    banner: translateUI('Latest server state refreshed.', locale),
    highlightConnectionId: null,
  };
}

export function resolveReplaceFeedback(
  providerName: string,
  result: ReplaceKeyResponse,
  wasPaused: boolean,
  locale: Locale,
): CredentialFeedback {
  if (result.outcome === 'duplicate' || result.duplicate) {
    return {
      banner: formatDuplicateKeyFeedback(result.data, locale, { includeDisambiguation: true }),
      highlightConnectionId: result.data?.id ?? null,
    };
  }
  if (result.outcome === 'already_recovered') {
    const recoveredClock = formatShortClock(result.recovered_at, locale);
    return {
      banner: recoveredClock
        ? formatLocalizedMessage(
            'Automatic verification passed at {0}. The original key is available again; no replacement is needed.',
            [recoveredClock],
            locale,
          )
        : translateUI(
            'Automatic verification passed. The original key is available again; no replacement is needed.',
            locale,
          ),
      highlightConnectionId: result.data?.id ?? null,
    };
  }
  const paused = result.data ? !result.data.enabled : wasPaused;
  const jobStatus = result.job?.status;
  if (
    result.outcome === 'replaced' ||
    (result.outcome === 'idempotent' && jobStatus === 'succeeded')
  ) {
    return {
      banner: paused
        ? formatLocalizedMessage('Key replaced for {0}. This key remains paused.', [providerName], locale)
        : formatLocalizedMessage('Key replaced for {0}.', [providerName], locale),
      highlightConnectionId: null,
    };
  }
  if (result.outcome === 'idempotent' && jobStatus === 'failed') {
    const localized = localizeCredentialErrorCode(result.job?.last_error_code, locale, {
      operation: 'replace',
      paused,
    });
    return {
      error:
        localized ??
        translateUI(
          paused
            ? 'Verification failed. This key remains paused and unchanged.'
            : 'Verification failed. The current key and service state are unchanged.',
          locale,
        ),
      highlightConnectionId: null,
    };
  }
  if (result.outcome === 'idempotent' && jobStatus === 'canceled') {
    return {
      banner: translateUI(
        'This submission was superseded by a newer change. Review the latest state before submitting again.',
        locale,
      ),
      highlightConnectionId: null,
    };
  }
  if (result.outcome === 'verification_uncertain') {
    return {
      banner: translateUI(
        paused
          ? 'Replacement verification paused for reconciliation. This key remains paused.'
          : 'Replacement verification paused for reconciliation. Current key remains active.',
        locale,
      ),
      highlightConnectionId: null,
    };
  }
  if (
    result.outcome === 'pending_verification' ||
    result.outcome === 'in_progress' ||
    (result.outcome === 'idempotent' &&
      (jobStatus === 'queued' || jobStatus === 'running' || jobStatus === 'transient_error'))
  ) {
    return {
      banner: paused
        ? formatLocalizedMessage(
            'Replacement verification queued for {0}. This key remains paused until resumed.',
            [providerName],
            locale,
          )
        : formatLocalizedMessage(
            'Replacement verification queued for {0}. Current service continues uninterrupted.',
            [providerName],
            locale,
          ),
      highlightConnectionId: null,
    };
  }
  return {
    banner: translateUI('Latest server state refreshed.', locale),
    highlightConnectionId: null,
  };
}

export function resolveResumeFeedback(
  keyLabel: string,
  result: ResumeKeyResponse,
  locale: Locale,
): CredentialFeedback {
  const jobStatus = result.job?.status;
  if (
    result.outcome === 'resumed' ||
    (result.outcome === 'idempotent' && jobStatus === 'succeeded') ||
    (result.outcome === 'idempotent' && !jobStatus && result.data?.enabled === true)
  ) {
    const count = result.recovered_models?.length ?? 0;
    return {
      banner:
        count > 0
          ? formatLocalizedMessage('Resumed {0} · {1} model(s) active.', [keyLabel, count], locale)
          : formatLocalizedMessage('Resumed {0}.', [keyLabel], locale),
    };
  }
  if (result.outcome === 'idempotent' && jobStatus === 'failed') {
    const localized = localizeCredentialErrorCode(result.job?.last_error_code, locale, {
      operation: 'resume',
      paused: true,
    });
    return {
      error:
        localized ??
        translateUI('The provider rejected this API key. Please replace the key.', locale),
    };
  }
  if (result.outcome === 'idempotent' && jobStatus === 'canceled') {
    return {
      banner: translateUI(
        'This submission was superseded by a newer change. Review the latest state before submitting again.',
        locale,
      ),
    };
  }
  if (result.outcome === 'verification_uncertain') {
    return {
      banner: translateUI(
        'Resume verification paused for reconciliation. Key remains paused.',
        locale,
      ),
    };
  }
  if (
    result.outcome === 'pending_verification' ||
    result.outcome === 'in_progress' ||
    (result.outcome === 'idempotent' &&
      (jobStatus === 'queued' || jobStatus === 'running' || jobStatus === 'transient_error'))
  ) {
    return {
      banner: formatLocalizedMessage(
        'Resume verification queued for {0}. Key remains paused until verified.',
        [keyLabel],
        locale,
      ),
    };
  }
  return {
    banner: translateUI('Latest server state refreshed.', locale),
  };
}
