import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { IconCheck, IconFileText } from '@tabler/icons-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { formatDiscoveryTimestamp } from '@/features/providers/components/ProviderDiscoveryDialog';
import { useScheduledDueRefresh } from '@/features/providers/useScheduledDueRefresh';
import {
  listCommercialSellingPolicies,
  listProviderProcurementTerms,
  type CommercialSellingPolicyRecord,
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

export default function AccountProcurementTermsSection({
  token,
  providerId,
  providerSlugOrId,
  providerName,
  onReconcileQueued,
}: {
  token: string;
  providerId: string;
  providerSlugOrId: string;
  providerName: string;
  onReconcileQueued?: () => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const [searchParams, setSearchParams] = useSearchParams();
  const [termsPayload, setTermsPayload] = useState<ProviderProcurementTermsListResponse | null>(null);
  const [policies, setPolicies] = useState<CommercialSellingPolicyRecord[]>([]);
  const [loadError, setLoadError] = useState('');
  const [banner, setBanner] = useState('');

  const [termsDialogOpen, setTermsDialogOpen] = useState(false);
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

  const savedTerms = Array.isArray(termsPayload?.data) ? termsPayload.data : [];
  const awaitingNames = awaitingPricingModels.map(m => m.canonical_model_id);
  const pricingReqNames = pricingRequiredModels.map(m => m.canonical_model_id);
  const preparingNames = preparingModels.map(m => m.canonical_model_id);

  const showSection =
    awaitingPricingModels.length > 0 ||
    pricingRequiredModels.length > 0 ||
    preparingModels.length > 0 ||
    savedTerms.length > 0 ||
    policies.length > 0 ||
    termsDialogOpen ||
    sellingDialogOpen;

  if (!showSection && !loadError) return null;

  return (
    <section
      className="space-y-4"
      aria-label={uiT('Account procurement terms', '账户采购条款')}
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

      {loadError && (
        <Alert variant="destructive">
          <AlertDescription>{loadError}</AlertDescription>
        </Alert>
      )}

      {/* W1 207 / N1 150: Models needing purchase price agreement */}
      {awaitingPricingModels.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card px-4 py-3.5">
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
            onClick={event => {
              termsTriggerRef.current = event.currentTarget;
              setTermsDialogOpen(true);
            }}
          >
            {uiT('Add purchase price', '补充采购价')}
          </Button>
        </div>
      )}

      {/* W1 212 / R1 172–179: Purchase price saved, selling authorization needed */}
      {pricingRequiredModels.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card px-4 py-3.5">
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
      {preparingModels.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card px-4 py-3.5">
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
          <Button asChild variant="outline" size="sm">
            <Link to={`/admin/models?provider=${encodeURIComponent(providerSlugOrId)}`}>
              {uiT('View models', '查看模型')}
            </Link>
          </Button>
        </div>
      )}

      {/* P1 158–163: Read-only per-account active & scheduled procurement agreements */}
      {savedTerms.length > 0 && (
        <div className="space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="text-sm font-semibold text-foreground">
              {uiT('Procurement agreements', '采购条款')}
            </h3>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={event => {
                termsTriggerRef.current = event.currentTarget;
                setTermsDialogOpen(true);
              }}
            >
              {uiT('Add purchase price', '补充采购价')}
            </Button>
          </div>
          <ul className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border">
            {savedTerms.map(term => {
              const effFrom = formatDiscoveryTimestamp(term.effective_from, locale, uiT);
              const effUntil = formatDiscoveryTimestamp(term.effective_until, locale, uiT);
              const isFuture = Date.parse(term.effective_from) > Date.now();
              return (
                <li key={term.id} className="flex flex-wrap items-start justify-between gap-3 px-4 py-3 text-sm">
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <IconFileText size={15} className="shrink-0 text-muted-foreground" aria-hidden="true" />
                      <span className="font-medium text-foreground">
                        {formatTermBasis(term, uiT, uiF)}
                      </span>
                      <Badge variant={term.status === 'active' && !isFuture ? 'secondary' : 'outline'}>
                        {term.status !== 'active'
                          ? uiT('Historical', '历史版本')
                          : isFuture
                            ? uiT('Scheduled', '待生效')
                            : uiT('Active', '生效中')}
                      </Badge>
                    </div>
                    <p className="text-xs text-muted-foreground break-words">
                      {formatScopeLabel(term.model_scope, uiT, uiF)}
                      {effFrom ? ` · ${effFrom}` : ''}
                      {effUntil ? ` – ${effUntil}` : ''}
                    </p>
                  </div>
                </li>
              );
            })}
          </ul>
        </div>
      )}

      <ProcurementTermsDialog
        open={termsDialogOpen}
        token={token}
        providerId={providerId}
        providerName={providerName}
        onClose={() => setTermsDialogOpen(false)}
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
              'Selling authorization saved. Covered models are being verified and published automatically.',
              '售价授权已保存，覆盖模型正在后台自动完成实测与发布。',
            ),
          );
          void loadData();
          onReconcileQueued?.();
        }}
      />
    </section>
  );
}
