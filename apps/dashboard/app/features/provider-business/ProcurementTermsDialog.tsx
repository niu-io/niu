import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { IconChevronDown } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Label } from '@/components/ui/label';
import { Textarea } from '@/components/ui/textarea';
import { useLocale as useUILocale, type Locale } from '@/shell/ui-locale';
import {
  formatCreatedStamp,
  formatKeyIdentity,
  formatLastUsedStamp,
} from '@/features/providers/components/key-display';
import {
  isScheduledTimeDue,
  useScheduledDueRefresh,
} from '@/features/providers/useScheduledDueRefresh';
import {
  authorizeProviderProcurementTerms,
  createCommercialSellingPolicy,
  createIdempotencyKey,
  listCommercialSellingPolicies,
  listProviderProcurementTerms,
  previewProviderProcurementTerms,
  ProviderRequestError,
  writeMayHaveCommitted,
  type ProviderCurrentActiveAgreement,
  type ProviderKeyAccount,
  type ProviderProcurementTermsInput,
  type ProviderProcurementTermsListResponse,
  type ProviderProcurementTermsPreviewResponse,
  type ProviderProcurementTermsRecord,
  type SellingAuthorizationInput,
  type WorkspaceSellingTarget,
} from '@/features/providers/api';
import {
  buildAgreementConflictCopy,
  doesLiveAgreementFulfillDraft,
  recordToCurrentActiveAgreement,
} from './agreement-conflict';
import {
  buildAgreementScopeSummary,
  hasCollidingKeySuffix,
  isMissingProcurementAgreementModel,
  joinReadableNames,
  resolveScopedDiscoveredModels,
} from './agreement-scope';
import {
  formatDurableCheckTime,
  resolveKeyAgreementReadback,
} from './key-agreement-readback';
import { blockRepeatedButtonActivation } from '@/features/retail-pricing/price-impact';

const CONFLICT_RETRY_DELAYS_MS = [2000, 4000, 8000, 15000, 30000] as const;
const UNCERTAIN_RETRY_DELAYS_MS = [2500, 5000, 10000, 15000, 30000] as const;

type AgreementConflictState =
  | {
      kind: 'reconciling';
      retrying: boolean;
    }
  | {
      kind: 'divergent';
      liveAgreement: ProviderCurrentActiveAgreement;
      reviewedPreviewDigest: string;
      reviewedPriorVersion: number;
      reviewedCredentialVersion: number | null;
      reviewedAccountScopeKey: string;
      reviewedScopeKey: string;
    }
  | {
      kind: 'already_fulfilled';
      liveAgreement: ProviderCurrentActiveAgreement;
    }
  | {
      kind: 'incompatible';
      reason: 'credential_changed' | 'credential_paused' | 'scope_changed' | 'permission_lost' | 'unavailable';
      message: string;
    };

function formatCalendarDateLabel(yyyyMmDd: string, locale: string): string {
  const parts = yyyyMmDd.split('-').map(Number);
  if (parts.length !== 3 || parts.some(n => !Number.isFinite(n))) return yyyyMmDd;
  const [y, m, d] = parts;
  if (locale === 'zh-CN') return `${y} 年 ${m} 月 ${d} 日`;
  const dt = new Date(Date.UTC(y, m - 1, d));
  return new Intl.DateTimeFormat(locale, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    timeZone: 'UTC',
  }).format(dt);
}

function formatAddonBreakdownExample(
  currency: string,
  breakdown: NonNullable<
    NonNullable<ProviderProcurementTermsPreviewResponse['data']['readback']>['addon_fee_breakdown']
  >,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): string {
  const basePct = Number((breakdown.base_bps / 100).toFixed(2));
  const feeAmt = breakdown.fee_example_amount;
  const unit = currency === 'USD' ? '$' : `${currency} `;
  return breakdown.fee_base === 'discounted'
    ? format('For example, at {0}100 official list, discounted {0}{1}, plus {0}{2} fee on discounted price.', [
        unit,
        basePct,
        feeAmt,
      ])
    : format('For example, at {0}100 official list, discounted {0}{1}, plus {0}{2} fee on list price.', [
        unit,
        basePct,
        feeAmt,
      ]);
}

function formatRatioExample(
  currency: string,
  examplePayable: string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): string {
  const unit = currency === 'USD' ? '$' : `${currency} `;
  return format('For example, at {0}100 official list, purchase cost is {0}{1}.', [
    unit,
    examplePayable,
  ]);
}

function formatCurrencyAmount(amountDisplay: string, currency: string, locale: string): string {
  if (currency === 'USD') {
    return locale === 'zh-CN' ? `${amountDisplay} 美元` : `$${amountDisplay}`;
  }
  if (currency === 'CNY') {
    return locale === 'zh-CN' ? `${amountDisplay} 元` : `CNY ${amountDisplay}`;
  }
  if (currency === 'EUR') {
    return locale === 'zh-CN' ? `${amountDisplay} 欧元` : `€${amountDisplay}`;
  }
  return `${currency} ${amountDisplay}`;
}

function formatResumedBaselineNote(
  rb: NonNullable<
    NonNullable<ProviderProcurementTermsPreviewResponse['data']['readback']>['resumed_baseline']
  >,
  locale: string,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): string | null {
  const dt = new Date(rb.resumes_at);
  if (!Number.isFinite(dt.getTime())) return null;
  if (locale === 'zh-CN') {
    const month = dt.getUTCMonth() + 1;
    const rate =
      rb.zhe_label_zh ||
      (rb.payable_percent ? format('{0}% of official list', [rb.payable_percent]) : t('the prior agreement', '原约定'));
    return `${month} 月起恢复${rate}。`;
  }
  const dateStr = new Intl.DateTimeFormat(locale, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    timeZone: 'UTC',
  }).format(dt);
  const rate = rb.payable_percent
    ? format('{0}% of official list', [rb.payable_percent])
    : t('the prior agreement', '原约定');
  return format('Resumes {0} starting {1}.', [rate, dateStr]);
}

function formatPreviewCost(
  preview: ProviderProcurementTermsPreviewResponse['data'],
  locale: string,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): string {
  const rb = preview.readback;
  if (rb && rb.payable_bps != null && rb.payable_percent != null) {
    if (locale === 'zh-CN') {
      return rb.zhe_label_zh
        ? `官方价${rb.zhe_label_zh}`
        : `官方价的 ${rb.payable_percent}%`;
    }
    return format('{0}% of official list', [rb.payable_percent]);
  }
  if (preview.basis_kind === 'discount_off_official' && preview.discount_bps != null) {
    const pct = Number((preview.discount_bps / 100).toFixed(2));
    return format('{0}% of official list', [pct]);
  }
  if (preview.basis_kind === 'official_list') {
    return t('Official list price', '厂商官方价');
  }
  if (
    preview.fixed_prompt_per_million === '0' &&
    preview.fixed_completion_per_million === '0'
  ) {
    const sym = preview.currency === 'USD' ? '$' : `${preview.currency} `;
    return `${sym}0.00`;
  }
  if (
    preview.fixed_prompt_per_million != null &&
    preview.fixed_completion_per_million != null
  ) {
    return `${preview.currency} ${preview.fixed_prompt_per_million} / ${preview.fixed_completion_per_million} /1M`;
  }
  return t('Needs details', '需补充说明');
}

function formatPersistedKeyLabel(
  key: {
    key_ordinal?: number | null;
    credential_hint?: string | null;
    created_at?: string | null;
  },
  locale: Locale,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): { title: string; addedLine: string | null } {
  const title =
    typeof key.key_ordinal === 'number' && key.key_ordinal > 0
      ? formatKeyIdentity(
          {
            has_credential: true,
            key_ordinal: key.key_ordinal,
            credential_hint: key.credential_hint,
          },
          locale,
          key.key_ordinal,
        )
      : key.credential_hint
        ? key.credential_hint
        : t('API key', 'API 密钥');
  const added = formatLastUsedStamp(key.created_at ?? null, locale) || formatCreatedStamp(key.created_at ?? null, locale);
  return {
    title,
    addedLine: added ? format('Added {0}', [added]) : null,
  };
}

/**
 * Reusable single-level in-place dialog for adding or updating account purchase terms
 * (AB1 .89 / AC1 .90 246 / Z1 231 / W1 208–210 / P0 .77 / P0 .78 / N1 151 / Q1 164–167).
 *
 * Hard commercial & identity invariants:
 * - Target key identity ALWAYS uses persisted `key_ordinal` and `created_at` from the
 *   server — NEVER derived from filtered/enabled list index position.
 * - When opened for a specific key (`targetVendorId`), target is locked and the manual
 *   key picker is hidden; `expected_preview_digest`, `expected_credential_version`, and
 *   `expected_prior_term_version` are enforced on commit so stale writes fail safely
 *   without reassigning the draft.
 * - Plain-language read-back (AB1 239–242) shows exact ratio & per-100 currency example
 *   before saving, preserves partial input on ambiguity/range/add-on fees, and never
 *   coerces surcharges above official list price into smaller discounts.
 * - Saving purchase terms NEVER creates or extends a customer selling policy or
 *   workspace waiver by default (`includeSellingAuth` ALWAYS starts `false`).
 */
export function ProcurementTermsDialog({
  open,
  token,
  providerId,
  providerName,
  targetVendorId = null,
  targetKeyOrdinal = null,
  targetKeyHint = null,
  targetKeyCreatedAt = null,
  targetCredentialVersion = null,
  existingAgreementLabel = null,
  initialClauseText = null,
  initialMode = 'edit',
  readOnly = false,
  onClose,
  onCloseAutoFocus,
  onSaved,
  onConflictRefresh,
}: {
  open: boolean;
  token: string;
  providerId: string;
  providerName: string;
  targetVendorId?: string | null;
  targetKeyOrdinal?: number | null;
  targetKeyHint?: string | null;
  targetKeyCreatedAt?: string | null;
  targetCredentialVersion?: number | null;
  existingAgreementLabel?: string | null;
  initialClauseText?: string | null;
  initialMode?: 'view' | 'edit';
  readOnly?: boolean;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onSaved?: (outcome: {
    authorizedWaiver: boolean;
    savedAsDraft?: boolean;
    workspaceName?: string;
    targetVendorId?: string | null;
    savedTerm?: ProviderProcurementTermsRecord | null;
    referenceStatus?: string | null;
  }) => void;
  onConflictRefresh?: () => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const [dialogMode, setDialogMode] = useState<'view' | 'edit'>(initialMode);
  const [termsInfo, setTermsInfo] = useState<ProviderProcurementTermsListResponse | null>(null);
  const [workspaces, setWorkspaces] = useState<WorkspaceSellingTarget[]>([]);
  const [selectedVendorId, setSelectedVendorId] = useState(targetVendorId ?? '');
  const [clauseText, setClauseText] = useState('');
  const [preview, setPreview] = useState<ProviderProcurementTermsPreviewResponse['data'] | null>(null);
  // P0 .78 / W1 209: NEVER pre-check selling authorization or workspace waiver!
  const [includeSellingAuth, setIncludeSellingAuth] = useState(false);
  const [selectedWorkspaceId, setSelectedWorkspaceId] = useState('');
  const [previewBusy, setPreviewBusy] = useState(false);
  const [confirmBusy, setConfirmBusy] = useState(false);
  const [dialogError, setDialogError] = useState('');
  const [conflictState, setConflictState] = useState<AgreementConflictState | null>(null);
  const [uncertainDelivery, setUncertainDelivery] = useState(false);
  const idemKeyRef = useRef<string | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const previewSeqRef = useRef(0);
  const submittingRef = useRef(false);
  const mountedRef = useRef(true);
  const conflictGuardUntilRef = useRef(0);
  const conflictAbortRef = useRef<AbortController | null>(null);
  const conflictTimerRef = useRef<number | null>(null);
  const conflictAttemptRef = useRef(0);
  const uncertainTimerRef = useRef<number | null>(null);
  const uncertainAttemptRef = useRef(0);
  const pendingSubmissionRef = useRef<{
    payload: ProviderProcurementTermsInput;
    idempotencyKey: string;
    savingDraft: boolean;
    authorizedWaiver: boolean;
    workspaceName?: string;
    effectiveVendorId: string;
    referenceStatus?: string | null;
  } | null>(null);
  const openedTargetRef = useRef<{
    vendorId: string;
    credentialVersion: number | null;
    accountScopeKey: string | null;
  } | null>(null);
  const conflictStateRef = useRef<AgreementConflictState | null>(null);
  conflictStateRef.current = conflictState;
  const includeSellingAuthRef = useRef(false);
  includeSellingAuthRef.current = includeSellingAuth;
  const [autoLockedVendorId, setAutoLockedVendorId] = useState<string | null>(null);
  const isTargetLocked = Boolean(targetVendorId || autoLockedVendorId);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      conflictAbortRef.current?.abort();
      if (conflictTimerRef.current !== null) window.clearTimeout(conflictTimerRef.current);
      if (uncertainTimerRef.current !== null) window.clearTimeout(uncertainTimerRef.current);
    };
  }, []);

  // Load current provider keys, discovered models, and eligible workspaces when opened.
  useEffect(() => {
    if (!open || !token || !providerId) return;
    const controller = new AbortController();
    conflictAbortRef.current?.abort();
    if (conflictTimerRef.current !== null) {
      window.clearTimeout(conflictTimerRef.current);
      conflictTimerRef.current = null;
    }
    if (uncertainTimerRef.current !== null) {
      window.clearTimeout(uncertainTimerRef.current);
      uncertainTimerRef.current = null;
    }
    setDialogError('');
    setConflictState(null);
    setUncertainDelivery(false);
    setDialogMode(initialMode);
    setClauseText(initialClauseText ?? '');
    setPreview(null);
    setIncludeSellingAuth(false);
    setSelectedVendorId(targetVendorId ?? '');
    setAutoLockedVendorId(null);
    idemKeyRef.current = null;
    pendingSubmissionRef.current = null;
    conflictAttemptRef.current = 0;
    uncertainAttemptRef.current = 0;
    conflictGuardUntilRef.current = 0;
    openedTargetRef.current = targetVendorId
      ? {
          vendorId: targetVendorId,
          credentialVersion: targetCredentialVersion ?? null,
          accountScopeKey: null,
        }
      : null;
    previewSeqRef.current += 1;

    Promise.all([
      listProviderProcurementTerms(token, providerId, controller.signal),
      listCommercialSellingPolicies(token, controller.signal),
    ])
      .then(([tRes, pRes]) => {
        if (controller.signal.aborted) return;
        setTermsInfo(tRes);
        const enabledKeys = Array.isArray(tRes?.enabled_keys) ? tRes.enabled_keys : [];
        let resolvedVendor = targetVendorId ?? '';
        if (targetVendorId) {
          setSelectedVendorId(targetVendorId);
          setAutoLockedVendorId(null);
        } else {
          // AC1 .90 (246): When exactly one enabled key lacks procurement terms (while sibling
          // keys already have active agreements), lock directly to that single target read-only
          // with a single textarea instead of making the operator choose from a key dropdown.
          const awaitingVendorIds = Array.from(
            new Set(
              (Array.isArray(tRes?.discovered_models) ? tRes.discovered_models : [])
                .filter(
                  m =>
                    isMissingProcurementAgreementModel(m) &&
                    enabledKeys.some(k => k.vendor_id === m.vendor_id),
                )
                .map(m => m.vendor_id),
            ),
          );
          if (awaitingVendorIds.length === 1) {
            resolvedVendor = awaitingVendorIds[0];
            setSelectedVendorId(resolvedVendor);
            setAutoLockedVendorId(resolvedVendor);
          } else if (enabledKeys.length === 1) {
            resolvedVendor = enabledKeys[0].vendor_id;
            setSelectedVendorId(resolvedVendor);
            setAutoLockedVendorId(resolvedVendor);
          } else {
            resolvedVendor = '';
            setSelectedVendorId('');
            setAutoLockedVendorId(null);
          }
        }
        if (resolvedVendor) {
          const matchedKey = (tRes?.keys ?? enabledKeys).find(k => k.vendor_id === resolvedVendor);
          openedTargetRef.current = {
            vendorId: resolvedVendor,
            credentialVersion:
              matchedKey?.credential_version ?? targetCredentialVersion ?? null,
            accountScopeKey: null,
          };
        }
        const ws = Array.isArray(pRes?.workspaces) ? pRes.workspaces : [];
        setWorkspaces(ws);
        // Never silently pick first workspace when multiple workspaces exist!
        setSelectedWorkspaceId(ws.length === 1 ? ws[0].project_id : '');
      })
      .catch(() => {
        if (controller.signal.aborted) return;
        setDialogError(uiT('Could not load provider terms context.', '暂时无法加载当前供应商的条款信息。'));
      });

    const raf =
      initialMode === 'edit' ? requestAnimationFrame(() => textareaRef.current?.focus()) : null;
    return () => {
      controller.abort();
      if (raf !== null) cancelAnimationFrame(raf);
    };
  }, [open, token, providerId, targetVendorId, targetCredentialVersion, initialClauseText, initialMode, uiT]);

  // BZ1 (.163, 457): While viewing a saved agreement, reconcile automatically across open
  // tabs, on focus/return, and when the durable next-check time becomes due.
  const refreshTermsSnapshot = useCallback(() => {
    if (!open || !token || !providerId) return;
    void listProviderProcurementTerms(token, providerId)
      .then(tRes => {
        if (!mountedRef.current) return;
        setTermsInfo(tRes);
      })
      .catch(() => {
        /* keep last authoritative snapshot */
      });
  }, [open, providerId, token]);

  useEffect(() => {
    if (!open || dialogMode !== 'view') return;
    const onFocus = () => {
      if (document.visibilityState === 'hidden') return;
      refreshTermsSnapshot();
    };
    window.addEventListener('focus', onFocus);
    window.addEventListener('niu:provider-connections-updated', refreshTermsSnapshot);
    document.addEventListener('visibilitychange', onFocus);
    return () => {
      window.removeEventListener('focus', onFocus);
      window.removeEventListener('niu:provider-connections-updated', refreshTermsSnapshot);
      document.removeEventListener('visibilitychange', onFocus);
    };
  }, [dialogMode, open, refreshTermsSnapshot]);

  // Debounced live local-server preview (W1 208–209).
  // BW1 (.164 P0): Automatic preview NEVER clears an active conflictState!
  const runPreview = useCallback(
    async (text: string, vendorId: string): Promise<ProviderProcurementTermsPreviewResponse['data'] | null> => {
      const trimmed = text.trim();
      if (!trimmed || !token || !providerId) {
        setPreview(null);
        return null;
      }
      const seq = ++previewSeqRef.current;
      setPreviewBusy(true);
      setDialogError('');
      try {
        const res = await previewProviderProcurementTerms(token, providerId, {
          clause_text: trimmed,
          ...(vendorId ? { vendor_id: vendorId } : {}),
        });
        if (seq !== previewSeqRef.current) return null;
        setPreview(res.data);

        // Pin initial opened target account scope before any conflict occurs.
        if (!conflictStateRef.current) {
          const prevOpened = openedTargetRef.current;
          openedTargetRef.current = {
            vendorId: prevOpened?.vendorId || res.data.target_key?.vendor_id || vendorId,
            credentialVersion:
              prevOpened?.credentialVersion ?? res.data.target_key?.credential_version ?? null,
            accountScopeKey: prevOpened?.accountScopeKey ?? res.data.account_scope_key,
          };
        } else if (conflictStateRef.current.kind === 'divergent') {
          // User edited draft while reviewing a conflict — keep conflict explicit and
          // re-evaluate semantic equivalence or updated diff against the live server agreement!
          const live =
            res.data.current_active_agreement ?? conflictStateRef.current.liveAgreement;
          if (doesLiveAgreementFulfillDraft(live, res.data) && !includeSellingAuthRef.current) {
            setConflictState({ kind: 'already_fulfilled', liveAgreement: live });
          } else {
            setConflictState({
              kind: 'divergent',
              liveAgreement: live,
              reviewedPreviewDigest: res.data.preview_digest ?? '',
              reviewedPriorVersion: res.data.prior_active_term_version ?? live.version,
              reviewedCredentialVersion: res.data.target_key?.credential_version ?? null,
              reviewedAccountScopeKey: res.data.account_scope_key,
              reviewedScopeKey: res.data.scope_key,
            });
          }
        }

        const proposalWs = res.data.selling_authorization_proposal?.workspaces;
        if (Array.isArray(proposalWs) && proposalWs.length > 0) {
          setWorkspaces(proposalWs);
          if (proposalWs.length === 1) {
            setSelectedWorkspaceId(proposalWs[0].project_id);
          } else {
            setSelectedWorkspaceId(prev =>
              proposalWs.some(w => w.project_id === prev) ? prev : '',
            );
          }
        }
        return res.data;
      } catch (err) {
        if (seq !== previewSeqRef.current) return null;
        setPreview(null);
        setDialogError(
          err instanceof Error
            ? uiT(err.message)
            : uiT('Could not parse this statement.', '无法解析该条款说明，请补充后再试。'),
        );
        return null;
      } finally {
        if (seq === previewSeqRef.current) setPreviewBusy(false);
      }
    },
    [providerId, token, uiT],
  );

  useEffect(() => {
    if (!open || dialogMode !== 'edit') return;
    if (
      conflictState?.kind === 'reconciling' ||
      conflictState?.kind === 'incompatible' ||
      uncertainDelivery
    ) {
      return;
    }
    const trimmed = clauseText.trim();
    if (trimmed.length < 2) {
      setPreview(null);
      return;
    }
    const timer = window.setTimeout(() => {
      void runPreview(trimmed, selectedVendorId);
    }, 260);
    return () => window.clearTimeout(timer);
  }, [open, dialogMode, clauseText, selectedVendorId, runPreview, conflictState?.kind, uncertainDelivery]);

  const allKeys: ProviderKeyAccount[] = Array.isArray(termsInfo?.keys)
    ? termsInfo.keys
    : Array.isArray(termsInfo?.enabled_keys)
      ? termsInfo.enabled_keys
      : [];
  const enabledKeys: ProviderKeyAccount[] = Array.isArray(termsInfo?.enabled_keys)
    ? termsInfo.enabled_keys
    : [];
  const discoveredModels = Array.isArray(termsInfo?.discovered_models)
    ? termsInfo.discovered_models
    : [];
  const effectiveVendorId = targetVendorId ?? selectedVendorId;
  const primaryKey =
    preview?.target_key ??
    allKeys.find(k => k.vendor_id === effectiveVendorId) ??
    (enabledKeys.length === 1 && !targetVendorId ? enabledKeys[0] : null);
  // AC1 .90 (243/246): Strictly use persisted `key_ordinal` and `created_at` from server or row —
  // NEVER derive ordinals from filtered/enabled array positions!
  const resolvedKeyOrdinal = primaryKey?.key_ordinal ?? targetKeyOrdinal ?? null;
  const resolvedKeyHint = primaryKey?.credential_hint ?? targetKeyHint ?? null;
  const resolvedKeyCreatedAt = primaryKey?.created_at ?? targetKeyCreatedAt ?? null;
  const resolvedCredentialVersion =
    preview?.target_key?.credential_version ??
    primaryKey?.credential_version ??
    targetCredentialVersion ??
    null;
  const persistedKeyInfo =
    resolvedKeyOrdinal != null || resolvedKeyHint
      ? formatPersistedKeyLabel(
          {
            key_ordinal: resolvedKeyOrdinal,
            credential_hint: resolvedKeyHint,
            created_at: resolvedKeyCreatedAt,
          },
          locale,
          uiT,
          uiF,
        )
      : null;
  const keyIdentityText = persistedKeyInfo?.title ?? null;
  // BY1 (.166, 454): Show added date when masked suffixes collide across keys under this provider.
  const showAddedForCollision = hasCollidingKeySuffix(resolvedKeyHint, allKeys);
  const keyAddedLine = showAddedForCollision ? (persistedKeyInfo?.addedLine ?? null) : null;

  // BY1 (.166, 454–455): Resolve exact (vendorId, credentialVersion) models and deduplicate
  // by canonical model ID BEFORE computing scope — NEVER inflate 3 keys sharing 1 model to "3".
  const scopedDiscoveredModels = useMemo(
    () =>
      resolveScopedDiscoveredModels({
        discoveredModels,
        vendorId: effectiveVendorId || primaryKey?.vendor_id || null,
        credentialVersion: resolvedCredentialVersion,
        keys: allKeys,
      }),
    [discoveredModels, effectiveVendorId, primaryKey?.vendor_id, resolvedCredentialVersion, allKeys],
  );
  const scopeSummary = useMemo(
    () =>
      buildAgreementScopeSummary({
        preview,
        modelScope: preview?.model_scope ?? null,
        scopedModels: scopedDiscoveredModels,
        locale,
        includeAppliesPrefix: true,
      }),
    [preview, scopedDiscoveredModels, locale],
  );
  const viewReadback = useMemo(
    () =>
      resolveKeyAgreementReadback({
        termsResponse: termsInfo,
        vendorId: effectiveVendorId || primaryKey?.vendor_id || '',
        credentialVersion: resolvedCredentialVersion,
        locale,
      }),
    [termsInfo, effectiveVendorId, primaryKey?.vendor_id, resolvedCredentialVersion, locale],
  );
  const otherKeysServing = useMemo(
    () =>
      discoveredModels.some(
        m =>
          m.vendor_id !== (effectiveVendorId || primaryKey?.vendor_id || '') &&
          m.stage === 'ready',
      ),
    [discoveredModels, effectiveVendorId, primaryKey?.vendor_id],
  );
  const viewDueTimestamps = useMemo(
    () => (viewReadback.pricingNextCheckAt ? [viewReadback.pricingNextCheckAt] : []),
    [viewReadback.pricingNextCheckAt],
  );
  useScheduledDueRefresh({
    dueTimestamps: viewDueTimestamps,
    hasActiveWork:
      open &&
      dialogMode === 'view' &&
      (viewReadback.readinessFact === 'awaiting_official_reference' ||
        viewReadback.readinessFact === 'checking_pricing' ||
        viewReadback.readinessFact === 'verifying'),
    enabled: open && dialogMode === 'view',
    onRefresh: refreshTermsSnapshot,
  });

  const proposal = preview?.selling_authorization_proposal ?? null;
  const exactUncoveredModels = useMemo(
    () =>
      Array.isArray(proposal?.uncovered_models)
        ? Array.from(new Set(proposal.uncovered_models.filter(Boolean)))
        : [],
    [proposal?.uncovered_models],
  );
  const proposalWorkspaces = useMemo(
    () =>
      Array.isArray(proposal?.workspaces) && proposal.workspaces.length > 0
        ? proposal.workspaces
        : workspaces,
    [proposal?.workspaces, workspaces],
  );
  const eligibleForInlineConsent = Boolean(
    preview?.ready_to_authorize &&
      proposal?.required &&
      exactUncoveredModels.length > 0 &&
      (proposal.recommended_scope_type !== 'workspace' || proposalWorkspaces.length > 0),
  );
  const targetWorkspace =
    proposalWorkspaces.length === 1
      ? proposalWorkspaces[0]
      : proposalWorkspaces.find(w => w.project_id === selectedWorkspaceId) ?? null;

  const latestConflictInputsRef = useRef({
    clauseText,
    effectiveVendorId,
    includeSellingAuth,
  });
  latestConflictInputsRef.current = {
    clauseText,
    effectiveVendorId,
    includeSellingAuth,
  };

  /**
   * BW1 (.164 P0, 450–451): Authoritative in-place 409 conflict reconciliation.
   * Persists the conflict explicitly through rechecks, revalidates credential/account/scope
   * identity, compares exact semantics (451), and moves focus to the draft textarea rather
   * than retaining focus on a write button or substituting a write at the old hit target.
   */
  const reconcileAgreementConflict = useCallback(async () => {
    if (conflictTimerRef.current !== null) {
      window.clearTimeout(conflictTimerRef.current);
      conflictTimerRef.current = null;
    }
    conflictAbortRef.current?.abort();
    const controller = new AbortController();
    conflictAbortRef.current = controller;
    setConflictState({ kind: 'reconciling', retrying: false });
    setDialogError('');

    try {
      const snap = latestConflictInputsRef.current;
      const [freshPreviewRes, freshTermsRes] = await Promise.all([
        previewProviderProcurementTerms(
          token,
          providerId,
          {
            clause_text: snap.clauseText.trim(),
            ...(snap.effectiveVendorId ? { vendor_id: snap.effectiveVendorId } : {}),
          },
          controller.signal,
        ),
        listProviderProcurementTerms(token, providerId, controller.signal),
      ]);
      if (controller.signal.aborted || !mountedRef.current) return;

      conflictAttemptRef.current = 0;
      const freshPreview = freshPreviewRes.data;
      setTermsInfo(freshTermsRes);
      setPreview(freshPreview);
      onConflictRefresh?.();

      // Revalidate credential existence, enabled status, revision, and account scope!
      const opened = openedTargetRef.current;
      const allServerKeys = Array.isArray(freshTermsRes?.keys)
        ? freshTermsRes.keys
        : Array.isArray(freshTermsRes?.enabled_keys)
          ? freshTermsRes.enabled_keys
          : [];
      const expectedVendor = opened?.vendorId || snap.effectiveVendorId;
      const matchedKey = expectedVendor
        ? allServerKeys.find(k => k.vendor_id === expectedVendor) ?? null
        : freshPreview.target_key ?? null;

      if (
        expectedVendor &&
        (!matchedKey ||
          freshPreview.missing_facts.some(
            f => f.code === 'target_credential_not_found' || f.code === 'no_active_credential',
          ))
      ) {
        setConflictState({
          kind: 'incompatible',
          reason: 'credential_changed',
          message: uiT(
            'This API key is no longer available. Your draft was not saved and was not applied to any other key.',
            '该密钥已失效或已被移除。你的修改未保存，也不会应用到其他密钥。',
          ),
        });
        return;
      }

      if (
        (matchedKey && !matchedKey.enabled) ||
        freshPreview.missing_facts.some(f => f.code === 'target_credential_paused')
      ) {
        setConflictState({
          kind: 'incompatible',
          reason: 'credential_paused',
          message: uiT(
            'This API key is currently paused. Your draft was not saved.',
            '该密钥当前已暂停，本次修改尚未保存。',
          ),
        });
        return;
      }

      const freshCredRev =
        freshPreview.target_key?.credential_version ?? matchedKey?.credential_version ?? null;
      if (
        opened?.credentialVersion != null &&
        freshCredRev != null &&
        freshCredRev !== opened.credentialVersion
      ) {
        setConflictState({
          kind: 'incompatible',
          reason: 'credential_changed',
          message: uiT(
            'This API key was replaced while you were editing. Your draft was not saved and was not applied to the new key.',
            '编辑期间该密钥已被替换。你的修改未保存，也不会自动应用到新密钥。',
          ),
        });
        return;
      }

      if (
        opened?.accountScopeKey &&
        freshPreview.account_scope_key &&
        freshPreview.account_scope_key !== opened.accountScopeKey
      ) {
        setConflictState({
          kind: 'incompatible',
          reason: 'scope_changed',
          message: uiT(
            'The applicable account scope changed while editing. Your draft was not saved.',
            '编辑期间适用账户范围已变更，本次修改尚未保存。',
          ),
        });
        return;
      }

      // Resolve authoritative current active agreement for this exact (account_scope_key, scope_key).
      let liveAgreement: ProviderCurrentActiveAgreement | null =
        freshPreview.current_active_agreement ?? null;
      if (!liveAgreement && Array.isArray(freshTermsRes?.data)) {
        const matchingActive = freshTermsRes.data
          .filter(
            rec =>
              rec.status === 'active' &&
              rec.account_scope_key === freshPreview.account_scope_key &&
              rec.scope_key === freshPreview.scope_key,
          )
          .sort((a, b) => b.version - a.version);
        if (matchingActive.length > 0) {
          liveAgreement = recordToCurrentActiveAgreement(matchingActive[0]);
        }
      }

      if (!liveAgreement) {
        setConflictState({
          kind: 'incompatible',
          reason: 'unavailable',
          message: uiT(
            'The agreement state changed while saving. Your draft was preserved and was not saved.',
            '保存期间采购约定状态已变更。已保留你的输入，本次修改尚未保存。',
          ),
        });
        return;
      }

      // BW1 (451): Compare exact semantics (never rounded labels) to detect already-fulfilled terms.
      if (doesLiveAgreementFulfillDraft(liveAgreement, freshPreview) && !snap.includeSellingAuth) {
        setConflictState({ kind: 'already_fulfilled', liveAgreement });
        return;
      }

      // BW1 (450): Divergent agreement saved elsewhere — keep draft editable, guard hit target
      // against accidental double-taps, and move focus to the textarea (NEVER a write button).
      conflictGuardUntilRef.current = Date.now() + 350;
      setConflictState({
        kind: 'divergent',
        liveAgreement,
        reviewedPreviewDigest: freshPreview.preview_digest ?? '',
        reviewedPriorVersion: freshPreview.prior_active_term_version ?? liveAgreement.version,
        reviewedCredentialVersion: freshCredRev,
        reviewedAccountScopeKey: freshPreview.account_scope_key,
        reviewedScopeKey: freshPreview.scope_key,
      });
      window.requestAnimationFrame(() => {
        if (!mountedRef.current) return;
        const el = textareaRef.current;
        if (el && !el.disabled) {
          el.focus({ preventScroll: true });
          try {
            const len = el.value.length;
            el.setSelectionRange(len, len);
          } catch {
            /* ignore */
          }
        }
      });
    } catch (err) {
      if (controller.signal.aborted || !mountedRef.current) return;
      if (err instanceof ProviderRequestError && (err.status === 401 || err.status === 403)) {
        conflictAttemptRef.current = 0;
        setConflictState({
          kind: 'incompatible',
          reason: 'permission_lost',
          message: uiT(
            'Your administrator permission changed or your session expired. Your draft was not saved.',
            '你的管理权限已变更或登录已过期，本次修改尚未保存。',
          ),
        });
        return;
      }
      setConflictState({ kind: 'reconciling', retrying: true });
      const delay =
        CONFLICT_RETRY_DELAYS_MS[
          Math.min(conflictAttemptRef.current, CONFLICT_RETRY_DELAYS_MS.length - 1)
        ];
      conflictAttemptRef.current += 1;
      conflictTimerRef.current = window.setTimeout(() => {
        if (mountedRef.current) void reconcileAgreementConflict();
      }, delay);
    }
  }, [onConflictRefresh, providerId, token, uiT]);

  useEffect(() => {
    if (conflictState?.kind !== 'reconciling' || !conflictState.retrying || !open) return;
    const retryNow = () => {
      if (document.visibilityState === 'hidden') return;
      void reconcileAgreementConflict();
    };
    window.addEventListener('online', retryNow);
    window.addEventListener('focus', retryNow);
    document.addEventListener('visibilitychange', retryNow);
    return () => {
      window.removeEventListener('online', retryNow);
      window.removeEventListener('focus', retryNow);
      document.removeEventListener('visibilitychange', retryNow);
    };
  }, [conflictState, open, reconcileAgreementConflict]);

  const executePendingSubmissionRef = useRef<() => Promise<void>>(async () => {});

  const executePendingSubmission = useCallback(async () => {
    const pending = pendingSubmissionRef.current;
    if (!pending || submittingRef.current) return;
    if (uncertainTimerRef.current !== null) {
      window.clearTimeout(uncertainTimerRef.current);
      uncertainTimerRef.current = null;
    }
    submittingRef.current = true;
    setConfirmBusy(true);
    setDialogError('');
    try {
      const res = await authorizeProviderProcurementTerms(
        token,
        providerId,
        pending.payload,
        { idempotencyKey: pending.idempotencyKey },
      );
      if (!mountedRef.current) return;
      uncertainAttemptRef.current = 0;
      setUncertainDelivery(false);
      pendingSubmissionRef.current = null;
      idemKeyRef.current = null;
      onSaved?.({
        authorizedWaiver: pending.authorizedWaiver,
        savedAsDraft: pending.savingDraft,
        workspaceName: pending.workspaceName,
        targetVendorId: pending.effectiveVendorId || null,
        savedTerm: res?.data ?? null,
        referenceStatus: pending.referenceStatus ?? null,
      });
      onClose();
    } catch (err) {
      if (!mountedRef.current) return;
      if (writeMayHaveCommitted(err)) {
        // BW1 (450): Uncertain delivery requires durable reconciliation of the exact original
        // idempotency key and payload before permitting any new mutation.
        setUncertainDelivery(true);
        setDialogError('');
        const delay =
          UNCERTAIN_RETRY_DELAYS_MS[
            Math.min(uncertainAttemptRef.current, UNCERTAIN_RETRY_DELAYS_MS.length - 1)
          ];
        uncertainAttemptRef.current += 1;
        uncertainTimerRef.current = window.setTimeout(() => {
          if (mountedRef.current) void executePendingSubmissionRef.current();
        }, delay);
      } else if (err instanceof ProviderRequestError && err.status === 409) {
        uncertainAttemptRef.current = 0;
        setUncertainDelivery(false);
        pendingSubmissionRef.current = null;
        idemKeyRef.current = null;
        conflictAttemptRef.current = 0;
        void reconcileAgreementConflict();
      } else {
        uncertainAttemptRef.current = 0;
        setUncertainDelivery(false);
        pendingSubmissionRef.current = null;
        idemKeyRef.current = null;
        if (err instanceof ProviderRequestError && (err.status === 401 || err.status === 403)) {
          setDialogError(
            uiT(
              'Your administrator permission changed or your session expired. Sign in again to save agreements.',
              '你的管理权限已变更或登录已过期，请重新登录后再保存采购约定。',
            ),
          );
        } else {
          setDialogError(
            err instanceof Error
              ? uiT(err.message)
              : uiT(
                  'Could not save this agreement. Your input has been kept.',
                  '暂未能保存条款，已保留输入内容，可稍后重试。',
                ),
          );
        }
      }
    } finally {
      submittingRef.current = false;
      if (mountedRef.current) setConfirmBusy(false);
    }
  }, [onClose, onSaved, providerId, reconcileAgreementConflict, token, uiT]);
  executePendingSubmissionRef.current = executePendingSubmission;

  useEffect(() => {
    if (!uncertainDelivery || !pendingSubmissionRef.current || !open) return;
    const retryNow = () => {
      if (document.visibilityState === 'hidden') return;
      void executePendingSubmissionRef.current();
    };
    window.addEventListener('online', retryNow);
    window.addEventListener('focus', retryNow);
    document.addEventListener('visibilitychange', retryNow);
    return () => {
      window.removeEventListener('online', retryNow);
      window.removeEventListener('focus', retryNow);
      document.removeEventListener('visibilitychange', retryNow);
    };
  }, [open, uncertainDelivery]);

  async function handleSubmit(options?: { explicitConflictOverride?: boolean }) {
    if (confirmBusy || submittingRef.current || !clauseText.trim()) return;
    if (uncertainDelivery && pendingSubmissionRef.current) {
      await executePendingSubmission();
      return;
    }
    if (conflictState?.kind === 'reconciling' || conflictState?.kind === 'incompatible' || conflictState?.kind === 'already_fulfilled') {
      return;
    }
    if (conflictState?.kind === 'divergent') {
      if (!options?.explicitConflictOverride) return;
      if (Date.now() < conflictGuardUntilRef.current) return;
    }

    let activePreview = preview;
    if (!activePreview) {
      activePreview = await runPreview(clauseText, selectedVendorId);
      if (!activePreview) return;
    }
    const savingDraft = !activePreview.ready_to_authorize;
    if (savingDraft && !activePreview.can_save_draft) {
      return;
    }

    let payload: ProviderProcurementTermsInput;
    let authorizedWaiver = false;
    if (savingDraft) {
      payload = {
        clause_text: clauseText.trim(),
        ...(effectiveVendorId ? { vendor_id: effectiveVendorId } : {}),
        ...(resolvedCredentialVersion != null
          ? { expected_credential_version: resolvedCredentialVersion }
          : {}),
        save_as_draft: true,
      };
    } else {
      let sellingAuth: SellingAuthorizationInput | undefined;
      const activeProposal = activePreview.selling_authorization_proposal;
      if (includeSellingAuth && activeProposal?.required) {
        const models = Array.from(new Set(activeProposal.uncovered_models ?? []));
        if (models.length === 0) {
          setDialogError(
            uiT('No current models are eligible for this authorization.', '当前没有符合条件的模型可供授权。'),
          );
          return;
        }
        if (activeProposal.recommended_scope_type === 'workspace') {
          const wsId =
            proposalWorkspaces.length === 1
              ? proposalWorkspaces[0].project_id
              : selectedWorkspaceId;
          if (!wsId) {
            setDialogError(uiT('Select a workspace to authorize.', '请选择需要授权的工作空间。'));
            return;
          }
          sellingAuth = {
            scope_type: 'workspace',
            workspace_id: wsId,
            scope_kind: 'models',
            models,
            rule_kind: activeProposal.recommended_rule_kind,
          };
        } else if (activeProposal.recommended_scope_type === 'platform_standard') {
          sellingAuth = {
            scope_type: 'platform_standard',
            scope_kind: 'models',
            models,
            rule_kind: activeProposal.recommended_rule_kind,
          };
        }
      }
      authorizedWaiver = Boolean(sellingAuth);

      const expectedDigest =
        conflictState?.kind === 'divergent'
          ? conflictState.reviewedPreviewDigest || activePreview.preview_digest
          : activePreview.preview_digest;
      const expectedPrior =
        conflictState?.kind === 'divergent'
          ? conflictState.reviewedPriorVersion
          : (activePreview.prior_active_term_version ?? 0);
      const expectedCred =
        conflictState?.kind === 'divergent'
          ? conflictState.reviewedCredentialVersion
          : resolvedCredentialVersion;

      payload = {
        clause_text: clauseText.trim(),
        ...(effectiveVendorId ? { vendor_id: effectiveVendorId } : {}),
        ...(activePreview.effective_from ? { effective_from: activePreview.effective_from } : {}),
        ...(activePreview.effective_until ? { effective_until: activePreview.effective_until } : {}),
        ...(expectedDigest ? { expected_preview_digest: expectedDigest } : {}),
        ...(expectedCred != null ? { expected_credential_version: expectedCred } : {}),
        expected_prior_term_version: expectedPrior,
        ...(sellingAuth ? { selling_authorization: sellingAuth } : {}),
      };
    }

    const idempotencyKey =
      idemKeyRef.current ||
      createIdempotencyKey(savingDraft ? 'proc-terms-draft' : 'proc-terms');
    idemKeyRef.current = idempotencyKey;
    pendingSubmissionRef.current = {
      payload,
      idempotencyKey,
      savingDraft,
      authorizedWaiver,
      workspaceName: targetWorkspace?.project_name,
      effectiveVendorId,
      referenceStatus: activePreview.reference_status ?? null,
    };
    await executePendingSubmission();
  }

  const canSaveAsDraftOnly = Boolean(
    preview && !preview.ready_to_authorize && preview.can_save_draft,
  );
  const primarySubmitLabel = confirmBusy
    ? uiT('Saving…', '正在保存…')
    : canSaveAsDraftOnly
      ? uiT('Save draft', '保存草稿')
      : includeSellingAuth && eligibleForInlineConsent
        ? proposal?.recommended_rule_kind === 'workspace_waiver'
          ? uiT('Save and authorize waiver', '保存并授权免扣款')
          : uiT('Save and authorize', '保存并授权使用')
        : uiT('Save agreement', '保存约定');

  const isSimpleOfficialRatioPreview = Boolean(
    preview &&
      !preview.unknown_cost_acknowledged &&
      preview.readback?.payable_bps != null &&
      preview.readback.payable_percent != null &&
      preview.readback.example_payable != null &&
      !preview.readback.non_binding_kind &&
      !preview.readback.limited_tier_label &&
      !preview.readback.monthly_minimum &&
      !preview.readback.addon_fee_breakdown &&
      !preview.readback.rebate_hint &&
      !preview.readback.period_label_zh &&
      !preview.readback.period_label_en &&
      !preview.readback.relative_duration &&
      !(preview.readback.dimension_rates && preview.readback.dimension_rates.length > 0),
  );

  const isWaiverProposal = proposal?.recommended_rule_kind === 'workspace_waiver';
  const chargeSummary = isWaiverProposal
    ? `${proposal?.currency === 'USD' ? '$' : `${proposal?.currency ?? 'USD'} `}0.00`
    : proposal?.customer_prompt_per_million != null &&
        proposal?.customer_completion_per_million != null
      ? `${proposal.currency} ${proposal.customer_prompt_per_million} / ${proposal.customer_completion_per_million} /1M`
      : uiT('Verified upstream rate', '按核实上游费率结算');

  const conflictCopy = useMemo(() => {
    if (
      conflictState?.kind === 'divergent' ||
      conflictState?.kind === 'already_fulfilled'
    ) {
      return buildAgreementConflictCopy(conflictState.liveAgreement, preview, locale);
    }
    return null;
  }, [conflictState, preview, locale]);

  const handleKeepCurrentAgreement = () => {
    if (confirmBusy) return;
    if (Date.now() < conflictGuardUntilRef.current) return;
    onConflictRefresh?.();
    onClose();
  };

  return (
    <Dialog
      open={open}
      onOpenChange={next => {
        if (!next && !confirmBusy) {
          if (conflictState) onConflictRefresh?.();
          onClose();
        }
      }}
    >
      <DialogContent
        className="flex max-h-[85dvh] flex-col overflow-hidden sm:max-w-lg"
        onCloseAutoFocus={onCloseAutoFocus}
      >
        {dialogMode === 'view' ? (() => {
          const viewNowMs = Date.now();
          const checkedLabel = formatDurableCheckTime(viewReadback.pricingCheckedAt, locale, viewNowMs);
          const nextDue = isScheduledTimeDue(viewReadback.pricingNextCheckAt, viewNowMs);
          const nextLabel = nextDue
            ? null
            : formatDurableCheckTime(viewReadback.pricingNextCheckAt, locale, viewNowMs);
          const viewSubtitle = keyAddedLine ? `${providerName} · ${keyAddedLine}` : providerName;
          const agreementHeading =
            viewReadback.agreementShortTerm || existingAgreementLabel || uiT('Purchase agreement', '采购约定');
          const showWaitingOfficialRef = viewReadback.readinessFact === 'awaiting_official_reference';
          const showCheckingPricing = viewReadback.readinessFact === 'checking_pricing';
          const showVerifying = viewReadback.readinessFact === 'verifying';
          const showDurableCheckCard = Boolean(checkedLabel || nextLabel || (nextDue && viewReadback.pricingNextCheckAt));
          return (
            <>
              <DialogHeader className="shrink-0">
                <DialogTitle>{uiT('Purchase agreement', '采购约定')}</DialogTitle>
                <DialogDescription className="sr-only">
                  {keyIdentityText ? `${keyIdentityText} · ${providerName}` : providerName}
                </DialogDescription>
              </DialogHeader>

              <div className="min-h-0 flex-1 space-y-4 overflow-y-auto pr-1 text-sm">
                <div className="space-y-0.5">
                  {keyIdentityText && (
                    <p
                      data-testid="agreement-view-key"
                      className="font-semibold text-foreground break-words"
                    >
                      {keyIdentityText}
                    </p>
                  )}
                  <p className="text-xs text-muted-foreground tabular-nums break-words">
                    {viewSubtitle}
                  </p>
                </div>

                <div
                  data-testid="agreement-view-card"
                  className="divide-y divide-border overflow-hidden rounded-xl border border-border bg-card"
                >
                  <div className="space-y-1 px-4 py-3.5">
                    <p className="font-semibold text-foreground break-words">
                      {agreementHeading}
                    </p>
                    {viewReadback.scopeLabel && (
                      <p className="text-xs text-muted-foreground break-words">
                        {viewReadback.scopeLabel}
                      </p>
                    )}
                    {viewReadback.scopeCoverageNote && (
                      <p className="text-xs text-muted-foreground break-words">
                        {viewReadback.scopeCoverageNote}
                      </p>
                    )}
                    {viewReadback.scopeVisibleNames.length > 0 && (
                      <p className="text-xs text-muted-foreground break-words">
                        {joinReadableNames(viewReadback.scopeVisibleNames, locale)}
                      </p>
                    )}
                    {viewReadback.scopeHiddenNames.length > 0 && (
                      <details className="pt-0.5 text-xs">
                        <summary className="cursor-pointer font-medium text-foreground">
                          {uiF('Show {0} more models', [viewReadback.scopeHiddenNames.length])}
                        </summary>
                        <p className="mt-1 text-muted-foreground break-words">
                          {joinReadableNames(viewReadback.scopeHiddenNames, locale)}
                        </p>
                      </details>
                    )}
                    {viewReadback.scheduleNote && (
                      <p className="text-xs text-muted-foreground break-words">
                        {viewReadback.scheduleNote}
                      </p>
                    )}
                    {viewReadback.exceptionNote && (
                      <p className="text-xs text-muted-foreground break-words">
                        {viewReadback.exceptionNote}
                      </p>
                    )}
                  </div>

                  {showWaitingOfficialRef && (
                    <div
                      data-testid="agreement-view-waiting-official"
                      className="space-y-1 px-4 py-3.5"
                    >
                      <p className="font-semibold text-foreground">
                        {uiT('Awaiting official list price', '等待官方报价')}
                      </p>
                      <p className="text-xs leading-relaxed text-muted-foreground break-words">
                        {otherKeysServing
                          ? uiT(
                              'Calculated automatically once official pricing is confirmed; other keys are still serving.',
                              '报价确认后自动核算，其他密钥仍在服务。',
                            )
                          : uiT(
                              'Calculated automatically once official pricing is confirmed.',
                              '报价确认后自动核算。',
                            )}
                      </p>
                    </div>
                  )}

                  {showCheckingPricing && (
                    <div className="space-y-1 px-4 py-3.5">
                      <p className="font-semibold text-foreground">
                        {uiT('Checking pricing', '正在核对报价')}
                      </p>
                      <p className="text-xs leading-relaxed text-muted-foreground break-words">
                        {uiT(
                          'Will verify and activate automatically once pricing is confirmed.',
                          '核对完成后将自动验证并接入。',
                        )}
                      </p>
                    </div>
                  )}

                  {showVerifying && (
                    <div className="space-y-1 px-4 py-3.5">
                      <p className="font-semibold text-foreground">
                        {uiT('Verifying models', '正在验证模型')}
                      </p>
                      <p className="text-xs leading-relaxed text-muted-foreground break-words">
                        {uiT(
                          'Will serve new requests once live verification succeeds.',
                          '实时验证通过后将自动开始提供服务。',
                        )}
                      </p>
                    </div>
                  )}

                  {showDurableCheckCard && (
                    <div
                      data-testid="agreement-view-check-times"
                      className="space-y-1 px-4 py-3.5 tabular-nums"
                    >
                      {checkedLabel && (
                        <p className="font-semibold text-foreground">
                          {uiF('Last checked {0}', [checkedLabel])}
                        </p>
                      )}
                      {nextLabel ? (
                        <p className="text-xs text-muted-foreground">
                          {uiF('Next automatic check {0}', [nextLabel])}
                        </p>
                      ) : nextDue && viewReadback.pricingNextCheckAt ? (
                        <p className="text-xs text-muted-foreground">
                          {uiT('Waiting for next automatic check', '等待下一次自动核对')}
                        </p>
                      ) : null}
                    </div>
                  )}
                </div>
              </div>

              <DialogFooter className="shrink-0 gap-2 pt-2">
                <div className="flex w-full flex-col gap-2 sm:flex-row-reverse sm:justify-start">
                  <Button
                    type="button"
                    className="w-full sm:w-auto"
                    onClick={onClose}
                  >
                    {uiT('Done', '完成')}
                  </Button>
                  {!readOnly && (
                    <Button
                      type="button"
                      variant="outline"
                      className="w-full sm:w-auto"
                      onClick={() => {
                        setDialogMode('edit');
                        window.requestAnimationFrame(() => {
                          textareaRef.current?.focus();
                        });
                      }}
                    >
                      {uiT('Edit agreement', '修改约定')}
                    </Button>
                  )}
                </div>
              </DialogFooter>
            </>
          );
        })() : (
        <>
        <DialogHeader className="shrink-0">
          <DialogTitle className="break-words">{providerName}</DialogTitle>
          <DialogDescription className="sr-only">
            {uiF('Enter the purchase agreement for {0}.', [providerName])}
          </DialogDescription>
        </DialogHeader>

        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto pr-1">
          {(keyIdentityText ||
            keyAddedLine ||
            (!conflictState && existingAgreementLabel) ||
            scopeSummary.headline ||
            scopeSummary.exclusionsLine) && (
            <div className="space-y-2.5 text-sm">
              {(keyIdentityText || keyAddedLine) && (
                <div className="space-y-0.5">
                  {keyIdentityText && (
                    <p
                      data-testid="agreement-target-key"
                      className="font-semibold text-foreground break-words"
                    >
                      {keyIdentityText}
                    </p>
                  )}
                  {keyAddedLine && (
                    <p
                      data-testid="agreement-target-key-added"
                      className="text-xs text-muted-foreground tabular-nums break-words"
                    >
                      {keyAddedLine}
                    </p>
                  )}
                </div>
              )}

              {!conflictState && existingAgreementLabel && (
                <p className="text-xs text-muted-foreground break-words">
                  {uiF('Current agreement: {0}', [existingAgreementLabel])}
                </p>
              )}

              {(scopeSummary.headline || scopeSummary.exclusionsLine) && (
                <div data-testid="agreement-scope-summary" className="space-y-1">
                  {scopeSummary.headline && (
                    <p
                      className={
                        scopeSummary.visibleNames.length > 0 || scopeSummary.coverageLine
                          ? 'font-medium text-foreground break-words'
                          : 'text-foreground break-words'
                      }
                    >
                      {scopeSummary.headline}
                    </p>
                  )}
                  {scopeSummary.coverageLine && (
                    <p className="text-xs text-muted-foreground break-words">
                      {scopeSummary.coverageLine}
                    </p>
                  )}
                  {scopeSummary.visibleNames.length > 0 && (
                    <p className="text-xs leading-relaxed text-muted-foreground break-words">
                      {joinReadableNames(scopeSummary.visibleNames, locale)}
                    </p>
                  )}
                  {scopeSummary.hiddenNames.length > 0 && (
                    <details className="pt-0.5 text-xs">
                      <summary className="cursor-pointer font-medium text-foreground">
                        {uiF('Show {0} more models', [scopeSummary.hiddenNames.length])}
                      </summary>
                      <p className="mt-1 leading-relaxed text-muted-foreground break-words">
                        {joinReadableNames(scopeSummary.hiddenNames, locale)}
                      </p>
                    </details>
                  )}
                  {scopeSummary.exclusionsLine && (
                    <p className="text-xs text-muted-foreground break-words">
                      {scopeSummary.exclusionsLine}
                    </p>
                  )}
                </div>
              )}
            </div>
          )}

          {/* BW1 (450–451): Explicit persistent conflict & already-fulfilled states */}
          {conflictState?.kind === 'reconciling' && (
            <p
              role="status"
              data-testid="agreement-conflict-reconciling"
              className="text-sm leading-relaxed text-muted-foreground"
            >
              {conflictState.retrying
                ? uiT(
                    'This agreement changed elsewhere, and the latest terms could not be loaded yet. Your draft is preserved while retrying automatically.',
                    '采购约定已在其他位置更新，暂时无法读取最新约定。已保留你的输入，正在自动重试。',
                  )
                : uiT(
                    'This agreement changed elsewhere. Checking the current terms…',
                    '采购约定已在其他位置更新，正在核对当前生效约定…',
                  )}
            </p>
          )}

          {conflictState?.kind === 'already_fulfilled' && conflictCopy && (
            <div
              role="status"
              data-testid="agreement-already-fulfilled"
              className="space-y-1 pt-1"
            >
              <p className="text-sm font-semibold text-foreground">{conflictCopy.fulfilledTitle}</p>
              <p className="text-xs text-muted-foreground">
                {uiT('No need to save again.', '无需再次保存。')}
              </p>
            </div>
          )}

          {conflictState?.kind === 'divergent' && conflictCopy && (
            <p
              role="status"
              data-testid="agreement-conflict-notice"
              className="text-sm leading-relaxed text-foreground"
            >
              {conflictCopy.headerNotice}
            </p>
          )}

          {conflictState?.kind === 'incompatible' && (
            <p
              role="alert"
              data-testid="agreement-conflict-incompatible"
              className="text-sm leading-relaxed text-destructive"
            >
              {conflictState.message}
            </p>
          )}

          {!conflictState && !isTargetLocked && enabledKeys.length > 1 && (
            <div className="space-y-2">
              <Label>{uiT('Account key', '适用密钥')}</Label>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button type="button" variant="outline" className="w-full justify-between font-normal">
                    <span className="truncate">
                      {keyIdentityText ?? uiT('Select API key', '选择密钥')}
                    </span>
                    <IconChevronDown size={15} aria-hidden="true" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  <DropdownMenuRadioGroup
                    value={selectedVendorId}
                    onValueChange={val => {
                      setSelectedVendorId(val);
                      setIncludeSellingAuth(false);
                      idemKeyRef.current = null;
                    }}
                  >
                    {enabledKeys.map(k => {
                      const lbl = formatPersistedKeyLabel(k, locale, uiT, uiF);
                      return (
                        <DropdownMenuRadioItem key={k.vendor_id} value={k.vendor_id}>
                          {lbl.addedLine ? `${lbl.title} · ${lbl.addedLine}` : lbl.title}
                        </DropdownMenuRadioItem>
                      );
                    })}
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
          )}

          {conflictState?.kind !== 'already_fulfilled' && (
            <div className="space-y-2">
              <Label htmlFor="w1-procurement-clause-input">
                {conflictState?.kind === 'divergent'
                  ? uiT('Your agreement', '你的约定')
                  : uiT('Purchase agreement', '采购约定')}
              </Label>
              <Textarea
                ref={textareaRef}
                id="w1-procurement-clause-input"
                rows={3}
                value={clauseText}
                disabled={confirmBusy || uncertainDelivery || conflictState?.kind === 'reconciling'}
                onKeyDown={event => {
                  // BW1 (450): Never submit on implicit Enter, Cmd/Ctrl+Enter during conflict/IME
                  if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
                    event.preventDefault();
                  }
                }}
                onChange={event => {
                  setClauseText(event.target.value);
                  // W1 209: Revoke pending consent on ANY change!
                  setIncludeSellingAuth(false);
                  setDialogError('');
                  idemKeyRef.current = null;
                }}
                placeholder={uiT(
                  'Paste the pricing agreement from your contract',
                  '粘贴合同中的计价约定',
                )}
              />
            </div>
          )}

          {/* BW1 (450): Live vs proposed comparison card during divergent conflict */}
          {conflictState?.kind === 'divergent' && conflictCopy && (
            <div
              data-testid="agreement-conflict-comparison"
              className="space-y-1.5 rounded-xl border border-border/80 bg-card px-4 py-3 text-sm"
            >
              <p className="font-semibold text-foreground">{conflictCopy.transitionTitle}</p>
              {conflictCopy.costIllustration && (
                <p className="text-xs leading-relaxed text-muted-foreground tabular-nums">
                  {conflictCopy.costIllustration}
                </p>
              )}
              {preview?.effective_local_date && preview.effective_from_is_future && (
                <p className="text-xs text-muted-foreground">
                  {uiF('Effective from {0}', [
                    formatCalendarDateLabel(preview.effective_local_date, locale),
                  ])}
                </p>
              )}
              {preview?.effective_until_inclusive_local_date && (
                <p className="text-xs text-muted-foreground">
                  {uiF('Applies through {0} (inclusive)', [
                    formatCalendarDateLabel(preview.effective_until_inclusive_local_date, locale),
                  ])}
                </p>
              )}
            </div>
          )}

          {uncertainDelivery && (
            <p
              role="status"
              data-testid="agreement-uncertain-retrying"
              className="text-sm leading-relaxed text-muted-foreground"
            >
              {uiT(
                'Could not confirm whether this agreement was saved. Your draft is preserved while retrying the original request.',
                '暂时无法确认本次采购约定是否已保存，已保留你填写的内容，正在自动重试原请求。',
              )}
            </p>
          )}

          {!conflictState && preview && (
            <div className="space-y-3 border-t border-border pt-3 text-sm">
              {preview.unknown_cost_acknowledged ? (
                /* AL1 277 / AN1 287: Unknown cost or historical observation with current uncertainty —
                   calm message, no red error, close cleanly without altering active agreements */
                <p role="status" className="text-xs leading-relaxed text-muted-foreground">
                  {preview.readback?.non_binding_kind === 'historical_current_unknown'
                    ? locale === 'zh-CN'
                      ? preview.readback.historical_rate_zhe_zh && preview.readback.historical_period_zh
                        ? uiF('{0} is from {1}; the current agreement remains unchanged.', [
                            preview.readback.historical_rate_zhe_zh,
                            preview.readback.historical_period_zh,
                          ])
                        : preview.readback.historical_rate_percent && preview.readback.historical_period_zh
                          ? uiF('{0}% is from {1}; the current agreement remains unchanged.', [
                              preview.readback.historical_rate_percent,
                              preview.readback.historical_period_zh,
                            ])
                          : uiT(
                              'This refers to a prior period; the current agreement remains unchanged.',
                              '这是此前时期的价格，当前约定不变。',
                            )
                      : preview.readback.historical_rate_percent && preview.readback.historical_period_en
                        ? uiF('{0}% was {1}\'s rate; the current agreement remains unchanged.', [
                            preview.readback.historical_rate_percent,
                            preview.readback.historical_period_en,
                          ])
                        : uiT(
                            'This refers to a prior period; the current agreement remains unchanged.',
                            '这是此前时期的价格，当前约定不变。',
                          )
                    : preview.readback?.has_scheduled_check
                      ? uiT(
                          'You can close this for now. Niu will continue checking pricing automatically.',
                          '可以先关闭。系统会继续核对报价。',
                        )
                      : uiT(
                          'You can close this for now. Existing agreements and available models remain unaffected.',
                          '可以先关闭。现行约定和已有可用模型不受影响。',
                        )}
                </p>
              ) : (
                <>
              {/* AN1 289: Explicit separate billable dimensions (e.g. input 80%, output list price) */}
              {preview.readback?.dimension_rates && preview.readback.dimension_rates.length > 0 ? (
                <div className="divide-y divide-border">
                  {preview.readback.dimension_rates.map(dim => {
                    const dimLabel =
                      dim.dimension === 'input'
                        ? uiT('Input', '输入')
                        : dim.dimension === 'output'
                          ? uiT('Output', '输出')
                          : dim.dimension === 'cached_input'
                            ? uiT('Cached input', '缓存输入')
                            : dim.dimension === 'reasoning_output'
                              ? uiT('Reasoning output', '推理输出')
                              : dim.dimension === 'text'
                                ? uiT('Text', '文本')
                                : dim.dimension === 'image'
                                  ? uiT('Images', '图片')
                                  : dim.dimension === 'audio'
                                    ? uiT('Audio', '音频')
                                    : dim.dimension === 'video'
                                      ? uiT('Video', '视频')
                                      : dim.dimension === 'embedding'
                                        ? uiT('Embeddings', '向量')
                                        : dim.dimension;
                    const dimValue = dim.is_free
                      ? uiT('Free', '免费')
                      : dim.is_official_list
                        ? uiT('Official list price', '官方原价')
                        : locale === 'zh-CN' && dim.zhe_label_zh
                          ? uiF('Official list {0}', [dim.zhe_label_zh])
                          : dim.payable_percent
                            ? uiF('{0}% of official list', [dim.payable_percent])
                            : uiT('To be verified', '待核对');
                    return (
                      <div
                        key={dim.dimension}
                        className="flex items-baseline justify-between gap-4 py-2 first:pt-0 last:pb-0"
                      >
                        <span className="text-muted-foreground">{dimLabel}</span>
                        <span className="font-semibold tabular-nums text-foreground">
                          {dimValue}
                        </span>
                      </div>
                    );
                  })}
                </div>
              ) : preview.readback?.non_binding_kind ? (
                /* AN1 288: Estimates, unconfirmed quotes, negations, historical-only — never render as active rate row */
                null
              ) : preview.readback?.period_label_zh || preview.readback?.period_label_en ? (
                /* AH1 264: Bounded calendar month range ("2027 年 1 至 3 月" | "官方价八折") */
                <div className="flex items-baseline justify-between gap-4 border-b border-border pb-2.5">
                  <span className="text-muted-foreground">
                    {locale === 'zh-CN'
                      ? preview.readback.period_label_zh || preview.readback.period_label_en
                      : preview.readback.period_label_en || preview.readback.period_label_zh}
                  </span>
                  <span className="font-semibold tabular-nums text-foreground">
                    {locale === 'zh-CN' && preview.readback.zhe_label_zh
                      ? `官方价${preview.readback.zhe_label_zh}`
                      : formatPreviewCost(preview, locale, uiT, uiF)}
                  </span>
                </div>
              ) : preview.readback?.relative_duration ? (
                /* AH1 262: Relative duration ("前 3 个月" | "官方价八折") */
                <div className="flex items-baseline justify-between gap-4 border-b border-border pb-2.5">
                  <span className="text-muted-foreground">
                    {locale === 'zh-CN'
                      ? preview.readback.relative_duration.label_zh
                      : preview.readback.relative_duration.label_en}
                  </span>
                  <span className="font-semibold tabular-nums text-foreground">
                    {locale === 'zh-CN' && preview.readback.zhe_label_zh
                      ? `官方价${preview.readback.zhe_label_zh}`
                      : formatPreviewCost(preview, locale, uiT, uiF)}
                  </span>
                </div>
              ) : (
                <>
                  {/* AF1 253: Show resolved calendar start date for future scheduled agreements */}
                  {preview.effective_local_date && preview.effective_from_is_future && (
                    <div className="flex items-baseline justify-between gap-4 border-b border-border pb-2.5">
                      <span className="text-muted-foreground">{uiT('Effective date', '生效日期')}</span>
                      <span className="font-semibold tabular-nums text-foreground">
                        {formatCalendarDateLabel(preview.effective_local_date, locale)}
                      </span>
                    </div>
                  )}

                  {/* AF1 End dates: Show inclusive end date ("适用至 2027 年 1 月 31 日（含）") */}
                  {preview.effective_until_inclusive_local_date && (
                    <div className="flex items-baseline justify-between gap-4 border-b border-border pb-2.5">
                      <span className="text-muted-foreground">{uiT('Applicable period', '适用期限')}</span>
                      <span className="font-semibold tabular-nums text-foreground">
                        {uiF('Applies through {0} (inclusive)', [
                          formatCalendarDateLabel(preview.effective_until_inclusive_local_date, locale),
                        ])}
                      </span>
                    </div>
                  )}

                  {/* AF1 255: Show detected capped/limited tier separately without applying unrestricted */}
                  {preview.readback?.limited_tier_label ? (
                    <div className="flex items-baseline justify-between gap-4">
                      <span className="text-muted-foreground">{preview.readback.limited_tier_label}</span>
                      <span className="font-semibold tabular-nums text-foreground">
                        {preview.readback.zhe_label_zh && locale === 'zh-CN'
                          ? preview.readback.zhe_label_zh
                          : formatPreviewCost(preview, locale, uiT, uiF)}
                      </span>
                    </div>
                  ) : isSimpleOfficialRatioPreview && preview.readback?.payable_percent ? (
                    /* BY1 (454–455): Plain-language ratio headline + explicitly labeled example */
                    <div className="space-y-1" data-testid="agreement-ratio-preview">
                      <p className="font-semibold tabular-nums text-foreground">
                        {uiF('Purchase at {0}% of official list', [preview.readback.payable_percent])}
                      </p>
                    </div>
                  ) : (
                    <div className="flex items-baseline justify-between gap-4">
                      <span className="text-muted-foreground">
                        {preview.readback?.addon_fee_breakdown
                          ? uiT('Purchase price with fee', '含手续费采购价')
                          : preview.readback?.monthly_minimum?.has_account_scope
                            ? uiT('Account monthly total', '全账户每月合计')
                            : uiT('Purchase price', '采购价')}
                      </span>
                      <span className="font-semibold tabular-nums text-foreground">
                        {formatPreviewCost(preview, locale, uiT, uiF)}
                      </span>
                    </div>
                  )}
                </>
              )}

              {/* AN1 290: Later rebate displayed separately from live per-request purchase price */}
              {preview.readback?.rebate_hint && (
                <div className="flex items-baseline justify-between gap-4 border-t border-border pt-2.5">
                  <span className="text-muted-foreground">
                    {preview.readback.rebate_hint.period === 'quarterly'
                      ? uiT('Quarter-end rebate', '季度末返还')
                      : preview.readback.rebate_hint.period === 'monthly'
                        ? uiT('Month-end rebate', '月末返还')
                        : preview.readback.rebate_hint.period === 'annual'
                          ? uiT('Year-end rebate', '年底返还')
                          : uiT('Post-period rebate', '事后返还')}
                  </span>
                  <span className="font-semibold tabular-nums text-foreground">
                    {preview.readback.rebate_hint.rate_percent
                      ? `${preview.readback.rebate_hint.rate_percent}%`
                      : uiT('Pending details', '待补充比例')}
                  </span>
                </div>
              )}

              {/* AH1 262/264 & AJ1 271: Separate trigger threshold from payable charge! */}
              {preview.readback?.monthly_minimum && (
                preview.readback.monthly_minimum.threshold_charge_mismatch ? (
                  <div className="flex items-baseline justify-between gap-4 border-t border-border pt-2.5">
                    <span className="text-muted-foreground">
                      {uiF('Below {0} after discount', [
                        formatCurrencyAmount(
                          preview.readback.monthly_minimum.amount_display,
                          preview.readback.monthly_minimum.currency,
                          locale,
                        ),
                      ])}
                    </span>
                    <span className="font-semibold tabular-nums text-foreground">
                      {preview.readback.monthly_minimum.charge_amount_display
                        ? uiF('Charge {0}', [
                            formatCurrencyAmount(
                              preview.readback.monthly_minimum.charge_amount_display,
                              preview.readback.monthly_minimum.charge_currency ||
                                preview.readback.monthly_minimum.currency,
                              locale,
                            ),
                          ])
                        : uiT('Custom charge', '自定义收费')}
                    </span>
                  </div>
                ) : (
                  <div className="flex items-baseline justify-between gap-4">
                    <span className="text-muted-foreground">
                      {preview.readback.monthly_minimum.has_account_scope
                        ? uiT('Account monthly minimum', '全账户每月最低消费')
                        : uiT('Monthly minimum', '每月最低消费')}
                    </span>
                    <span className="font-semibold tabular-nums text-foreground">
                      {formatCurrencyAmount(
                        preview.readback.monthly_minimum.amount_display,
                        preview.readback.monthly_minimum.currency,
                        locale,
                      )}
                    </span>
                  </div>
                )
              )}

              {/* AH1 264: Explicit post-discount monthly minimum reconciliation summary & resumed baseline */}
              {preview.readback?.monthly_minimum &&
                !preview.readback.monthly_minimum.threshold_charge_mismatch &&
                preview.readback.monthly_minimum.has_account_scope &&
                preview.readback.monthly_minimum.has_post_discount_basis && (
                  <p className="text-xs leading-relaxed text-muted-foreground">
                    {uiT(
                      'Calculated on account-wide discounted spend; shortfalls are reconciled monthly.',
                      '按折后金额合计，未达最低消费的月份补足差额。',
                    )}
                    {preview.readback.resumed_baseline
                      ? ` ${formatResumedBaselineNote(preview.readback.resumed_baseline, locale, uiT, uiF) ?? ''}`
                      : ''}
                  </p>
                )}

              {/* AF1 256: Explicit add-on fee math breakdown */}
              {preview.readback?.addon_fee_breakdown ? (
                <p className="text-xs leading-relaxed text-muted-foreground">
                  {formatAddonBreakdownExample(
                    preview.readback.currency || preview.currency,
                    preview.readback.addon_fee_breakdown,
                    uiF,
                  )}
                </p>
              ) : (
                /* AB1 239: Plain-language ratio example in the known currency before saving */
                preview.readback?.payable_bps != null &&
                preview.readback.example_payable != null &&
                !preview.readback.limited_tier_label &&
                !preview.readback.monthly_minimum &&
                !preview.readback.non_binding_kind &&
                !preview.readback.rebate_hint &&
                !(preview.readback.dimension_rates && preview.readback.dimension_rates.length > 0) && (
                  <p className="text-xs leading-relaxed text-muted-foreground">
                    {formatRatioExample(
                      preview.readback.currency || preview.currency,
                      preview.readback.example_payable,
                      uiF,
                    )}
                  </p>
                )
              )}

              {/* AF1 253: Only mention current terms stay active when a prior agreement exists */}
              {preview.ready_to_authorize &&
                preview.effective_from_is_future &&
                preview.readback?.has_prior_active_agreement &&
                !preview.readback?.resumed_baseline && (
                  <p className="text-xs leading-relaxed text-muted-foreground">
                    {uiT(
                      'Current agreement remains in effect until then.',
                      '本月仍按原约定结算。',
                    )}
                  </p>
                )}

              {/* AB1 240: Honest background official-price lookup status */}
              {preview.ready_to_authorize &&
                !preview.effective_from_is_future &&
                preview.reference_status === 'official_reference_pending_background' && (
                  <p className="text-xs leading-relaxed text-muted-foreground">
                    {uiT(
                      'Official list prices will be looked up automatically after saving; existing available models remain unaffected.',
                      '保存后将自动查询官方价并核算，不影响已有可用模型。',
                    )}
                  </p>
                )}

              {/* AB1 241–242 / AF1 255 / AH1 262 / AJ1 271 / AN1 288–290: Single concise prompt preserving input */}
              {preview.missing_facts.length > 0 && (
                <div
                  role="status"
                  className={
                    (canSaveAsDraftOnly || preview.readback?.non_binding_kind === 'negated_terms') &&
                    [
                      'minimum_threshold_charge_mismatch',
                      'unexplained_monetary_amount',
                      'unresolved_clause_restriction',
                      'non_binding_estimate_or_unconfirmed',
                      'negated_procurement_terms',
                      'historical_observation_not_current',
                      'separate_dimension_discount_unsupported',
                      'multi_modality_exception_requires_review',
                      'rebate_basis_unspecified',
                      'post_period_rebate_requires_evidence',
                    ].includes(preview.missing_facts[0]?.code ?? '')
                      ? 'space-y-1 text-xs leading-relaxed text-muted-foreground'
                      : 'space-y-1 text-xs leading-relaxed text-destructive'
                  }
                >
                  {preview.missing_facts.slice(0, 1).map(fact => (
                    <p key={`${fact.field}:${fact.code}`}>
                      {locale === 'zh-CN'
                        ? fact.message_zh || uiT(fact.message)
                        : fact.message_en || uiT(fact.message)}
                    </p>
                  ))}
                </div>
              )}

              {/* W1 209–210 / P0 .78: Strictly opt-in (NEVER default-checked), explicit workspace, model, charge, and future boundary */}
              {eligibleForInlineConsent && proposal && (
                <div className="space-y-2.5 pt-1">
                  <div className="flex items-start gap-2.5">
                    <Checkbox
                      id="w1-inline-selling-consent"
                      checked={includeSellingAuth}
                      onCheckedChange={checked => {
                        setIncludeSellingAuth(checked === true);
                        setDialogError('');
                        idemKeyRef.current = null;
                      }}
                    />
                    <div className="min-w-0 flex-1 space-y-1 text-xs">
                      <Label
                        htmlFor="w1-inline-selling-consent"
                        className="cursor-pointer text-sm font-medium leading-snug text-foreground"
                      >
                        {isWaiverProposal
                          ? targetWorkspace
                            ? exactUncoveredModels.length === 1
                              ? uiF('Allow {0} to use this model without charge', [
                                  targetWorkspace.project_name,
                                ])
                              : uiF('Allow {0} to use these {1} models without charge', [
                                  targetWorkspace.project_name,
                                  exactUncoveredModels.length,
                                ])
                            : uiT(
                                'Also authorize a workspace waiver for these listed models',
                                '同时为指定工作空间授权免扣款',
                              )
                          : targetWorkspace
                            ? uiF('Allow {0} to use these listed models at the verified upstream rate', [
                                targetWorkspace.project_name,
                              ])
                            : uiT(
                                'Also authorize a workspace to pay the verified upstream rate',
                                '同时授权指定工作空间按核实上游费率使用',
                              )}
                      </Label>
                      <p className="text-muted-foreground leading-relaxed">
                        {exactUncoveredModels.length === 1
                          ? uiF(
                              'Limited to {0} and {1} ({2}). Does not include other workspaces or future models.',
                              [
                                targetWorkspace?.project_name || uiT('the selected workspace', '所选工作空间'),
                                exactUncoveredModels[0],
                                chargeSummary,
                              ],
                            )
                          : uiF(
                              'Limited to {0} and the {1} listed models ({2}). Does not include other workspaces or future models.',
                              [
                                targetWorkspace?.project_name || uiT('the selected workspace', '所选工作空间'),
                                exactUncoveredModels.length,
                                chargeSummary,
                              ],
                            )}
                      </p>
                    </div>
                  </div>

                  {includeSellingAuth &&
                    proposal.recommended_scope_type === 'workspace' &&
                    proposalWorkspaces.length > 1 && (
                      <div className="space-y-1.5 pl-6">
                        <Label className="text-xs">{uiT('Target workspace', '适用工作空间')}</Label>
                        <DropdownMenu>
                          <DropdownMenuTrigger asChild>
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              className="w-full justify-between font-normal"
                            >
                              <span>
                                {targetWorkspace?.project_name || uiT('Choose workspace', '选择工作空间')}
                              </span>
                              <IconChevronDown size={14} aria-hidden="true" />
                            </Button>
                          </DropdownMenuTrigger>
                          <DropdownMenuContent align="start">
                            <DropdownMenuRadioGroup
                              value={selectedWorkspaceId}
                              onValueChange={val => {
                                setSelectedWorkspaceId(val);
                                idemKeyRef.current = null;
                              }}
                            >
                              {proposalWorkspaces.map(w => (
                                <DropdownMenuRadioItem key={w.project_id} value={w.project_id}>
                                  {w.project_name}
                                </DropdownMenuRadioItem>
                              ))}
                            </DropdownMenuRadioGroup>
                          </DropdownMenuContent>
                        </DropdownMenu>
                      </div>
                    )}

                  {includeSellingAuth && exactUncoveredModels.length > 1 && (
                    <details className="ml-6 rounded-lg border border-border px-3 py-2 text-xs">
                      <summary className="cursor-pointer font-medium text-foreground">
                        {uiF('Covered models ({0})', [exactUncoveredModels.length])}
                      </summary>
                      <ul className="mt-2 space-y-1 font-mono text-muted-foreground">
                        {exactUncoveredModels.map(id => (
                          <li key={id}>{id}</li>
                        ))}
                      </ul>
                    </details>
                  )}
                </div>
              )}
                </>
              )}
            </div>
          )}

          {dialogError && (
            <p role="alert" className="text-sm text-destructive">
              {dialogError}
            </p>
          )}
        </div>

        <DialogFooter className="shrink-0 gap-2 pt-2">
          {conflictState?.kind === 'already_fulfilled' ? (
            <Button
              type="button"
              className="w-full sm:w-auto"
              onClick={() => {
                onConflictRefresh?.();
                onClose();
              }}
            >
              {uiT('Done', '完成')}
            </Button>
          ) : conflictState?.kind === 'divergent' && conflictCopy ? (
            /* BW1 (450): Primary/default action keeps the live agreement; explicit secondary button changes it */
            <div className="flex w-full flex-col gap-2 sm:flex-row-reverse sm:justify-start">
              <Button
                type="button"
                className="w-full sm:w-auto"
                disabled={confirmBusy}
                onKeyDown={blockRepeatedButtonActivation}
                onClick={handleKeepCurrentAgreement}
              >
                {conflictCopy.keepButtonLabel}
              </Button>
              <Button
                type="button"
                variant="outline"
                className="w-full sm:w-auto"
                disabled={
                  confirmBusy ||
                  previewBusy ||
                  !clauseText.trim() ||
                  (preview !== null && !preview.ready_to_authorize)
                }
                onKeyDown={blockRepeatedButtonActivation}
                onClick={() => void handleSubmit({ explicitConflictOverride: true })}
              >
                {confirmBusy ? uiT('Saving…', '正在保存…') : conflictCopy.changeButtonLabel}
              </Button>
            </div>
          ) : conflictState?.kind === 'incompatible' || conflictState?.kind === 'reconciling' ? (
            <Button
              type="button"
              variant="outline"
              className="w-full sm:w-auto"
              disabled={confirmBusy}
              onClick={() => {
                onConflictRefresh?.();
                onClose();
              }}
            >
              {uiT('Close', '关闭')}
            </Button>
          ) : preview?.unknown_cost_acknowledged || preview?.readback?.non_binding_kind === 'negated_terms' ? (
            <Button type="button" onClick={onClose}>
              {uiT('Close', '关闭')}
            </Button>
          ) : (
            <>
              <Button
                type="button"
                variant="outline"
                disabled={confirmBusy}
                onClick={onClose}
              >
                {uiT('Cancel', '取消')}
              </Button>
              <Button
                type="button"
                disabled={
                  confirmBusy ||
                  previewBusy ||
                  !clauseText.trim() ||
                  (!canSaveAsDraftOnly &&
                    Boolean(existingAgreementLabel && initialClauseText) &&
                    clauseText.trim() === (initialClauseText ?? '').trim()) ||
                  (preview !== null && !preview.ready_to_authorize && !preview.can_save_draft) ||
                  (includeSellingAuth &&
                    proposal?.recommended_scope_type === 'workspace' &&
                    proposalWorkspaces.length > 1 &&
                    !selectedWorkspaceId)
                }
                onKeyDown={blockRepeatedButtonActivation}
                onClick={() => void handleSubmit()}
              >
                {uncertainDelivery
                  ? uiT('Retry exact save', '重试原保存请求')
                  : primarySubmitLabel}
              </Button>
            </>
          )}
        </DialogFooter>
        </>
        )}
      </DialogContent>
    </Dialog>
  );
}

/**
 * Reusable single-level in-place dialog for reviewing and confirming a standalone
 * selling authorization when purchase terms were already saved (W1 212 / V1 201–202).
 * Opens directly with the saved scope without asking the operator to repeat terms.
 */
export function StandaloneSellingAuthorizationDialog({
  open,
  token,
  providerId,
  providerName,
  onClose,
  onCloseAutoFocus,
  onAuthorized,
}: {
  open: boolean;
  token: string;
  providerId: string;
  providerName: string;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onAuthorized?: (workspaceName?: string) => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const [models, setModels] = useState<string[]>([]);
  const [workspaces, setWorkspaces] = useState<WorkspaceSellingTarget[]>([]);
  const [selectedWorkspaceId, setSelectedWorkspaceId] = useState('');
  const [isZeroFee, setIsZeroFee] = useState(false);
  const [currency, setCurrency] = useState('USD');
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const idemKeyRef = useRef<string | null>(null);

  useEffect(() => {
    if (!open || !token || !providerId) return;
    const controller = new AbortController();
    setLoading(true);
    setError('');
    idemKeyRef.current = null;

    Promise.all([
      listProviderProcurementTerms(token, providerId, controller.signal),
      listCommercialSellingPolicies(token, controller.signal),
    ])
      .then(([tRes, pRes]) => {
        if (controller.signal.aborted) return;
        const disc = Array.isArray(tRes?.discovered_models) ? tRes.discovered_models : [];
        const needAuth = disc
          .filter(m => m.stage === 'pricing_required')
          .map(m => m.canonical_model_id);
        setModels(Array.from(new Set(needAuth)));
        const savedTerms = Array.isArray(tRes?.data) ? tRes.data : [];
        const zeroTerm = savedTerms.some(
          t =>
            t.status === 'active' &&
            (t.basis_kind === 'internal_operating' || t.basis_kind === 'fixed_net_rate') &&
            t.fixed_prompt_rate === 0 &&
            t.fixed_completion_rate === 0,
        );
        setIsZeroFee(zeroTerm);
        setCurrency(tRes?.platform_currency || 'USD');
        const ws = Array.isArray(pRes?.workspaces) ? pRes.workspaces : [];
        setWorkspaces(ws);
        // Never default to the first workspace when multiple exist!
        setSelectedWorkspaceId(ws.length === 1 ? ws[0].project_id : '');
      })
      .catch(() => {
        if (controller.signal.aborted) return;
        setError(uiT('Could not load saved scope for authorization.', '暂时无法加载已保存的授权范围。'));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });

    return () => controller.abort();
  }, [open, token, providerId, uiT]);

  const targetWs =
    workspaces.length === 1
      ? workspaces[0]
      : workspaces.find(w => w.project_id === selectedWorkspaceId) ?? null;

  async function handleConfirm() {
    if (busy || models.length === 0) return;
    const wsId = workspaces.length === 1 ? workspaces[0].project_id : selectedWorkspaceId;
    if (!wsId) {
      setError(uiT('Select a workspace to authorize.', '请选择需要授权的工作空间。'));
      return;
    }
    if (!idemKeyRef.current) {
      idemKeyRef.current = createIdempotencyKey('selling-policy');
    }
    setBusy(true);
    setError('');
    try {
      await createCommercialSellingPolicy(
        token,
        {
          scope_type: 'workspace',
          workspace_id: wsId,
          provider_id: providerId,
          scope_kind: 'models',
          models,
          rule_kind: isZeroFee ? 'workspace_waiver' : 'pass_through_verified_upstream',
          currency,
        },
        { idempotencyKey: idemKeyRef.current },
      );
      idemKeyRef.current = null;
      onAuthorized?.(targetWs?.project_name);
      onClose();
    } catch (err) {
      setError(
        err instanceof Error
          ? uiT(err.message)
          : uiT('Could not save selling authorization.', '无法保存售价授权，请重试。'),
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={next => {
        if (!next && !busy) onClose();
      }}
    >
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={onCloseAutoFocus}>
        <DialogHeader>
          <DialogTitle>
            {isZeroFee
              ? uiT('Workspace waiver', '工作空间免扣款')
              : uiT('Confirm customer pricing', '确认客户售价')}
          </DialogTitle>
          <DialogDescription>
            {isZeroFee
              ? uiT(
                  'Only the selected workspace uses these listed models without charge. Other workspaces, existing prices, and future models remain unchanged.',
                  '仅所选工作空间使用以上模型时免扣款，不包含后续新增模型，其他工作空间和已有价格不变。',
                )
              : uiT(
                  'Applies only to the selected workspace and listed models. Existing prices and future models remain unchanged.',
                  '仅对所选工作空间及以上模型生效，不包含后续新增模型，已有售价保持不变。',
                )}
          </DialogDescription>
        </DialogHeader>

        {loading ? (
          <p className="py-4 text-sm text-muted-foreground">{uiT('Loading…', '正在加载…')}</p>
        ) : (
          <div className="space-y-4">
            <dl className="divide-y divide-border text-sm">
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{uiT('Provider', '供应商')}</dt>
                <dd className="text-right font-medium text-foreground">{providerName}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{uiT('Covered models', '覆盖模型')}</dt>
                <dd className="min-w-0 break-all text-right font-medium text-foreground">
                  {models.length === 1
                    ? models[0]
                    : uiF('{0} models', [models.length])}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{uiT('Billing rule', '计费依据')}</dt>
                <dd className="text-right font-medium text-foreground">
                  {isZeroFee
                    ? uiT('Workspace waiver ($0.00)', '工作空间免扣款（$0.00）')
                    : uiT('Verified upstream rate', '按核实上游费率结算')}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{uiT('Future models', '后续新增模型')}</dt>
                <dd className="text-right font-medium text-foreground">
                  {uiT('Not included', '不包含')}
                </dd>
              </div>
            </dl>

            {models.length > 1 && (
              <details className="rounded-lg border border-border px-3 py-2 text-xs">
                <summary className="cursor-pointer font-medium text-foreground">
                  {uiF('Covered models ({0})', [models.length])}
                </summary>
                <ul className="mt-2 space-y-1 font-mono text-muted-foreground">
                  {models.map(id => (
                    <li key={id}>{id}</li>
                  ))}
                </ul>
              </details>
            )}

            {workspaces.length > 0 && (
              <div className="space-y-2">
                <Label>{uiT('Target workspace', '适用工作空间')}</Label>
                {workspaces.length === 1 ? (
                  <p className="text-sm font-medium text-foreground">
                    {workspaces[0].project_name}
                  </p>
                ) : (
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button
                        type="button"
                        variant="outline"
                        className="w-full justify-between font-normal"
                      >
                        <span>
                          {targetWs?.project_name || uiT('Choose workspace', '选择工作空间')}
                        </span>
                        <IconChevronDown size={15} aria-hidden="true" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="start">
                      <DropdownMenuRadioGroup
                        value={selectedWorkspaceId}
                        onValueChange={setSelectedWorkspaceId}
                      >
                        {workspaces.map(w => (
                          <DropdownMenuRadioItem key={w.project_id} value={w.project_id}>
                            {w.project_name}
                          </DropdownMenuRadioItem>
                        ))}
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
                )}
              </div>
            )}

            {error && (
              <p role="alert" className="text-sm text-destructive">
                {error}
              </p>
            )}
          </div>
        )}

        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            disabled={busy}
            onClick={onClose}
          >
            {uiT('Cancel', '取消')}
          </Button>
          <Button
            type="button"
            disabled={
              loading ||
              busy ||
              models.length === 0 ||
              (workspaces.length > 1 && !selectedWorkspaceId)
            }
            onClick={() => void handleConfirm()}
          >
            {busy
              ? uiT('Confirming…', '正在确认…')
              : isZeroFee
                ? uiT('Confirm waiver', '确认免扣款')
                : uiT('Confirm', '确认采用')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
