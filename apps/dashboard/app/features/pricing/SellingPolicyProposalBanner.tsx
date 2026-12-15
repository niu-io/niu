import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router';
import { IconChevronDown } from '@tabler/icons-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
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
import { useDashboardContext } from '@/shell/dashboard-context';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { formatDiscoveryTimestamp } from '@/features/providers/components/ProviderDiscoveryDialog';
import { useScheduledDueRefresh } from '@/features/providers/useScheduledDueRefresh';
import {
  createCommercialSellingPolicy,
  createIdempotencyKey,
  listCommercialSellingPolicies,
  revokeCommercialSellingPolicy,
  type CommercialSellingPolicyProposal,
  type CommercialSellingPolicyRecord,
  type WorkspaceSellingTarget,
} from '@/features/providers/api';

function policyCoveredModels(policy: CommercialSellingPolicyRecord): string[] {
  if (Array.isArray(policy.covered_models) && policy.covered_models.length > 0) {
    return policy.covered_models;
  }
  const scopeModels = policy.model_scope?.models;
  if (Array.isArray(scopeModels)) {
    return scopeModels.filter((m): m is string => typeof m === 'string');
  }
  return [];
}

/**
 * Reused on the existing Standard Pricing page (R1 172–179 + V1 200–206).
 * - Keeps workspace waivers (`工作空间免扣款`) clearly separate from Standard Pricing.
 * - Shows a proposal ONLY when commercial authorization is genuinely missing.
 * - Rehydrates effective waivers & in-progress verifications from the server so
 *   confirmations stay visible across reloads and navigation.
 * - Offers a direct "Use" (`使用`) action ONLY when the model is callable and the
 *   current user has access to that target workspace, opening that workspace & exact
 *   model without changing unrelated defaults.
 */
export default function SellingPolicyProposalBanner({
  token,
  standardPriceModels,
  onAuthorized,
  onStateChange,
}: {
  token: string;
  standardPriceModels?: ReadonlySet<string>;
  onAuthorized?: () => void;
  onStateChange?: (state: { hasActiveEntitlement: boolean; hasProposals: boolean }) => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const { workspaces: userWorkspaces } = useDashboardContext();
  const [policies, setPolicies] = useState<CommercialSellingPolicyRecord[]>([]);
  const [proposals, setProposals] = useState<CommercialSellingPolicyProposal[]>([]);
  const [workspaces, setWorkspaces] = useState<WorkspaceSellingTarget[]>([]);
  const [dismissedKinds, setDismissedKinds] = useState<string[]>([]);
  const [refreshError, setRefreshError] = useState('');

  // Single-level confirmation dialog for a missing authorization proposal (201–202)
  const [activeProposal, setActiveProposal] = useState<CommercialSellingPolicyProposal | null>(null);
  const [selectedWorkspaceId, setSelectedWorkspaceId] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const idemKeyRef = useRef<string | null>(null);

  // Single-level detail & revocation dialog for an active waiver/policy (204–206)
  const [detailPolicyId, setDetailPolicyId] = useState<string | null>(null);
  const [revokeBusy, setRevokeBusy] = useState(false);
  const [revokeError, setRevokeError] = useState('');
  const detailTriggerRef = useRef<HTMLButtonElement | null>(null);

  const load = useCallback(
    async (signal?: AbortSignal) => {
      if (!token) return;
      try {
        const res = await listCommercialSellingPolicies(token, signal);
        if (signal?.aborted) return;
        const activeRows = Array.isArray(res?.data)
          ? res.data.filter(p => p.status === 'active')
          : [];
        setPolicies(activeRows);
        setProposals(Array.isArray(res?.proposals) ? res.proposals : []);
        const ws = Array.isArray(res?.workspaces) ? res.workspaces : [];
        setWorkspaces(ws);
        setRefreshError('');
      } catch {
        if (signal?.aborted) return;
        // V1 203: Never erase already-loaded rules when a background refresh fails!
        setRefreshError(
          uiT(
            'Could not refresh waiver status. Existing rules remain intact and will retry automatically.',
            '暂时无法刷新授权状态，已有规则保持不变并将自动重试。',
          ),
        );
      }
    },
    [token, uiT],
  );

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  const hasVerifyingPolicy = useMemo(
    () => policies.some(p => p.effective_state === 'verifying'),
    [policies],
  );

  // V1 203–204 / O1: Coalesced background refresh while a newly authorized waiver verifies.
  useScheduledDueRefresh({
    dueTimestamps: [],
    hasActiveWork: hasVerifyingPolicy || Boolean(refreshError),
    enabled: Boolean(token),
    onRefresh: useCallback(() => {
      void load();
    }, [load]),
  });

  const activeWaivers = useMemo(
    () => policies.filter(p => p.scope_type === 'workspace' && p.rule_kind === 'workspace_waiver'),
    [policies],
  );
  // Y1 (.150, 223): Do not duplicate already-effective standard prices above the
  // Standard Pricing list — only surface non-waiver policies that are still verifying
  // or cover a model not yet listed in the standard price directory below.
  const otherPolicies = useMemo(
    () =>
      policies.filter(p => {
        if (p.scope_type === 'workspace' && p.rule_kind === 'workspace_waiver') return false;
        if (p.effective_state === 'verifying') return true;
        if (!standardPriceModels || standardPriceModels.size === 0) return true;
        const covered = policyCoveredModels(p);
        if (covered.length === 0) return true;
        return !covered.every(model => standardPriceModels.has(model));
      }),
    [policies, standardPriceModels],
  );
  const visibleProposals = proposals.filter(p => !dismissedKinds.includes(p.kind));
  const waiverProposals = visibleProposals.filter(p => p.kind === 'workspace_waiver');
  const commercialProposals = visibleProposals.filter(p => p.kind !== 'workspace_waiver');

  const hasActiveEntitlement = policies.length > 0;
  const hasVisibleProposals = visibleProposals.length > 0;
  useEffect(() => {
    onStateChange?.({
      hasActiveEntitlement,
      hasProposals: hasVisibleProposals,
    });
  }, [hasActiveEntitlement, hasVisibleProposals, onStateChange]);

  const detailPolicy = useMemo(
    () => (detailPolicyId ? policies.find(p => p.id === detailPolicyId) ?? null : null),
    [detailPolicyId, policies],
  );

  if (
    activeWaivers.length === 0 &&
    otherPolicies.length === 0 &&
    visibleProposals.length === 0 &&
    !refreshError
  ) {
    return null;
  }

  function openProposalDialog(
    proposal: CommercialSellingPolicyProposal,
    trigger: HTMLButtonElement | null,
  ) {
    triggerRef.current = trigger;
    setError('');
    idemKeyRef.current = null;
    // V1 200–202: Reset selection across proposals; preselect ONLY if single workspace exists!
    setSelectedWorkspaceId(workspaces.length === 1 ? workspaces[0].project_id : '');
    setActiveProposal(proposal);
  }

  const selectedWsName =
    workspaces.find(w => w.project_id === selectedWorkspaceId)?.project_name ?? '';

  async function handleConfirm() {
    if (!activeProposal || busy) return;
    const wsId = workspaces.length === 1 ? workspaces[0].project_id : selectedWorkspaceId;
    if (activeProposal.scope_type === 'workspace' && !wsId) {
      setError(uiT('Select a workspace to authorize.', '请选择需要授权的工作空间。'));
      return;
    }
    const exactModels = Array.from(
      new Set(activeProposal.models.map(m => m.canonical_model_id)),
    );
    if (exactModels.length === 0) return;
    if (!idemKeyRef.current) {
      idemKeyRef.current = createIdempotencyKey('pricing-policy');
    }
    setBusy(true);
    setError('');
    try {
      const saved = await createCommercialSellingPolicy(
        token,
        {
          scope_type: activeProposal.scope_type,
          ...(activeProposal.scope_type === 'workspace' && wsId ? { workspace_id: wsId } : {}),
          scope_kind: 'models',
          models: exactModels,
          rule_kind: activeProposal.rule_kind,
          currency: activeProposal.currency,
        },
        { idempotencyKey: idemKeyRef.current },
      );
      // V1 203: Replace proposal IN PLACE with the saved record in verifying state!
      const optimisticPolicy: CommercialSellingPolicyRecord = {
        ...saved.data,
        effective_state: 'verifying',
        covered_models: exactModels,
        callable_models: [],
      };
      setPolicies(prev => [
        optimisticPolicy,
        ...prev.filter(item => item.id !== optimisticPolicy.id),
      ]);
      setProposals(prev => prev.filter(p => p.kind !== activeProposal.kind));
      setActiveProposal(null);
      idemKeyRef.current = null;
      void load();
      onAuthorized?.();
    } catch (err) {
      setError(
        err instanceof Error
          ? uiT(err.message)
          : uiT('Could not authorize this policy.', '暂时无法确认该售价策略，请重试。'),
      );
    } finally {
      setBusy(false);
    }
  }

  async function handleRevokeDetailPolicy() {
    if (!detailPolicy || revokeBusy) return;
    setRevokeBusy(true);
    setRevokeError('');
    try {
      await revokeCommercialSellingPolicy(token, detailPolicy.id);
      setPolicies(prev => prev.filter(p => p.id !== detailPolicy.id));
      setDetailPolicyId(null);
      void load();
      onAuthorized?.();
    } catch (err) {
      setRevokeError(
        err instanceof Error
          ? uiT(err.message)
          : uiT('Could not revoke this authorization.', '暂时无法撤销该授权，请重试。'),
      );
    } finally {
      setRevokeBusy(false);
    }
  }

  function buildUseHrefForPolicy(policy: CommercialSellingPolicyRecord): string | null {
    const callable = policy.callable_models ?? [];
    if (policy.effective_state !== 'ready' || callable.length === 0) return null;
    if (policy.scope_type === 'workspace' && policy.project_id) {
      const authorizedWs = (userWorkspaces ?? []).find(w => w.id === policy.project_id);
      if (!authorizedWs && (userWorkspaces?.length ?? 0) > 0) {
        return null;
      }
      const wsSeg =
        authorizedWs?.slug || policy.project_slug || policy.project_id;
      const sp = new URLSearchParams({
        model: callable[0],
        workspace: wsSeg,
      });
      return `/generations?${sp.toString()}`;
    }
    return null;
  }

  return (
    <div className="space-y-4">
      {refreshError && (
        <Alert>
          <AlertDescription>{refreshError}</AlertDescription>
        </Alert>
      )}

      {/* V1 200–206: Workspace waivers section (clearly separate from Standard Pricing) */}
      {(waiverProposals.length > 0 || activeWaivers.length > 0) && (
        <section className="space-y-2.5" aria-label={uiT('Workspace waivers', '工作空间免扣款')}>
          <h2 className="text-sm font-semibold text-foreground">
            {uiT('Workspace waivers', '工作空间免扣款')}
          </h2>

          {waiverProposals.map(proposal => {
            const singleModel = proposal.models.length === 1 ? proposal.models[0] : null;
            return (
              <div
                key={proposal.kind}
                className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card px-4 py-3.5"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <p className="text-sm font-semibold text-foreground break-all">
                    {singleModel
                      ? singleModel.display_name || singleModel.canonical_model_id
                      : uiF('{0} zero-fee models', [proposal.models.length])}
                  </p>
                  <p className="text-xs text-muted-foreground">
                    {uiT('Self-hosted · Zero purchase fee', '自建服务 · 采购费用为零')}
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={() => setDismissedKinds(prev => [...prev, proposal.kind])}
                  >
                    {uiT('Dismiss', '暂不采用')}
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={event => openProposalDialog(proposal, event.currentTarget)}
                  >
                    {workspaces.length > 1
                      ? uiT('Choose workspace', '选择工作空间')
                      : uiT('Review waiver', '查看免扣款')}
                  </Button>
                </div>
              </div>
            );
          })}

          {activeWaivers.map(policy => {
            const models = policyCoveredModels(policy);
            const title =
              models.length === 1
                ? models[0]
                : models.length > 1
                  ? uiF('{0} models count', [models.length])
                  : policy.statement_summary;
            const wsName = policy.project_name || uiT('Workspace', '工作空间');
            const isReady = policy.effective_state === 'ready';
            const isVerifying = policy.effective_state === 'verifying';
            const useHref = buildUseHrefForPolicy(policy);
            return (
              <div
                key={policy.id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card px-4 py-3.5"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <p className="text-sm font-semibold text-foreground break-all">{title}</p>
                  <p className="text-xs text-muted-foreground">
                    {isVerifying
                      ? uiF('{0} · Verifying, safe to leave', [wsName])
                      : isReady
                        ? uiF('{0} · Active', [wsName])
                        : uiF('{0} · Waiver authorized', [wsName])}
                  </p>
                </div>
                {!isVerifying && (
                  <div className="flex shrink-0 items-center gap-2">
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={event => {
                        detailTriggerRef.current = event.currentTarget;
                        setRevokeError('');
                        setDetailPolicyId(policy.id);
                      }}
                    >
                      {uiT('View details', '查看详情')}
                    </Button>
                    {useHref && (
                      <Button asChild size="sm">
                        <Link to={useHref}>{uiT('Use', '使用')}</Link>
                      </Button>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </section>
      )}

      {/* Commercial selling policy proposals (R1 172–175) */}
      {commercialProposals.map(proposal => (
        <div
          key={proposal.kind}
          className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card px-4 py-3.5"
        >
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="text-sm font-semibold text-foreground">
              {proposal.models.length === 1
                ? proposal.models[0].display_name || proposal.models[0].canonical_model_id
                : uiT('New standard text models', '新增标准文本模型')}
            </p>
            <p className="text-xs text-muted-foreground">
              {uiF('{0} newly verified models ready for automatic customer billing. Existing prices remain unchanged.', [
                proposal.models.length,
              ])}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => setDismissedKinds(prev => [...prev, proposal.kind])}
            >
              {uiT('Dismiss', '暂不采用')}
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={event => openProposalDialog(proposal, event.currentTarget)}
            >
              {uiT('Review proposal', '查看方案')}
            </Button>
          </div>
        </div>
      ))}

      {/* Other active selling policies */}
      {otherPolicies.length > 0 && (
        <div className="space-y-2">
          {otherPolicies.map(policy => {
            const models = policyCoveredModels(policy);
            const title =
              models.length === 1
                ? models[0]
                : policy.statement_summary;
            const targetLabel =
              policy.project_name || uiT('Standard pricing', '标准售价');
            const isVerifying = policy.effective_state === 'verifying';
            const isReady = policy.effective_state === 'ready';
            const useHref = buildUseHrefForPolicy(policy);
            return (
              <div
                key={policy.id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card px-4 py-3.5"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <p className="text-sm font-semibold text-foreground break-all">{title}</p>
                  <p className="text-xs text-muted-foreground">
                    {isVerifying
                      ? uiF('{0} · Verifying, safe to leave', [targetLabel])
                      : isReady
                        ? uiF('{0} · Active', [targetLabel])
                        : policy.statement_summary}
                  </p>
                </div>
                {!isVerifying && (
                  <div className="flex shrink-0 items-center gap-2">
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={event => {
                        detailTriggerRef.current = event.currentTarget;
                        setRevokeError('');
                        setDetailPolicyId(policy.id);
                      }}
                    >
                      {uiT('View details', '查看详情')}
                    </Button>
                    {useHref && (
                      <Button asChild size="sm">
                        <Link to={useHref}>{uiT('Use', '使用')}</Link>
                      </Button>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}

      {/* Single-level confirmation dialog (V1 201–202 / R1 173) */}
      <Dialog
        open={Boolean(activeProposal)}
        onOpenChange={next => {
          if (!next && !busy) setActiveProposal(null);
        }}
      >
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!triggerRef.current?.isConnected) return;
            event.preventDefault();
            triggerRef.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {activeProposal?.kind === 'workspace_waiver'
                ? uiT('Workspace waiver', '工作空间免扣款')
                : uiT('Confirm customer pricing', '确认客户售价')}
            </DialogTitle>
            <DialogDescription>
              {activeProposal?.kind === 'workspace_waiver'
                ? uiT(
                    'Only the selected workspace uses this model without charge. Prices for other models and workspaces remain unchanged.',
                    '仅所选工作空间使用这个模型时免扣款。其他模型和工作空间的价格不变。',
                  )
                : uiT(
                    'Applies only to the listed models. Existing published and customer contract prices remain unchanged.',
                    '仅对列出的模型生效，已有标准售价与客户合同价保持不变。',
                  )}
            </DialogDescription>
          </DialogHeader>

          {activeProposal && (
            <div className="space-y-4">
              {activeProposal.models.length === 1 ? (
                <p className="text-sm font-semibold text-foreground break-all">
                  {activeProposal.models[0].canonical_model_id}
                </p>
              ) : (
                <details className="rounded-lg border border-border px-3 py-2 text-xs">
                  <summary className="cursor-pointer font-medium text-foreground">
                    {uiF('Covered models ({0})', [activeProposal.models.length])}
                  </summary>
                  <ul className="mt-2 space-y-1 font-mono text-muted-foreground">
                    {activeProposal.models.map(m => (
                      <li key={`${m.provider_id}:${m.canonical_model_id}`}>
                        {m.canonical_model_id}
                      </li>
                    ))}
                  </ul>
                </details>
              )}

              <dl className="divide-y divide-border text-xs">
                <div className="flex items-baseline justify-between gap-4 py-2">
                  <dt className="text-muted-foreground">{uiT('Billing rule', '计费依据')}</dt>
                  <dd className="text-right font-medium text-foreground">
                    {activeProposal.kind === 'workspace_waiver'
                      ? uiT('Workspace waiver ($0.00)', '工作空间免扣款（$0.00）')
                      : uiT('Verified upstream rate', '按核实上游费率结算')}
                  </dd>
                </div>
                <div className="flex items-baseline justify-between gap-4 py-2">
                  <dt className="text-muted-foreground">{uiT('Future models', '后续新增模型')}</dt>
                  <dd className="text-right font-medium text-foreground">
                    {uiT('Not included', '不包含')}
                  </dd>
                </div>
              </dl>

              {activeProposal.scope_type === 'workspace' && workspaces.length > 0 && (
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
                          <span>{selectedWsName || uiT('Choose workspace', '选择工作空间')}</span>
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
              onClick={() => setActiveProposal(null)}
            >
              {uiT('Cancel', '取消')}
            </Button>
            <Button
              type="button"
              disabled={
                busy ||
                (activeProposal?.scope_type === 'workspace' &&
                  workspaces.length > 1 &&
                  !selectedWorkspaceId)
              }
              onClick={() => void handleConfirm()}
            >
              {busy
                ? uiT('Confirming…', '正在确认…')
                : activeProposal?.kind === 'workspace_waiver'
                  ? uiT('Confirm waiver', '确认免扣款')
                  : uiT('Confirm', '确认采用')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Single-level detail & revocation dialog for an active waiver/policy (V1 204–206) */}
      <Dialog
        open={Boolean(detailPolicy)}
        onOpenChange={next => {
          if (!next && !revokeBusy) setDetailPolicyId(null);
        }}
      >
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!detailTriggerRef.current?.isConnected) return;
            event.preventDefault();
            detailTriggerRef.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {detailPolicy?.rule_kind === 'workspace_waiver'
                ? uiT('Workspace waiver', '工作空间免扣款')
                : uiT('Selling policy details', '售价授权详情')}
            </DialogTitle>
            <DialogDescription className="sr-only">
              {uiT('Effective scope and future impact of revoking this authorization.', '当前生效范围及撤销后的后续影响说明。')}
            </DialogDescription>
          </DialogHeader>

          {detailPolicy && (
            <div className="space-y-4">
              <dl className="divide-y divide-border text-sm">
                <div className="flex items-baseline justify-between gap-4 py-2.5">
                  <dt className="text-muted-foreground">{uiT('Covered models', '覆盖模型')}</dt>
                  <dd className="min-w-0 break-all text-right font-medium text-foreground">
                    {policyCoveredModels(detailPolicy).join(', ') || uiT('Covered scope', '适用范围')}
                  </dd>
                </div>
                <div className="flex items-baseline justify-between gap-4 py-2.5">
                  <dt className="text-muted-foreground">{uiT('Target workspace', '适用工作空间')}</dt>
                  <dd className="text-right font-medium text-foreground">
                    {detailPolicy.project_name || uiT('Standard pricing', '标准售价')}
                  </dd>
                </div>
                <div className="flex items-baseline justify-between gap-4 py-2.5">
                  <dt className="text-muted-foreground">{uiT('Billing rule', '计费依据')}</dt>
                  <dd className="text-right font-medium text-foreground">
                    {detailPolicy.rule_kind === 'workspace_waiver'
                      ? uiT('Workspace waiver ($0.00)', '工作空间免扣款（$0.00）')
                      : uiT('Verified upstream rate', '按核实上游费率结算')}
                  </dd>
                </div>
                {formatDiscoveryTimestamp(detailPolicy.authorized_at, locale, uiT) && (
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Authorized at', '生效时间')}</dt>
                    <dd className="text-right font-medium text-foreground">
                      {formatDiscoveryTimestamp(detailPolicy.authorized_at, locale, uiT)}
                    </dd>
                  </div>
                )}
              </dl>

              <p className="text-xs text-muted-foreground leading-relaxed">
                {uiT(
                  'Revoking stops automatic enrollment for future models without changing historical receipts or already-published customer prices.',
                  '撤销后不再自动延续到后续新增模型，历史账单与已发布客户价格均保持不变。',
                )}
              </p>

              {revokeError && (
                <p role="alert" className="text-sm text-destructive">
                  {revokeError}
                </p>
              )}
            </div>
          )}

          <DialogFooter className="gap-2 sm:justify-between">
            <Button
              type="button"
              variant="ghost"
              className="text-destructive hover:text-destructive"
              disabled={revokeBusy}
              onClick={() => void handleRevokeDetailPolicy()}
            >
              {revokeBusy
                ? uiT('Revoking…', '正在撤销…')
                : uiT('Revoke authorization', '撤销授权')}
            </Button>
            <Button
              type="button"
              variant="outline"
              disabled={revokeBusy}
              onClick={() => setDetailPolicyId(null)}
            >
              {uiT('Close', '关闭')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
