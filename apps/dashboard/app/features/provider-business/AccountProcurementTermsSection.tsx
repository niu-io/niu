import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { IconCheck, IconFileText } from '@tabler/icons-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { useLocale as useUILocale, type Locale } from '@/shell/ui-locale';
import { formatCreatedStamp, formatKeyIdentity } from '@/features/providers/components/key-display';
import { formatDiscoveryTimestamp } from '@/features/providers/components/ProviderDiscoveryDialog';
import { useScheduledDueRefresh } from '@/features/providers/useScheduledDueRefresh';
import { formatFinancialMoney } from '@/lib/money';
import {
  listCommercialSellingPolicies,
  listProviderProcurementTerms,
  type CommercialSellingPolicyRecord,
  type ProviderCostReconciliation,
  type ProviderKeyAccount,
  type ProviderProcurementTermsListResponse,
  type ProviderProcurementTermsRecord,
} from '@/features/providers/api';
import {
  ProcurementTermsDialog,
  StandaloneSellingAuthorizationDialog,
} from './ProcurementTermsDialog';

function formatTermBasis(
  term: ProviderProcurementTermsRecord,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): string {
  if (term.basis_kind === 'discount_off_official' && term.discount_bps != null) {
    const pct = Number((term.discount_bps / 100).toFixed(2));
    return format('{0}% of official list', [pct]);
  }
  if (term.basis_kind === 'official_list') {
    return t('Official list price', '厂商官方价');
  }
  if (
    (term.basis_kind === 'fixed_net_rate' || term.basis_kind === 'internal_operating') &&
    term.fixed_prompt_rate != null &&
    term.fixed_completion_rate != null
  ) {
    if (term.fixed_prompt_rate === 0 && term.fixed_completion_rate === 0) {
      return t('Zero upstream fee', '无上游费用');
    }
    const p = (term.fixed_prompt_rate / 1_000_000_000).toFixed(4).replace(/\.?0+$/, '');
    const c = (term.fixed_completion_rate / 1_000_000_000).toFixed(4).replace(/\.?0+$/, '');
    return `${term.currency} ${p} / ${c} /1M`;
  }
  return t('Agreed terms', '已约定条款');
}

function formatScopeLabel(
  scope: Record<string, unknown>,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): string {
  const kind = typeof scope.kind === 'string' ? scope.kind : '';
  if (kind === 'standard_text') return t('Standard text models', '标准文本模型');
  if (kind === 'models' && Array.isArray(scope.models)) {
    const models = scope.models.filter((m): m is string => typeof m === 'string');
    if (models.length === 1) return models[0];
    if (models.length > 1) return format('{0} models count', [models.length]);
  }
  if (kind === 'family' && Array.isArray(scope.families)) {
    const fams = scope.families.filter((f): f is string => typeof f === 'string');
    if (fams.length > 0) return fams.join(', ');
  }
  return t('Covered account models', '当前账户覆盖模型');
}

function matchesKeyAccount(term: ProviderProcurementTermsRecord, key: ProviderKeyAccount): boolean {
  const exactPrefix = `vendor:${key.vendor_id}:`;
  return term.account_scope_key.startsWith(exactPrefix);
}

function formatKeyRowParts(
  key: ProviderKeyAccount,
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
      : key.credential_hint || t('API key', 'API 密钥');
  const added = formatCreatedStamp(key.created_at ?? null, locale);
  return {
    title,
    addedLine: added ? format('Added {0}', [added]) : null,
  };
}

export default function AccountProcurementTermsSection({
  token,
  providerId,
  providerSlugOrId,
  providerName,
  costReconciliations = [],
  sectionPart = 'all',
  onReconcileQueued,
}: {
  token: string;
  providerId: string;
  providerSlugOrId: string;
  providerName: string;
  costReconciliations?: ProviderCostReconciliation[];
  sectionPart?: 'all' | 'alerts' | 'agreements';
  onReconcileQueued?: () => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const [searchParams, setSearchParams] = useSearchParams();
  const [termsPayload, setTermsPayload] = useState<ProviderProcurementTermsListResponse | null>(null);
  const [policies, setPolicies] = useState<CommercialSellingPolicyRecord[]>([]);
  const [loadError, setLoadError] = useState('');
  const [banner, setBanner] = useState('');

  const [termsDialogOpen, setTermsDialogOpen] = useState(false);
  const [termsTargetKey, setTermsTargetKey] = useState<{
    key: ProviderKeyAccount;
    existingLabel: string | null;
  } | null>(null);
  const [inspectTerm, setInspectTerm] = useState<{
    title: string;
    term: ProviderProcurementTermsRecord;
  } | null>(null);
  const [reconcileDetailOpen, setReconcileDetailOpen] = useState(false);
  const termsTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [sellingDialogOpen, setSellingDialogOpen] = useState(false);
  const sellingTriggerRef = useRef<HTMLButtonElement | null>(null);

  const loadData = useCallback(
    async (signal?: AbortSignal) => {
      if (!token || !providerId) return;
      try {
        const [termsRes, policiesRes] = await Promise.all([
          listProviderProcurementTerms(token, providerId, signal),
          listCommercialSellingPolicies(token, signal),
        ]);
        if (signal?.aborted) return;
        setTermsPayload(termsRes);
        const policyRows = Array.isArray(policiesRes?.data) ? policiesRes.data : [];
        setPolicies(
          policyRows.filter(
            p => p.status === 'active' && (!p.provider_id || p.provider_id === providerId),
          ),
        );
        setLoadError('');
      } catch (err) {
        if (signal?.aborted) return;
        setLoadError(
          err instanceof Error
            ? uiT(err.message)
            : uiT('Could not load procurement terms.', '暂时无法加载采购条款。'),
        );
      }
    },
    [providerId, token, uiT],
  );

  useEffect(() => {
    const controller = new AbortController();
    void loadData(controller.signal);
    return () => controller.abort();
  }, [loadData]);

  // .77: Honor `?open=terms` or `?open=selling` directly without requiring a second click.
  const openParam = searchParams.get('open');
  useEffect(() => {
    if (openParam === 'terms') {
      setTermsTargetKey(null);
      setTermsDialogOpen(true);
      const next = new URLSearchParams(searchParams);
      next.delete('open');
      setSearchParams(next, { replace: true });
    } else if (openParam === 'selling') {
      setSellingDialogOpen(true);
      const next = new URLSearchParams(searchParams);
      next.delete('open');
      setSearchParams(next, { replace: true });
    }
  }, [openParam, searchParams, setSearchParams]);

  const discovered = useMemo(
    () => (Array.isArray(termsPayload?.discovered_models) ? termsPayload.discovered_models : []),
    [termsPayload?.discovered_models],
  );
  const awaitingPricingModels = useMemo(
    () => discovered.filter(m => m.stage === 'awaiting_pricing'),
    [discovered],
  );
  const pricingRequiredModels = useMemo(
    () => discovered.filter(m => m.stage === 'pricing_required'),
    [discovered],
  );
  const preparingModels = useMemo(
    () =>
      discovered.filter(
        m => m.stage === 'discovered' || m.stage === 'checking_pricing' || m.stage === 'verifying',
      ),
    [discovered],
  );
  const readyModels = useMemo(() => discovered.filter(m => m.stage === 'ready'), [discovered]);

  // Q1 168–171 / O1: keep status updated in place while newly authorized models reconcile.
  useScheduledDueRefresh({
    dueTimestamps: [],
    hasActiveWork: preparingModels.length > 0,
    enabled: Boolean(token && providerId),
    onRefresh: useCallback(() => {
      void loadData();
    }, [loadData]),
  });

  const savedTerms = useMemo(
    () => (Array.isArray(termsPayload?.data) ? termsPayload.data : []),
    [termsPayload?.data],
  );
  const allKeys = useMemo(
    () =>
      Array.isArray(termsPayload?.keys)
        ? termsPayload.keys
        : Array.isArray(termsPayload?.enabled_keys)
          ? termsPayload.enabled_keys
          : [],
    [termsPayload?.enabled_keys, termsPayload?.keys],
  );
  const awaitingNames = awaitingPricingModels.map(m => m.canonical_model_id);
  const pricingReqNames = pricingRequiredModels.map(m => m.canonical_model_id);
  const preparingNames = preparingModels.map(m => m.canonical_model_id);
  const pendingReconciliationTotal = costReconciliations.reduce(
    (sum, item) => sum + (item.affected_requests || 0),
    0,
  );

  // Separate currently active terms vs scheduled future terms (AF1 254).
  const nowMs = Date.now();
  const scheduledFutureTerms = useMemo(
    () =>
      savedTerms.filter(
        t => t.status === 'active' && Date.parse(t.effective_from) > nowMs,
      ),
    [nowMs, savedTerms],
  );

  const showAlerts = sectionPart === 'all' || sectionPart === 'alerts';
  const showAgreements = sectionPart === 'all' || sectionPart === 'agreements';

  const showSection =
    (showAlerts &&
      (awaitingPricingModels.length > 0 ||
        pricingRequiredModels.length > 0 ||
        preparingModels.length > 0 ||
        costReconciliations.length > 0)) ||
    (showAgreements && (savedTerms.length > 0 || allKeys.length > 0 || policies.length > 0)) ||
    termsDialogOpen ||
    sellingDialogOpen;

  if (!showSection && !loadError) return null;

  return (
    <section
      className="space-y-4"
      aria-label={
        sectionPart === 'alerts'
          ? uiT('Purchase cost status', '采购成本状态')
          : uiT('Account procurement terms', '账户采购条款')
      }
    >
      {banner && (
        <div role="status" className="flex items-center gap-2 text-sm text-foreground">
          <span
            className="flex size-5 shrink-0 items-center justify-center rounded-full border border-emerald-600/40 text-emerald-700 dark:border-emerald-400/40 dark:text-emerald-400"
            aria-hidden="true"
          >
            <IconCheck size={13} />
          </span>
          <span className="min-w-0 break-words">{banner}</span>
        </div>
      )}

      {loadError && showAlerts && (
        <Alert variant="destructive">
          <AlertDescription>{loadError}</AlertDescription>
        </Alert>
      )}

      {/* Z1 .86 / AD1 247–248: Historical cross-key cost reconciliation notice (read-only) */}
      {showAlerts && costReconciliations.length > 0 && (
        <div className="flex flex-col gap-3 rounded-xl border border-border bg-card px-4 py-3.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="text-sm font-medium text-foreground">
              {uiF('{0} purchase costs pending review', [pendingReconciliationTotal])}
            </p>
            <p className="text-xs text-muted-foreground break-words">
              {uiT(
                'Excluded from confirmed payable totals and margin until reconciled. Customer bills remain unchanged.',
                '核对完成前暂不计入已确认应付和毛利，客户账单保持不变。',
              )}
            </p>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="self-start sm:self-center"
            onClick={event => {
              termsTriggerRef.current = event.currentTarget;
              setReconcileDetailOpen(true);
            }}
          >
            {uiT('View details', '查看明细')}
          </Button>
        </div>
      )}

      {/* W1 207 / N1 150: Models needing purchase price agreement */}
      {showAlerts && awaitingPricingModels.length > 0 && (
        <div className="flex flex-col gap-3 rounded-xl border border-border bg-card px-4 py-3.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="text-sm font-medium text-foreground">
              {uiT('Purchase price needed', '缺少采购价')}
            </p>
            <p className="text-xs text-muted-foreground break-words">
              {awaitingNames.length === 1
                ? uiF('{0} is waiting for your account procurement terms before verification.', [
                    awaitingNames[0],
                  ])
                : uiF('{0} models are waiting for account procurement terms: {1}', [
                    awaitingNames.length,
                    awaitingNames.slice(0, 3).join(', '),
                  ])}
            </p>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="self-start sm:self-center"
            onClick={event => {
              termsTriggerRef.current = event.currentTarget;
              const awaitingVendorIds = Array.from(
                new Set(awaitingPricingModels.map(m => m.vendor_id)),
              );
              const matchedKey =
                awaitingVendorIds.length === 1
                  ? allKeys.find(k => k.vendor_id === awaitingVendorIds[0]) ?? null
                  : null;
              setTermsTargetKey(matchedKey ? { key: matchedKey, existingLabel: null } : null);
              setTermsDialogOpen(true);
            }}
          >
            {uiT('Add purchase price', '补充采购价')}
          </Button>
        </div>
      )}

      {/* W1 212 / R1 172–179: Purchase price saved, selling authorization needed */}
      {showAlerts && pricingRequiredModels.length > 0 && (
        <div className="flex flex-col gap-3 rounded-xl border border-border bg-card px-4 py-3.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="text-sm font-medium text-foreground">
              {uiT('Purchase price saved · Authorization needed', '采购价已保存 · 待授权使用')}
            </p>
            <p className="text-xs text-muted-foreground break-words">
              {pricingReqNames.length === 1
                ? uiF('{0} has verified procurement terms and needs one workspace or standard selling authorization.', [
                    pricingReqNames[0],
                  ])
                : uiF('{0} models have verified procurement terms and need selling authorization.', [
                    pricingReqNames.length,
                  ])}
            </p>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="self-start sm:self-center"
            onClick={event => {
              sellingTriggerRef.current = event.currentTarget;
              setSellingDialogOpen(true);
            }}
          >
            {uiT('Review proposal', '查看方案')}
          </Button>
        </div>
      )}

      {/* Q1 168–171: In-place reconciliation progress */}
      {showAlerts && preparingModels.length > 0 && (
        <div className="flex flex-col gap-3 rounded-xl border border-border bg-card px-4 py-3.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="text-sm font-medium text-foreground">
              {readyModels.length > 0
                ? uiF('{0} ready · verifying {1}', [
                    readyModels.length,
                    preparingNames.length === 1 ? preparingNames[0] : `${preparingNames.length}`,
                  ])
                : preparingNames.length === 1
                  ? uiF('Verifying {0}', [preparingNames[0]])
                  : uiF('Verifying {0} models', [preparingNames.length])}
            </p>
            <p className="text-xs text-muted-foreground">
              {uiT(
                'You can leave this page. Status updates automatically when verification finishes.',
                '您可以随时离开此页，后台完成核验后会自动更新状态。',
              )}
            </p>
          </div>
          <Button asChild variant="outline" size="sm" className="self-start sm:self-center">
            <Link to={`/admin/models?provider=${encodeURIComponent(providerSlugOrId)}`}>
              {uiT('View models', '查看模型')}
            </Link>
          </Button>
        </div>
      )}

      {/* AC1 .90/.94 (243–246) + AF1 254: Per-key persisted-ordinal procurement agreements */}
      {showAgreements && allKeys.length > 0 && (
        <div className="space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="text-sm font-semibold text-foreground">
              {uiT('Purchase agreements', '采购约定')}
            </h3>
          </div>
          <ul className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border">
            {allKeys.map(key => {
              const keyTerms = savedTerms.filter(t => matchesKeyAccount(t, key));
              const currentTerm =
                keyTerms.find(
                  t => t.status === 'active' && Date.parse(t.effective_from) <= nowMs,
                ) ?? null;
              const futureTerms = keyTerms.filter(
                t => t.status === 'active' && Date.parse(t.effective_from) > nowMs,
              );
              const basisLabel = currentTerm ? formatTermBasis(currentTerm, uiT, uiF) : null;
              const { title: rowTitle, addedLine } = formatKeyRowParts(key, locale, uiT, uiF);
              const isPaused = key.enabled === false;
              const refStatus =
                typeof currentTerm?.parsed_summary?.reference_status === 'string'
                  ? currentTerm.parsed_summary.reference_status
                  : null;
              return (
                <li
                  key={key.vendor_id}
                  className="flex flex-col gap-3 px-4 py-3.5 text-sm sm:flex-row sm:items-start sm:justify-between"
                >
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <IconFileText
                        size={15}
                        className="shrink-0 text-muted-foreground"
                        aria-hidden="true"
                      />
                      <span className="font-medium text-foreground break-words">{rowTitle}</span>
                      {isPaused && (
                        <Badge variant="outline">{uiT('Paused', '已暂停')}</Badge>
                      )}
                    </div>
                    {addedLine && (
                      <p className="text-xs text-muted-foreground break-words">{addedLine}</p>
                    )}
                    <p className="text-xs text-muted-foreground break-words">
                      {basisLabel
                        ? refStatus === 'official_reference_pending_background'
                          ? `${basisLabel} · ${uiT('Looking up official price automatically', '正在查询官方价，查到后自动核算。')}`
                          : basisLabel
                        : uiT('No purchase agreement yet', '暂未设置采购约定')}
                    </p>
                    {futureTerms.map(ft => {
                      const startLabel = formatCreatedStamp(ft.effective_from, locale);
                      return (
                        <p key={ft.id} className="text-xs text-muted-foreground break-words">
                          {uiF('{0} starting {1} · Switches automatically', [
                            formatTermBasis(ft, uiT, uiF),
                            startLabel || ft.effective_from,
                          ])}
                        </p>
                      );
                    })}
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    {isPaused ? (
                      currentTerm ? (
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          onClick={event => {
                            termsTriggerRef.current = event.currentTarget;
                            setInspectTerm({
                              title: addedLine ? `${rowTitle} · ${addedLine}` : rowTitle,
                              term: currentTerm,
                            });
                          }}
                        >
                          {uiT('View agreement', '查看约定')}
                        </Button>
                      ) : null
                    ) : (
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={event => {
                          termsTriggerRef.current = event.currentTarget;
                          setTermsTargetKey({ key, existingLabel: basisLabel });
                          setTermsDialogOpen(true);
                        }}
                      >
                        {currentTerm
                          ? uiT('Update agreement', '更新约定')
                          : uiT('Add purchase price', '补充采购价')}
                      </Button>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {/* Scheduled future agreements not matched to a single listed key (AF1 254) */}
      {showAgreements && scheduledFutureTerms.length > 0 && allKeys.length === 0 && (
        <ul className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border">
          {scheduledFutureTerms.map(term => {
            const effFrom = formatDiscoveryTimestamp(term.effective_from, locale, uiT);
            return (
              <li
                key={term.id}
                className="flex flex-wrap items-start justify-between gap-3 px-4 py-3 text-sm"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-medium text-foreground">
                      {formatTermBasis(term, uiT, uiF)}
                    </span>
                    <Badge variant="outline">{uiT('Scheduled', '待生效')}</Badge>
                  </div>
                  <p className="text-xs text-muted-foreground">
                    {formatScopeLabel(term.model_scope, uiT, uiF)}
                    {effFrom ? ` · ${effFrom}` : ''} ·{' '}
                    {uiT('Switches automatically on the effective date.', '届时自动切换。')}
                  </p>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <ProcurementTermsDialog
        open={termsDialogOpen}
        token={token}
        providerId={providerId}
        providerName={providerName}
        targetVendorId={termsTargetKey?.key.vendor_id ?? null}
        targetKeyOrdinal={termsTargetKey?.key.key_ordinal ?? null}
        targetKeyHint={termsTargetKey?.key.credential_hint ?? null}
        targetKeyCreatedAt={termsTargetKey?.key.created_at ?? null}
        targetCredentialVersion={termsTargetKey?.key.credential_version ?? null}
        existingAgreementLabel={termsTargetKey?.existingLabel ?? null}
        onClose={() => {
          setTermsDialogOpen(false);
          setTermsTargetKey(null);
        }}
        onCloseAutoFocus={event => {
          if (!termsTriggerRef.current?.isConnected) return;
          event.preventDefault();
          termsTriggerRef.current.focus();
        }}
        onSaved={outcome => {
          setBanner(
            outcome.authorizedWaiver
              ? uiT(
                  'Agreement and authorization saved. Covered models are being verified automatically in the background.',
                  '采购价与授权已保存，覆盖模型正在后台自动核验并发布。',
                )
              : uiT(
                  'Purchase price saved. Existing customer prices remain unchanged.',
                  '采购价已保存，已有客户售价保持不变。',
                ),
          );
          void loadData();
          onReconcileQueued?.();
        }}
      />

      {/* Read-only agreement viewer for paused keys (AC1 244) */}
      <Dialog open={Boolean(inspectTerm)} onOpenChange={open => { if (!open) setInspectTerm(null); }}>
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!termsTriggerRef.current?.isConnected) return;
            event.preventDefault();
            termsTriggerRef.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiT('Purchase agreement', '采购约定')}</DialogTitle>
            <DialogDescription>{inspectTerm?.title ?? providerName}</DialogDescription>
          </DialogHeader>
          {inspectTerm && (
            <dl className="divide-y divide-border text-sm">
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{uiT('Agreement', '当前约定')}</dt>
                <dd className="text-right font-medium text-foreground">
                  {formatTermBasis(inspectTerm.term, uiT, uiF)}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{uiT('Scope', '适用范围')}</dt>
                <dd className="text-right font-medium text-foreground">
                  {formatScopeLabel(inspectTerm.term.model_scope, uiT, uiF)}
                </dd>
              </div>
              {inspectTerm.term.clause_text && (
                <div className="space-y-1 py-2.5">
                  <dt className="text-muted-foreground">{uiT('Original statement', '原始条款')}</dt>
                  <dd className="text-xs leading-relaxed text-foreground break-words">
                    {inspectTerm.term.clause_text}
                  </dd>
                </div>
              )}
            </dl>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setInspectTerm(null)}>
              {uiT('Close', '关闭')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Read-only pending cost reconciliation detail dialog (Z1 .86 / AD1 248) */}
      <Dialog open={reconcileDetailOpen} onOpenChange={setReconcileDetailOpen}>
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!termsTriggerRef.current?.isConnected) return;
            event.preventDefault();
            termsTriggerRef.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {uiF('{0} costs pending reconciliation', [pendingReconciliationTotal])}
            </DialogTitle>
            <DialogDescription className="sr-only">
              {uiT('Details of supplier costs currently under reconciliation.', '待核对采购成本明细。')}
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-4">
            {costReconciliations.map(item => {
              const actualParts = formatKeyRowParts(
                {
                  vendor_id: item.actual_vendor_id,
                  key_ordinal: item.actual_key_ordinal,
                  credential_version: 1,
                  credential_hint: item.actual_credential_hint,
                  created_at: item.actual_created_at,
                },
                locale,
                uiT,
                uiF,
              );
              const attrParts = formatKeyRowParts(
                {
                  vendor_id: item.attributed_vendor_id,
                  key_ordinal: item.attributed_key_ordinal,
                  credential_version: 1,
                  credential_hint: item.attributed_credential_hint,
                  created_at: item.attributed_created_at,
                },
                locale,
                uiT,
                uiF,
              );
              const actualLabel = actualParts.addedLine
                ? `${actualParts.title} · ${actualParts.addedLine}`
                : actualParts.title;
              const attrLabel = attrParts.addedLine
                ? `${attrParts.title} · ${attrParts.addedLine}`
                : attrParts.title;
              return (
                <dl
                  key={`${item.canonical_model_id}:${item.actual_vendor_id}:${item.attributed_vendor_id}`}
                  className="divide-y divide-border text-sm"
                >
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Model', '模型')}</dt>
                    <dd className="text-right font-medium text-foreground break-words">
                      {item.display_name || item.canonical_model_id}
                    </dd>
                  </div>
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Actual key used', '实际使用')}</dt>
                    <dd className="text-right font-medium text-foreground">{actualLabel}</dd>
                  </div>
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Quoted from key', '原报价来自')}</dt>
                    <dd className="text-right font-medium text-foreground">{attrLabel}</dd>
                  </div>
                  {item.customer_charge_currency && (
                    <div className="flex items-baseline justify-between gap-4 py-2.5">
                      <dt className="text-muted-foreground">
                        {uiT('Corresponding customer charges', '对应客户扣款')}
                      </dt>
                      <dd className="text-right font-medium tabular-nums text-foreground">
                        {formatFinancialMoney(
                          item.total_customer_charge_nanos,
                          item.customer_charge_currency,
                        )}
                      </dd>
                    </div>
                  )}
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Purchase cost', '采购成本')}</dt>
                    <dd className="text-right font-medium text-foreground">
                      {uiT('Pending review', '待核对')}
                    </dd>
                  </div>
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Customer bill', '客户账单')}</dt>
                    <dd className="text-right font-medium text-foreground">
                      {uiT('Unchanged', '保持不变')}
                    </dd>
                  </div>
                </dl>
              );
            })}
          </div>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setReconcileDetailOpen(false)}>
              {uiT('Close', '关闭')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <StandaloneSellingAuthorizationDialog
        open={sellingDialogOpen}
        token={token}
        providerId={providerId}
        providerName={providerName}
        onClose={() => setSellingDialogOpen(false)}
        onCloseAutoFocus={event => {
          if (!sellingTriggerRef.current?.isConnected) return;
          event.preventDefault();
          sellingTriggerRef.current.focus();
        }}
        onAuthorized={() => {
          setBanner(
            uiT(
              'Authorization saved. Covered models are being verified automatically in the background.',
              '授权已保存，覆盖模型正在后台自动核验并发布。',
            ),
          );
          void loadData();
          onReconcileQueued?.();
        }}
      />
    </section>
  );
}
