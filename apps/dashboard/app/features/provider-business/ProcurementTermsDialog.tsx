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
import { formatCreatedStamp, formatKeyIdentity } from '@/features/providers/components/key-display';
import {
  authorizeProviderProcurementTerms,
  createCommercialSellingPolicy,
  createIdempotencyKey,
  listCommercialSellingPolicies,
  listProviderProcurementTerms,
  previewProviderProcurementTerms,
  ProviderRequestError,
  type ProviderKeyAccount,
  type ProviderProcurementTermsListResponse,
  type ProviderProcurementTermsPreviewResponse,
  type SellingAuthorizationInput,
  type WorkspaceSellingTarget,
} from '@/features/providers/api';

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
    ? format('List {0}100, discounted {0}{1}, plus {0}{2} fee on discounted price.', [
        unit,
        basePct,
        feeAmt,
      ])
    : format('List {0}100, discounted {0}{1}, plus {0}{2} fee on list price.', [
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
  return format('At {0}100 official list, purchase cost is {0}{1}.', [unit, examplePayable]);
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
  const added = formatCreatedStamp(key.created_at ?? null, locale);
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
  onClose,
  onCloseAutoFocus,
  onSaved,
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
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onSaved?: (outcome: {
    authorizedWaiver: boolean;
    savedAsDraft?: boolean;
    workspaceName?: string;
    targetVendorId?: string | null;
  }) => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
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
  const idemKeyRef = useRef<string | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const previewSeqRef = useRef(0);
  const [autoLockedVendorId, setAutoLockedVendorId] = useState<string | null>(null);
  const isTargetLocked = Boolean(targetVendorId || autoLockedVendorId);

  // Load current provider keys, discovered models, and eligible workspaces when opened.
  useEffect(() => {
    if (!open || !token || !providerId) return;
    const controller = new AbortController();
    setDialogError('');
    setClauseText(initialClauseText ?? '');
    setPreview(null);
    setIncludeSellingAuth(false);
    setSelectedVendorId(targetVendorId ?? '');
    setAutoLockedVendorId(null);
    idemKeyRef.current = null;
    previewSeqRef.current += 1;

    Promise.all([
      listProviderProcurementTerms(token, providerId, controller.signal),
      listCommercialSellingPolicies(token, controller.signal),
    ])
      .then(([tRes, pRes]) => {
        if (controller.signal.aborted) return;
        setTermsInfo(tRes);
        const enabledKeys = Array.isArray(tRes?.enabled_keys) ? tRes.enabled_keys : [];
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
                    (m.stage === 'awaiting_pricing' ||
                      m.pricing_status === 'procurement_terms_required') &&
                    enabledKeys.some(k => k.vendor_id === m.vendor_id),
                )
                .map(m => m.vendor_id),
            ),
          );
          if (awaitingVendorIds.length === 1) {
            setSelectedVendorId(awaitingVendorIds[0]);
            setAutoLockedVendorId(awaitingVendorIds[0]);
          } else if (enabledKeys.length === 1) {
            setSelectedVendorId(enabledKeys[0].vendor_id);
            setAutoLockedVendorId(enabledKeys[0].vendor_id);
          } else {
            setSelectedVendorId('');
            setAutoLockedVendorId(null);
          }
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

    const raf = requestAnimationFrame(() => textareaRef.current?.focus());
    return () => {
      controller.abort();
      cancelAnimationFrame(raf);
    };
  }, [open, token, providerId, targetVendorId, initialClauseText, uiT]);

  // Debounced live local-server preview (W1 208–209) so typing a pricing clause
  // automatically displays the parsed purchase cost and (when applicable) the
  // optional unchecked consent line without extra clicks.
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
    if (!open) return;
    const trimmed = clauseText.trim();
    if (trimmed.length < 2) {
      setPreview(null);
      return;
    }
    const timer = window.setTimeout(() => {
      void runPreview(trimmed, selectedVendorId);
    }, 260);
    return () => window.clearTimeout(timer);
  }, [open, clauseText, selectedVendorId, runPreview]);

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
  const keyAddedLine = persistedKeyInfo?.addedLine ?? null;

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

  async function handleSubmit() {
    if (confirmBusy || !clauseText.trim()) return;
    let activePreview = preview;
    if (!activePreview) {
      activePreview = await runPreview(clauseText, selectedVendorId);
      if (!activePreview) return;
    }
    const savingDraft = !activePreview.ready_to_authorize;
    if (savingDraft && !activePreview.can_save_draft) {
      return;
    }
    if (!idemKeyRef.current) {
      idemKeyRef.current = createIdempotencyKey(savingDraft ? 'proc-terms-draft' : 'proc-terms');
    }
    setConfirmBusy(true);
    setDialogError('');
    try {
      if (savingDraft) {
        await authorizeProviderProcurementTerms(
          token,
          providerId,
          {
            clause_text: clauseText.trim(),
            ...(effectiveVendorId ? { vendor_id: effectiveVendorId } : {}),
            ...(resolvedCredentialVersion != null
              ? { expected_credential_version: resolvedCredentialVersion }
              : {}),
            save_as_draft: true,
          },
          { idempotencyKey: idemKeyRef.current },
        );
        idemKeyRef.current = null;
        onSaved?.({
          authorizedWaiver: false,
          savedAsDraft: true,
          targetVendorId: effectiveVendorId || null,
        });
        onClose();
        return;
      }

      let sellingAuth: SellingAuthorizationInput | undefined;
      const activeProposal = activePreview.selling_authorization_proposal;
      if (includeSellingAuth && activeProposal?.required) {
        const models = Array.from(new Set(activeProposal.uncovered_models ?? []));
        if (models.length === 0) {
          setDialogError(
            uiT('No current models are eligible for this authorization.', '当前没有符合条件的模型可供授权。'),
          );
          setConfirmBusy(false);
          return;
        }
        if (activeProposal.recommended_scope_type === 'workspace') {
          const wsId =
            proposalWorkspaces.length === 1
              ? proposalWorkspaces[0].project_id
              : selectedWorkspaceId;
          if (!wsId) {
            setDialogError(uiT('Select a workspace to authorize.', '请选择需要授权的工作空间。'));
            setConfirmBusy(false);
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

      await authorizeProviderProcurementTerms(
        token,
        providerId,
        {
          clause_text: clauseText.trim(),
          ...(effectiveVendorId ? { vendor_id: effectiveVendorId } : {}),
          ...(activePreview.effective_from ? { effective_from: activePreview.effective_from } : {}),
          ...(activePreview.effective_until ? { effective_until: activePreview.effective_until } : {}),
          ...(activePreview.preview_digest
            ? { expected_preview_digest: activePreview.preview_digest }
            : {}),
          ...(resolvedCredentialVersion != null
            ? { expected_credential_version: resolvedCredentialVersion }
            : {}),
          ...(activePreview.prior_active_term_version != null
            ? { expected_prior_term_version: activePreview.prior_active_term_version }
            : {}),
          ...(sellingAuth ? { selling_authorization: sellingAuth } : {}),
        },
        { idempotencyKey: idemKeyRef.current },
      );

      idemKeyRef.current = null;
      onSaved?.({
        authorizedWaiver: Boolean(sellingAuth),
        savedAsDraft: false,
        workspaceName: targetWorkspace?.project_name,
        targetVendorId: effectiveVendorId || null,
      });
      onClose();
    } catch (err) {
      if (err instanceof ProviderRequestError && err.status === 409) {
        // AC1 246 / AB1: Keep the user's draft intact without reassigning the target!
        setDialogError(
          uiT(
            'The target key, effective window, or agreement version changed since preview. Your draft was preserved; review the latest read-back before confirming.',
            '目标密钥、生效区间或原有约定已在预览后发生变化。已保留您的草稿且未切换对象，请重新核对后再确认。',
          ),
        );
        void runPreview(clauseText, effectiveVendorId);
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
    } finally {
      setConfirmBusy(false);
    }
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
        : existingAgreementLabel
          ? uiT('Save agreement', '保存约定')
          : uiT('Save purchase price', '保存采购价');

  const modelHeadline =
    discoveredModels.length === 1
      ? discoveredModels[0].display_name || discoveredModels[0].canonical_model_id
      : discoveredModels.length > 1
        ? uiF('{0} models count', [discoveredModels.length])
        : null;

  const isWaiverProposal = proposal?.recommended_rule_kind === 'workspace_waiver';
  const chargeSummary = isWaiverProposal
    ? `${proposal?.currency === 'USD' ? '$' : `${proposal?.currency ?? 'USD'} `}0.00`
    : proposal?.customer_prompt_per_million != null &&
        proposal?.customer_completion_per_million != null
      ? `${proposal.currency} ${proposal.customer_prompt_per_million} / ${proposal.customer_completion_per_million} /1M`
      : uiT('Verified upstream rate', '按核实上游费率结算');

  return (
    <Dialog
      open={open}
      onOpenChange={next => {
        if (!next && !confirmBusy) onClose();
      }}
    >
      <DialogContent
        className="flex max-h-[85dvh] flex-col overflow-hidden sm:max-w-lg"
        onCloseAutoFocus={onCloseAutoFocus}
      >
        <DialogHeader className="shrink-0">
          <DialogTitle>
            {existingAgreementLabel
              ? uiT('Update purchase agreement', '更新采购约定')
              : uiT('Add purchase price', '补充采购价')}
          </DialogTitle>
          <DialogDescription className="sr-only">
            {uiF('Enter the purchase agreement for {0}.', [providerName])}
          </DialogDescription>
        </DialogHeader>

        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto pr-1">
          <div className="space-y-1 text-sm">
            <p className="font-semibold text-foreground break-words">
              {keyIdentityText ? `${providerName} · ${keyIdentityText}` : providerName}
            </p>
            {keyAddedLine && (
              <p className="text-xs text-muted-foreground break-words">{keyAddedLine}</p>
            )}
            {existingAgreementLabel && (
              <p className="text-xs text-muted-foreground break-words">
                {uiF('Current agreement: {0}', [existingAgreementLabel])}
              </p>
            )}
            {modelHeadline && (
              <p className="text-xs text-muted-foreground break-all">{modelHeadline}</p>
            )}
          </div>

          {!isTargetLocked && enabledKeys.length > 1 && (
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

          <div className="space-y-2">
            <Label htmlFor="w1-procurement-clause-input">
              {uiT('Purchase agreement', '采购约定')}
            </Label>
            <Textarea
              ref={textareaRef}
              id="w1-procurement-clause-input"
              rows={3}
              value={clauseText}
              disabled={confirmBusy}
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

          {preview && (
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
          {preview?.unknown_cost_acknowledged || preview?.readback?.non_binding_kind === 'negated_terms' ? (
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
                  (Boolean(existingAgreementLabel && initialClauseText) &&
                    clauseText.trim() === (initialClauseText ?? '').trim()) ||
                  (preview !== null && !preview.ready_to_authorize && !preview.can_save_draft) ||
                  (includeSellingAuth &&
                    proposal?.recommended_scope_type === 'workspace' &&
                    proposalWorkspaces.length > 1 &&
                    !selectedWorkspaceId)
                }
                onClick={() => void handleSubmit()}
              >
                {primarySubmitLabel}
              </Button>
            </>
          )}
        </DialogFooter>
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
                    : uiF('{0} models count', [models.length])}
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
