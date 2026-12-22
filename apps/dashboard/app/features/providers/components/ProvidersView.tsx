import type { ProviderServiceDescriptor } from '@niu-io/sdk';
import ProviderConnectDialog from './ProviderConnectDialog';
import { endpointCurrency, useProbeBudget } from '@/features/providers/use-probe-budget';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useProviderParams } from '@/shell/provider-route';
import { Link, useNavigate, useSearchParams } from 'react-router';
import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import { IconDots, IconKey, IconServer2 as Router, IconPlus, IconPower, IconRefresh, IconShieldExclamation as ShieldAlert } from '@tabler/icons-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { Badge } from '@/components/ui/badge';
import { Checkbox } from '@/components/ui/checkbox';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { pooledConnectionsFor } from '@/features/provider-business/provider-model-actions';
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import PageHeader from '@/components/PageHeader';
import { FormSectionSkeleton, ListRowsSkeleton } from '@/components/PageSkeletons';
import { invalidateForMutation } from '@/lib/query-cache';
import type { AdminSession } from '@/shell/dashboard-context';
import { Button } from '@/components/ui/button';
import {
  cachedGet,
  defaultApiBase,
  formatCredentialBadge,
  peekCachedGet,
  ProviderRequestError,
  request,
  resolveBuiltinBrandSlug,
  providerAdapterApiLabels,
  type OnboardProviderCredentialResult,
  type ProviderConnection,
  type ProviderConnectionWrite,
  type ProviderModel,
  type ProviderCredentialOnboardingState,
  type ProviderCredentialPauseImpact,
  type VendorOnboardingJob,
  writeMayHaveCommitted,
} from '../api';
import ProviderEditor, { type ProviderConnectionCreate } from './ProviderEditor';
import { QwenTokenPlanKeyHint } from './QwenTokenPlanKeyHint';
import CredentialRequestLimit from './CredentialRequestLimit';
import CredentialCooldown from './CredentialCooldown';
import ConnectionModelHealth from './ConnectionModelHealth';


function isRetailPendingJob(job: VendorOnboardingJob): boolean {
  const cat = job.error_category ?? '';
  const code = job.error_code ?? '';
  return (
    cat === 'retail_pending' ||
    code === 'resume_retail_price_required' ||
    code === 'retail_price_required' ||
    code === 'resume_retail_below_cost' ||
    code === 'retail_below_cost' ||
    code === 'resume_retail_currency_mismatch' ||
    code === 'retail_currency_mismatch' ||
    code === 'resume_existing_offer_inactive' ||
    code === 'resume_no_callable_models' ||
    (job.verified_count > 0 && job.ready_count === 0)
  );
}

function isCandidateMissingJob(job: VendorOnboardingJob): boolean {
  const code = job.error_code ?? '';
  return (
    code === 'model_import_failed' ||
    code === 'candidate_model_missing' ||
    code === 'resume_no_models_discovered'
  );
}

function describeJobFailure(
  job: VendorOnboardingJob,
  context: 'rotate' | 'resume' | 'verify',
  uiT: (en: string, zh?: string) => string,
): string {
  const cat = job.error_category ?? '';
  const code = job.error_code ?? '';
  if (code === 'verification_currency_mismatch') return uiT('The verification currency differs from the purchase price. Choose the quoted currency and retry.', '验证币种与采购报价不一致。请改为报价币种，再次验证。');
  if (code === 'verification_budget_exhausted') return uiT('The verification limit was insufficient. Check the total limit before retrying.', '本次验证额度不足。请核对总上限后重试。');
  const msg = job.error_message ?? '';
  const isAuth = cat === 'auth' || code.includes('auth') || /401|403/i.test(msg);
  const is451 = cat === 'region_451' || code.includes('451') || /451/i.test(msg);
  const isQuota = cat === 'quota' || code.includes('quota') || /429/i.test(msg);
  const isCandidateMissing = isCandidateMissingJob(job);
  const isRetailPending = isRetailPendingJob(job);
  const isPricing =
    !isRetailPending &&
    !isCandidateMissing &&
    (job.status === 'waiting_pricing' ||
      cat === 'pricing_missing' ||
      code === 'resume_reverify_missing_pricing');
  const isTimeout = cat === 'timeout' || /timed out|timeout/i.test(msg);
  const isNetwork = cat === 'network' || /connect|reach|HTTP 5\d\d/i.test(msg);

  if (context === 'rotate') {
    if (code === 'verification_incomplete') return uiT(
      'Current key stays active. Review prices and budget for the models below.',
      '原密钥仍生效。请核对以下模型的报价和预算。',
    );
    if (isAuth) return uiT('New key rejected (401/403). Current key stays active.', '新密钥鉴权失败（401/403），原密钥仍生效。');
    if (is451) return uiT('Region blocked (451). Current key stays active.', '受地区限制（451），原密钥仍生效。');
    if (isQuota) return uiT('Rate limited (429). Current key stays active; retry later.', '新密钥限流或余额不足（429），原密钥仍生效。');
    if (isPricing) return uiT('No verified prices on new key. Current key stays active.', '新密钥模型暂无核实报价，原密钥仍生效。');
    if (isTimeout || isNetwork) return uiT('Could not reach provider. Current key stays active.', '未能连通上游，原密钥仍生效。');
    return uiT('Check failed. Current key stays active.', '核验未通过，原密钥仍生效。');
  }

  if (context === 'resume') {
    if (isAuth) return uiT('Auth failed (401/403). Key stays paused.', '鉴权失败（401/403），密钥保持停用。');
    if (is451) return uiT('Region blocked (451). Key stays paused.', '受地区限制（451），密钥保持停用。');
    if (isCandidateMissing) {
      return code === 'resume_no_models_discovered'
        ? uiT('No models returned. Key stays paused.', '未发现模型，密钥保持停用。')
        : uiT('Models not registered yet. Retry verification.', '模型候选未登记，请重试验证。');
    }
    if (isPricing) return uiT('Missing purchase prices or terms. Key stays paused.', '缺少采购报价或约定，密钥保持停用。');
    if (isRetailPending) {
      if (code === 'resume_retail_below_cost' || code === 'retail_below_cost') {
        return uiT('Selling price is below cost. Adjust pricing first.', '现行售价低于采购成本，请先调整售价。');
      }
      if (code === 'resume_retail_currency_mismatch' || code === 'retail_currency_mismatch') {
        return uiT('Platform currency does not match purchase currency.', '平台币种与采购币种不一致。');
      }
      if (code === 'resume_existing_offer_inactive') {
        return uiT('Existing offer is paused. Review offers before resuming.', '已有报价处于暂停状态，请核对后再恢复。');
      }
      return uiT('Missing standard selling price. Authorize publishing below or set one manually.', '缺少标准售价，可在下方授权发布或前往标准售价设置。');
    }
    if (code === 'activation_storage_error' || code === 'verification_storage_error') {
      return uiT('Verified, but saving failed. Key stays paused; no auto-retry.', '验证已完成但保存失败，密钥保持停用，未自动重发。');
    }
    return uiT('No callable models verified. Key stays paused.', '未验证到可调用模型，密钥保持停用。');
  }

  if (isAuth) return uiT('API key rejected (401/403).', '密钥被上游拒绝（401/403）。');
  if (is451) return uiT('Region restricted (451). Key remains valid.', '地区限制（451），未标记密钥失效。');
  if (isCandidateMissing) return uiT('Could not register models; no budget spent.', '模型候选未能登记，未消耗预算。');
  if (isRetailPending) return uiT('Verified, awaiting standard selling price.', '已通过验证，待发布标准售价。');
  if (isPricing) return uiT('Waiting for verified prices or procurement terms.', '等待核实报价或采购约定。');
  return msg || uiT('Verification did not complete.', '核验未完成。');
}

function useJobPoller(
  token: string,
  active: boolean,
  connectionId: string | undefined,
  jobId: string | undefined,
  pickJob: (data: ProviderCredentialOnboardingState, id: string) => VendorOnboardingJob | null | undefined,
  onJob: (job: VendorOnboardingJob, state: ProviderCredentialOnboardingState) => void,
  onProgressLost: (lost: boolean) => void,
  onFinished?: (job: VendorOnboardingJob) => void,
) {
  const callbacksRef = useRef({ pickJob, onJob, onProgressLost, onFinished });
  callbacksRef.current = { pickJob, onJob, onProgressLost, onFinished };
  useEffect(() => {
    if (!active || !connectionId || !jobId || !token) return;
    let cancelled = false;
    let timer: number | undefined;
    let attempts = 0;
    let misses = 0;
    const poll = async () => {
      try {
        const res = await request<{ data: ProviderCredentialOnboardingState }>(
          token,
          `/api/v1/admin/providers/connections/${encodeURIComponent(connectionId)}/onboarding`,
        );
        if (cancelled) return;
        const found = callbacksRef.current.pickJob(res.data, jobId);
        if (!found) {
          if (++misses >= 3) callbacksRef.current.onProgressLost(true);
          return;
        }
        misses = 0;
        callbacksRef.current.onProgressLost(false);
        callbacksRef.current.onJob(found, res.data);
        if (!['queued', 'running'].includes(found.status)) {
          cancelled = true;
          callbacksRef.current.onFinished?.(found);
        }
      } catch {
        if (!cancelled && ++misses >= 3) callbacksRef.current.onProgressLost(true);
      } finally {
        if (!cancelled) {
          attempts += 1;
          timer = window.setTimeout(() => void poll(), Math.min(6000, 1200 + 400 * attempts));
        }
      }
    };
    timer = window.setTimeout(() => void poll(), 1000);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [active, connectionId, jobId, token]);
}

export default function ProvidersView({ token, session, refreshWorkspace, catalogPath: _catalogPath = '/workspaces', providerId: explicitProviderId, providerSlug, fixedConnectionId, organizationId, embedded = false }: {
  catalogPath?: string;
  embedded?: boolean;
  fixedConnectionId?: string;
  organizationId?: string;
  providerId?: string;
  providerSlug?: string;
  token: string;
  session: AdminSession;
  refreshWorkspace: () => Promise<void>;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const navigate = useNavigate();
  const [search, setSearch] = useSearchParams();
  const requestedReplacement = fixedConnectionId || search.has('incident') ? null : search.get('replacement');
  function clearReplacementTarget() {
    if (!requestedReplacement) return;
    const next = new URLSearchParams(search);
    next.delete('replacement');
    setSearch(next, { replace: true });
  }
  const { providerId: routeProviderId, supplierId: routeSupplierId } = useProviderParams();
  const routeScopedId = routeProviderId ?? routeSupplierId;
  const providerId = explicitProviderId ?? routeScopedId ?? search.get('provider') ?? search.get('supplier');
  const resolvedBrand = resolveBuiltinBrandSlug(providerSlug);
  const connectionsPath = '/api/v1/admin/providers/connections' + (providerId ? '?supplier=' + encodeURIComponent(providerId) : '');
  const canManage = Boolean(session.permissions?.platform_admin || (session.kind === 'installation' && session.permissions?.manage_operators !== false));
  const cachedConnections = canManage && token ? peekCachedGet<{ data: ProviderConnection[] }>(token, connectionsPath)?.data ?? null : null;
  const initialConnections = cachedConnections && fixedConnectionId ? cachedConnections.filter(connection => connection.id === fixedConnectionId) : cachedConnections;
  const [connections, setConnections] = useState<ProviderConnection[]>(() => initialConnections ?? []);
  const [activeConnectionId, setActiveConnectionId] = useState(() => initialConnections?.[0]?.id ?? '');
  const [loadingConnections, setLoadingConnections] = useState(() => Boolean(canManage && token && !initialConnections));
  const [busy, setBusy] = useState(false);
  const [connected,setConnected]=useState<OnboardProviderCredentialResult>();
  const [addingConnection, setAddingConnection] = useState(false);
  const [editMode, setEditMode] = useState<'rename' | 'endpoint' | 'rotate' | 'verify' | null>(null);
  const [verifyNewKey, setVerifyNewKey] = useState(false);
  const [quickAddSecret, setQuickAddSecret] = useState('');
  const [quickAddAlias, setQuickAddAlias] = useState('');
  const [quickAddCustomMode, setQuickAddCustomMode] = useState(false);
  const quickAddIdemRef = useRef<string>(crypto.randomUUID());
  const verifyIdemRef = useRef<string>(crypto.randomUUID());
  const rotateIdemRef = useRef<string>(crypto.randomUUID());
  const resumeIdemRef = useRef<string>(crypto.randomUUID());
  const [resumeTarget, setResumeTarget] = useState<ProviderConnection | null>(null);
  const [resumeAutoPublishRetail, setResumeAutoPublishRetail] = useState(false);
  const [resumeJob, setResumeJob] = useState<VendorOnboardingJob | null>(null);
  const [resumeProgressLost, setResumeProgressLost] = useState(false);
  const [onboardingById, setOnboardingById] = useState<Record<string, ProviderCredentialOnboardingState>>({});
  const [editKeyName, setEditKeyName] = useState('');
  const [editKeySecret, setEditKeySecret] = useState('');
  const [editEndpointBase, setEditEndpointBase] = useState('');
  const [keyFilter, setKeyFilter] = useState('');
  const [rotateJob, setRotateJob] = useState<VendorOnboardingJob | null>(null);
  const [rotateProgressLost, setRotateProgressLost] = useState(false);
  const [verifyJob, setVerifyJob] = useState<VendorOnboardingJob | null>(null);
  const [verifyProgressLost, setVerifyProgressLost] = useState(false);
  const [allowUnprovenDeactivation, setAllowUnprovenDeactivation] = useState(false);
  const [acknowledgeLostModels, setAcknowledgeLostModels] = useState(false);
  const [reconnectingConnection, setReconnectingConnection] = useState<ProviderConnection | null>(null);
  const [reconnectApiKey, setReconnectApiKey] = useState('');
  const [disableTarget, setDisableTarget] = useState<ProviderConnection | null>(null);
  const [pauseImpact, setPauseImpact] = useState<ProviderCredentialPauseImpact | null>(null);
  const [pauseImpactLoading, setPauseImpactLoading] = useState(false);

  const [disconnectTarget, setDisconnectTarget] = useState<ProviderConnection | null>(null);
  const [rateLimitTarget, setRateLimitTarget] = useState<ProviderConnection | null>(null);
  const credentialTrigger = useRef<HTMLButtonElement | null>(null);
  function restoreCredentialFocus(event: Event) {
    if (credentialTrigger.current?.isConnected) {
      event.preventDefault();
      credentialTrigger.current.focus();
    }
  }
  const rateLimitTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const authController = useRef<AbortController | null>(null);
  const activeConnection = connections.find(connection => connection.id === activeConnectionId) ?? connections[0] ?? null;
  const [presetTarget, setPresetTarget] = useState<ProviderServiceDescriptor>();
  // Pin the displayed destination when opening the form. Reordering keys or
  // receiving a background refresh must never redirect an entered secret.
  const [keyTarget, setKeyTarget] = useState<{api_base: string; adapter: ProviderConnection['adapter']; preset?: string}>();
  function openKeyForm() {
    const preset = presetTarget?.id === resolvedBrand ? presetTarget : undefined;
    const first = connections[0];
    const sameEndpoint = first?.api_base && connections.every(c => c.api_base === first.api_base && c.adapter === first.adapter);
    setKeyTarget(resolvedBrand
      ? preset && { api_base: preset.api_base, adapter: preset.protocol, preset: preset.id }
      : sameEndpoint ? { api_base: first.api_base, adapter: first.adapter } : undefined);
    setVerifyNewKey(false);
    setQuickAddSecret('');
    setQuickAddAlias('');
    setQuickAddCustomMode(false);
    quickAddIdemRef.current = crypto.randomUUID();
    resetBudget();
    setAddingConnection(true);
  }
  const quickMode = !!providerId && !quickAddCustomMode && !!keyTarget?.api_base;
  const { probeCurrency, capLabel, capNanos, resetBudget, budgetFields, connectionBudget, reviewFirst, reviewNotice } = useProbeBudget(
    addingConnection ? keyTarget?.api_base : (resumeTarget ?? reconnectingConnection ?? activeConnection)?.api_base,
  );
  const authGeneration = useRef(0);
  useEffect(() => {
    if (!editMode && !addingConnection && !resumeTarget && !reconnectingConnection) resetBudget();
  }, [editMode, addingConnection, resumeTarget, reconnectingConnection, resetBudget]);
  const busyRef = useRef(false);
  const currentScope = useRef({ activeConnectionId, token, canManage });
  currentScope.current = { activeConnectionId, token, canManage };

  const editingConnection = editMode !== null;

  function openRenameKeyDialog(connection: ProviderConnection, trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setActiveConnectionId(connection.id);
    setEditKeyName(connection.name);
    setEditMode('rename');
  }

  function openRotateKeyDialog(connection: ProviderConnection, trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setRotateJob(null);
    setRotateProgressLost(false);
    setVerifyJob(null);
    setVerifyProgressLost(false);
    setAllowUnprovenDeactivation(false);
    setAcknowledgeLostModels(false);
    rotateIdemRef.current = crypto.randomUUID();
    setActiveConnectionId(connection.id);
    setEditKeySecret('');
    setEditMode('rotate');
    if(connection.rotation_pending) {
      void mutate(async(signal,generation)=>{
        const {data}=await request<{data:ProviderCredentialOnboardingState}>(token,`/api/v1/admin/providers/connections/${encodeURIComponent(connection.id)}/onboarding`,'GET',undefined,signal);
        if(signal.aborted || generation!==authGeneration.current)return;
        if(data.active_rotation) setRotateJob(data.active_rotation);
        else {
          setEditMode(null);
          clearReplacementTarget();
          await reloadConnections(signal,true);
          setNotice('No replacement is pending for this key.');
        }
      }).catch(()=>{ /* mutate reports the error */ });
    }
  }

  function openVerifyDialog(connection: ProviderConnection, trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setRotateJob(null);
    setRotateProgressLost(false);
    setVerifyJob(null);
    setVerifyProgressLost(false);
    verifyIdemRef.current = crypto.randomUUID();
    setActiveConnectionId(connection.id);
    setEditMode('verify');
  }

  function openEditEndpointDialog(connection: ProviderConnection, trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setActiveConnectionId(connection.id);
    setEditEndpointBase(connection.api_base);
    setEditMode('endpoint');
  }

  function closeEditDialog() {
    if (busy) return;
    if (editMode === 'rotate') clearReplacementTarget();
    setEditMode(null);
    setEditKeyName('');
    setEditKeySecret('');
    setEditEndpointBase('');
    setRotateJob(null);
    setRotateProgressLost(false);
    setVerifyJob(null);
    setVerifyProgressLost(false);
    setAllowUnprovenDeactivation(false);
    setAcknowledgeLostModels(false);
    setError('');
  }

  const explainError = useCallback((reason: unknown) => {
    if (reason instanceof ProviderRequestError && reason.status === 401) {
      setError('This installation session is no longer valid. Rechecking permissions…');
      void refreshWorkspace();
      return;
    }
    if (reason instanceof ProviderRequestError && reason.status === 409) {
      setError('This record changed in another session. Refresh the list and try again.');
      return;
    }
    setError(reason instanceof Error ? reason.message : 'The request could not be completed.');
  }, [refreshWorkspace]);

  const reloadConnections = useCallback(async (signal?: AbortSignal, force = false) => {
    if (!canManage || !token) return;
    const controller = authController.current;
    const requestSignal = signal ?? controller?.signal;
    const generation = authGeneration.current;
    if (!requestSignal || requestSignal.aborted) return;
    const result = await cachedGet<{ data: ProviderConnection[] }>(token, connectionsPath, { signal: requestSignal, force });
    if (requestSignal.aborted || generation !== authGeneration.current || !currentScope.current.canManage || currentScope.current.token !== token) return;
    const visible = fixedConnectionId ? result.data.filter(connection => connection.id === fixedConnectionId) : result.data;
    setConnections(visible);
    setActiveConnectionId(current => visible.some(connection => connection.id === current) ? current : visible[0]?.id ?? '');
  }, [canManage, token, connectionsPath, fixedConnectionId]);

  useEffect(() => {
    const generation = ++authGeneration.current;
    authController.current?.abort();
    if (!canManage || !token) {
      setLoadingConnections(false);
      setConnections([]);
      setActiveConnectionId('');
      setAddingConnection(false);
      setEditMode(null);
      setEditKeyName('');
      setEditKeySecret('');
      setEditEndpointBase('');
      busyRef.current = false;
      setBusy(false);
      return;
    }
    const controller = new AbortController();
    authController.current = controller;
    const cachedAll = peekCachedGet<{ data: ProviderConnection[] }>(token, connectionsPath)?.data ?? null;
    const cached = cachedAll && fixedConnectionId ? cachedAll.filter(connection => connection.id === fixedConnectionId) : cachedAll;
    if (cached) {
      setConnections(cached);
      setActiveConnectionId(current => cached.some(connection => connection.id === current) ? current : cached[0]?.id ?? '');
      setLoadingConnections(false);
    } else {
      setLoadingConnections(true);
    }
    setError('');
    void cachedGet<{ data: ProviderConnection[] }>(token, connectionsPath, { signal: controller.signal, force: !!requestedReplacement })
      .then(result => {
        if (controller.signal.aborted || generation !== authGeneration.current) return;
        const visible = fixedConnectionId ? result.data.filter(connection => connection.id === fixedConnectionId) : result.data;
        setConnections(visible);
        if (requestedReplacement) {
          const matches = visible.filter(c => c.identity?.short_label === requestedReplacement);
          if (matches.length === 1 && matches[0].rotation_pending && !busyRef.current) {
            openRotateKeyDialog(matches[0], null);
            return;
          }
          setNotice('No pending replacement could be matched to this link. Check the current key list.');
        }
        setActiveConnectionId(current => visible.some(connection => connection.id === current) ? current : visible[0]?.id ?? '');
      })
      .catch(reason => {
        if (controller.signal.aborted || generation !== authGeneration.current) return;
        explainError(reason);
      })
      .finally(() => {
        if (!controller.signal.aborted && generation === authGeneration.current) setLoadingConnections(false);
      });
    return () => {
      controller.abort();
      if (authController.current === controller) authController.current = null;
      authGeneration.current += 1;
      busyRef.current = false;
      setBusy(false);
    };
  }, [canManage, token, explainError, connectionsPath, fixedConnectionId, requestedReplacement]);

  useEffect(() => {
    setPresetTarget(undefined);
    if (!canManage || !token || !providerId || !resolvedBrand) return;
    const controller = new AbortController();
    void cachedGet<{data: ProviderServiceDescriptor[]}>(token, '/api/v1/admin/providers/presets', { signal: controller.signal })
      .then(({data}) => {
        if (!controller.signal.aborted) setPresetTarget(data.find(p => p.id === resolvedBrand && p.api_base));
      })
      .catch(() => { /* The explicit endpoint form remains available. */ });
    return () => controller.abort();
  }, [canManage, token, providerId, resolvedBrand]);

  const mutate = useCallback(async (action: (signal: AbortSignal, generation: number) => Promise<void>) => {
    const controller = authController.current;
    if (!canManage || !controller || controller.signal.aborted) return;
    if (busyRef.current) throw new Error('Another change is already in progress.');
    busyRef.current = true;
    setBusy(true);
    setError('');
    setNotice('');
    const generation = authGeneration.current;
    try {
      await action(controller.signal, generation);
    } catch (reason) {
      if (!controller.signal.aborted && generation === authGeneration.current) explainError(reason);
      throw reason;
    } finally {
      if (!controller.signal.aborted && generation === authGeneration.current) {
        busyRef.current = false;
        setBusy(false);
      }
    }
  }, [canManage, explainError]);

  async function createConnection(input: ProviderConnectionCreate) {
    await mutate(async (signal, generation) => {
      const {data} = await request<{data: OnboardProviderCredentialResult}>(token, '/api/v1/admin/providers/connections/onboard','POST',{
        provider_id: providerId ?? input.supplier_id, name:input.name, key_alias:input.name,
        adapter:input.adapter, api_base:input.api_base, api_key:input.api_key,
        access_scope:input.access_scope,personal_organization_id:input.personal_organization_id,
        probe_budget_authorized:false,probe_budget_currency:endpointCurrency(input.api_base) ?? probeCurrency,probe_budget_cap_nanos:0,
        auto_publish_standard_price:false,retail_publication_consent:false,idempotency_key:quickAddIdemRef.current
      },signal);
      if(signal.aborted || generation!==authGeneration.current)return;
      quickAddIdemRef.current=crypto.randomUUID();
      setAddingConnection(false);
      setQuickAddCustomMode(false);
      setQuickAddSecret('');
      setQuickAddAlias('');
      if(data.vendor)setActiveConnectionId(data.vendor.id);
      invalidateForMutation(token,'/api/v1/admin/providers','POST');
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      await reloadConnections(signal,true);
      setConnected(data);
    });
  }

  async function updateConnection(connectionId: string, input: ProviderConnectionWrite, successMessage: string) {
    await mutate(async (signal, generation) => {
      const result = await request<{ data: ProviderConnection; reauthorized_offers?: number }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(connectionId)}`,
        'PUT',
        input,
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current || currentScope.current.token !== token) return;
      setConnections(previous => previous.map(connection => connection.id === result.data.id ? { ...result.data, provider: connection.provider ?? connection.supplier, supplier: connection.supplier } : connection));
      setEditMode(null);
      setEditKeyName('');
      setEditKeySecret('');
      setEditEndpointBase('');
      setDisableTarget(null);
      setReconnectingConnection(null);
      setReconnectApiKey('');
      invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      setNotice(successMessage);
      void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own catalog/session error state. */ });
    });
  }

  const impactTarget = disableTarget ?? (editMode === 'rotate' ? activeConnection : null);
  const impactId = impactTarget?.id;
  const impactRevision = impactTarget?.revision;
  const currentImpact = pauseImpact?.vendor_id === impactId && pauseImpact?.vendor_revision === impactRevision ? pauseImpact : null;
  useEffect(() => {
    if (!impactId || !token) {
      setPauseImpact(null);
      setPauseImpactLoading(false);
      return;
    }
    const controller = new AbortController();
    setPauseImpact(null);
    setPauseImpactLoading(true);
    void request<{ data: ProviderCredentialPauseImpact }>(
      token,
      `/api/v1/admin/providers/connections/${encodeURIComponent(impactId)}/impact`,
      'GET',
      undefined,
      controller.signal,
    )
      .then(res => {
        if (controller.signal.aborted || !res?.data) return;
        setPauseImpact(res.data);
      })
      .catch(() => {
        // An enabled sibling alone does not prove coverage for a particular model.
      })
      .finally(() => {
        if (!controller.signal.aborted) setPauseImpactLoading(false);
      });
    return () => controller.abort();
  }, [impactId, impactRevision, token]);

  const onboardingRequestRef = useRef<AbortController | null>(null);
  const loadOnboardingStates = useCallback((force = false) => {
    onboardingRequestRef.current?.abort();
    if (!canManage || !token || connections.length === 0) {
      setOnboardingById({});
      return;
    }
    const credentialed = connections.filter(c => c.has_credential);
    if (!force && credentialed.length > 0) {
      const seeded: Record<string, ProviderCredentialOnboardingState> = {};
      for (const conn of credentialed) {
        const path = `/api/v1/admin/providers/connections/${encodeURIComponent(conn.id)}/onboarding`;
        const hit = peekCachedGet<{ data: ProviderCredentialOnboardingState }>(token, path);
        if (hit?.data) seeded[conn.id] = hit.data;
      }
      if (Object.keys(seeded).length > 0) {
        setOnboardingById(prev => ({ ...seeded, ...prev }));
      }
    }
    const controller = new AbortController();
    onboardingRequestRef.current = controller;
    void Promise.all(
      credentialed
        .map(async conn => {
          try {
            const path = `/api/v1/admin/providers/connections/${encodeURIComponent(conn.id)}/onboarding`;
            const res = await cachedGet<{ data: ProviderCredentialOnboardingState }>(
              token,
              path,
              { signal: controller.signal, force },
            );
            // A new key can reset verification even for a source the administrator turned off.
            if (res.data.models.some(m => !m.callable_ready && !m.operator_disabled && m.pricing_status.startsWith('verified_'))) {
              const configured = await cachedGet<{ data: ProviderModel[] }>(
                token,
                `/api/v1/admin/providers/connections/${encodeURIComponent(conn.id)}/models`,
                { signal: controller.signal, force },
              ).catch(() => null);
              const off = new Set(configured?.data.filter(m => m.vendor_id === conn.id && m.configured_enabled === false && m.has_text_offer).map(m => m.alias));
              if (off.size) return [conn.id, {
                ...res.data,
                models: res.data.models.map(m => off.has(m.model_alias) && !m.callable_ready ? {...m, operator_disabled: true} : m),
              }] as const;
            }
            return [conn.id, res.data] as const;
          } catch {
            return null;
          }
        }),
    ).then(entries => {
      if (controller.signal.aborted) return;
      const next: Record<string, ProviderCredentialOnboardingState> = {};
      for (const entry of entries) {
        if (entry) next[entry[0]] = entry[1];
      }
      setOnboardingById(next);
    });
  }, [canManage, token, connections]);

  useEffect(() => {
    loadOnboardingStates(false);
    const onModelsUpdated = () => loadOnboardingStates(true);
    window.addEventListener('niu:provider-models-updated', onModelsUpdated);
    return () => {
      window.removeEventListener('niu:provider-models-updated', onModelsUpdated);
      onboardingRequestRef.current?.abort();
    };
  }, [loadOnboardingStates]);

  const finishJobRefresh = useCallback(async () => {
    invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
    window.dispatchEvent(new Event('niu:provider-profile-updated'));
    window.dispatchEvent(new Event('niu:provider-connections-updated'));
    await reloadConnections(undefined, true);
    void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
  }, [token, reloadConnections, refreshWorkspace]);

  useJobPoller(
    token,
    Boolean(resumeTarget && resumeJob && ['queued', 'running'].includes(resumeJob.status)),
    resumeTarget?.id,
    resumeJob?.id,
    (data, id) => data.recent_jobs.find(j => j.id === id) ?? data.latest_job,
    (found, data) => {
      if (resumeTarget) setOnboardingById(prev => ({ ...prev, [resumeTarget.id]: data }));
      setResumeJob(found);
    },
    setResumeProgressLost,
    found => {
      void finishJobRefresh();
      if (found.status === 'succeeded' && found.ready_count > 0) {
        setNotice(
          uiT(
            'API key re-verified and resumed. No live traffic requests have arrived since recovery yet.',
            '密钥已重新验证并恢复服务；恢复后尚未收到新的实际请求。',
          ),
        );
      }
    },
  );

  useJobPoller(
    token,
    Boolean(editMode === 'rotate' && activeConnection && rotateJob && ['queued', 'running'].includes(rotateJob.status)),
    activeConnection?.id,
    rotateJob?.id,
    (data, id) => data.recent_jobs.find(j => j.id === id) ?? data.active_rotation,
    found => setRotateJob(found),
    setRotateProgressLost,
    found => {
      if (found.status === 'succeeded') {
        void finishJobRefresh();
        setNotice(uiT('Replacement API key verified and switched into service.', '新密钥已验证并切换生效。'));
      }
    },
  );

  useJobPoller(
    token,
    Boolean(editMode === 'verify' && activeConnection && verifyJob && ['queued', 'running'].includes(verifyJob.status)),
    activeConnection?.id,
    verifyJob?.id,
    (data, id) => data.recent_jobs.find(j => j.id === id) ?? data.latest_job,
    found => setVerifyJob(found),
    setVerifyProgressLost,
    () => { void finishJobRefresh(); },
  );

  async function startCredentialVerification(connection: ProviderConnection, publishAtCost: boolean) {
    await mutate(async (signal, generation) => {
      const res = await request<{ data: VendorOnboardingJob }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(connection.id)}/verify`,
        'POST',
        {
          expected_revision: connection.revision,
          probe_budget_authorized: true,
          probe_budget_currency: probeCurrency,
          probe_budget_cap_nanos: capNanos,
          auto_publish_standard_price: publishAtCost,
          retail_publication_consent: publishAtCost,
          idempotency_key: verifyIdemRef.current,
        },
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current) return;
      verifyIdemRef.current = crypto.randomUUID();
      setVerifyJob(res.data);
      if (!['queued', 'running'].includes(res.data.status)) {
        invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
        window.dispatchEvent(new Event('niu:provider-profile-updated'));
        window.dispatchEvent(new Event('niu:provider-connections-updated'));
        await reloadConnections(signal, true);
        void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
      }
    }).catch(() => { /* mutate handler records and displays error */ });
  }

  async function renameConnectionAlias(connection: ProviderConnection, nextAlias: string) {
    await mutate(async (signal, generation) => {
      const result = await request<{ data: { vendor_id: string; key_alias: string | null } }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(connection.id)}`,
        'PATCH',
        { key_alias: nextAlias },
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current || currentScope.current.token !== token) return;
      const savedName = result.data?.key_alias || nextAlias;
      setConnections(previous =>
        previous.map(item =>
          item.id === connection.id
            ? {
                ...item,
                name: savedName,
                identity: item.identity ? { ...item.identity, key_alias: savedName } : item.identity,
              }
            : item,
        ),
      );
      setEditMode(null);
      setEditKeyName('');
      invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      setNotice(uiT('Display name updated.', '显示名称已更新。'));
    }).catch(() => { /* mutate handler records and displays error */ });
  }

  async function startCandidateRotation(connection: ProviderConnection, candidateSecret: string) {
    await mutate(async (signal, generation) => {
      const res = await request<{ data: VendorOnboardingJob }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(connection.id)}/rotate`,
        'POST',
        {
          api_key: candidateSecret,
          expected_revision: connection.revision,
          probe_budget_authorized: true,
          probe_budget_currency: probeCurrency,
          probe_budget_cap_nanos: capNanos,
          idempotency_key: rotateIdemRef.current,
        },
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current) return;
      rotateIdemRef.current = crypto.randomUUID();
      setEditKeySecret('');
      setRotateJob(res.data);
      invalidateForMutation(token, '/api/v1/admin/providers','POST');
      void reloadConnections(signal,true).catch(explainError);
      setEditMode('rotate');
      if (res.data.status === 'succeeded') {
        setEditMode(null);
        setRotateJob(null);
        invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
        window.dispatchEvent(new Event('niu:provider-profile-updated'));
        window.dispatchEvent(new Event('niu:provider-connections-updated'));
        await reloadConnections(signal, true);
        setNotice('Replacement API key verified and switched into service.');
        void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
      }
    }).catch(() => { /* mutate handler records and displays error */ });
  }

  async function confirmCandidateRotation() {
    if (!activeConnection || !rotateJob) return;
    const lostModels = Array.isArray(rotateJob.coverage_diff?.lost_models)
      ? (rotateJob.coverage_diff.lost_models as string[])
      : [];
    await mutate(async (signal, generation) => {
      await request(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(activeConnection.id)}/rotate/${encodeURIComponent(rotateJob.id)}/confirm`,
        'POST',
        {
          approved_lost_models: lostModels,
          allow_unproven_account_deactivation: allowUnprovenDeactivation,
        },
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current) return;
      setEditMode(null);
      setRotateJob(null);
      setAllowUnprovenDeactivation(false);
      invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      await reloadConnections(signal, true);
      clearReplacementTarget();
      setNotice(allowUnprovenDeactivation
        ? uiT('Key replaced. Review the paused prices before re-enabling the affected models.', '密钥已替换。请核对已停用的报价，再启用受影响的模型。')
        : uiT('Replacement API key confirmed and switched into service.', '已确认并切换至新密钥。'));
      void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
    }).catch(() => { /* mutate handler records and displays error */ });
  }

  async function cancelCandidateRotation() {
    if (!activeConnection || !rotateJob) return;
    await mutate(async (signal, generation) => {
      await request(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(activeConnection.id)}/rotate/${encodeURIComponent(rotateJob.id)}/cancel`,
        'POST',
        {},
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current) return;
      setEditMode(null);
      setRotateJob(null);
      invalidateForMutation(token,'/api/v1/admin/providers','POST');
      await reloadConnections(signal,true);
      clearReplacementTarget();
      setNotice('Replacement cancelled. Current active key remains in service.');
    }).catch(() => { /* mutate handler records and displays error */ });
  }

  async function submitEditEndpoint(event: FormEvent) {
    event.preventDefault();
    if (!activeConnection || !editEndpointBase.trim()) return;
    await updateConnection(
      activeConnection.id,
      {
        name: activeConnection.name,
        api_base: editEndpointBase.trim(),
        enabled: activeConnection.enabled,
        expected_revision: activeConnection.revision,
      },
      uiT('Endpoint updated.', '接口地址已更新。'),
    ).catch(() => { /* mutate handler records and displays the error. */ });
  }

  async function submitQuickAddKey(event: FormEvent) {
    event.preventDefault();
    const secret = quickAddSecret.trim();
    if (!secret || !providerId || !quickMode || !keyTarget?.api_base) return;
    await mutate(async (signal, generation) => {
      const res = await request<{ data: OnboardProviderCredentialResult }>(
        token,
        '/api/v1/admin/providers/connections/onboard',
        'POST',
        {
          provider_id: providerId,
          preset_id: keyTarget.preset ?? null,
          adapter: keyTarget.adapter,
          api_base: keyTarget.api_base,
          api_key: secret,
          key_alias: quickAddAlias.trim() || null,
          probe_budget_authorized: verifyNewKey && !reviewFirst,
          probe_budget_currency: probeCurrency,
          probe_budget_cap_nanos: verifyNewKey && !reviewFirst ? capNanos : 0,
          auto_publish_standard_price: false,
          retail_publication_consent: false,
          idempotency_key: quickAddIdemRef.current,
        },
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current) return;
      quickAddIdemRef.current = crypto.randomUUID();
      setAddingConnection(false);
      setQuickAddSecret('');
      setQuickAddAlias('');
      setQuickAddCustomMode(false);
      invalidateForMutation(token, '/api/v1/admin/providers', 'POST');
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      await reloadConnections(signal, true);
      if (signal.aborted || generation !== authGeneration.current) return;
      setConnected(res.data);
      setNotice(
        res.data.deduplicated
          ? uiT('This API key is already saved. Located existing record without changing its status.', '同一把密钥已存在，已定位到原记录（未改变原状态）。')
          : uiT('New API key saved. Existing keys keep their current status.', '新密钥已保存，原密钥保持原状态。'),
      );
      void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
    }).catch(() => { /* mutate handler records and displays error */ });
  }

  async function submitRenameKey(event: FormEvent) {
    event.preventDefault();
    if (!activeConnection || !editKeyName.trim()) return;
    await renameConnectionAlias(activeConnection, editKeyName.trim());
  }

  async function enableDirect(connection: ProviderConnection, authorizeRetailPublish = resumeAutoPublishRetail) {
    await mutate(async (signal, generation) => {
      const result = await request<{
        data: {
          status?: string;
          id?: string;
          enabled?: boolean;
          revision?: number;
          vendor?: ProviderConnection;
          job?: VendorOnboardingJob;
        };
      }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(connection.id)}/resume`,
        'POST',
        {
          expected_revision: connection.revision,
          probe_budget_currency: probeCurrency,
          probe_budget_cap_nanos: capNanos,
          auto_publish_standard_price: authorizeRetailPublish,
          retail_publication_consent: authorizeRetailPublish,
          idempotency_key: resumeIdemRef.current,
        },
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current) return;
      resumeIdemRef.current = crypto.randomUUID();
      if (result.data?.job) {
        // Real durable re-verification accepted (202): keep dialog open and poll until verified or failed!
        setResumeJob(result.data.job);
        return;
      }
      setResumeTarget(null);
      setResumeJob(null);
      invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      await reloadConnections(signal, true);
      void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
    }).catch(() => { /* mutate handler records and displays error */ });
  }

  async function confirmDisable(connection: ProviderConnection) {
    await mutate(async (signal, generation) => {
      const result = await request<{ data: ProviderConnection }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(connection.id)}/pause`,
        'POST',
        { expected_revision: connection.revision },
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current) return;
      setConnections(previous => previous.map(item => item.id === result.data.id ? { ...result.data, provider: item.provider ?? item.supplier, supplier: item.supplier, identity: item.identity ? { ...item.identity, paused_at: new Date().toISOString(), active_vendor_revision: result.data.revision } : item.identity } : item));
      setDisableTarget(null);
      invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      setNotice('API key disabled.');
      void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
    }).catch(() => { /* mutate handler records and displays error */ });
  }

  async function submitReconnect(event: FormEvent) {
    event.preventDefault();
    if (!reconnectingConnection || !reconnectApiKey.trim()) return;
    await updateConnection(
      reconnectingConnection.id,
      {
        name: reconnectingConnection.name,
        api_base: reconnectingConnection.api_base,
        enabled: true,
        api_key: reconnectApiKey.trim(),
        expected_revision: reconnectingConnection.revision,
      },
      'API key saved and enabled.',
    ).catch(() => { /* mutate handler records and displays the error. */ });
  }

  async function retireConnection() {
    if (!disconnectTarget) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await request(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(disconnectTarget.id)}/retire`,
        'POST',
        {},
      );
      setDisconnectTarget(null);
      invalidateForMutation(token, '/api/v1/admin/providers/connections', 'POST');
      invalidateForMutation(token, '/api/v1/admin/providers', 'POST');
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      await reloadConnections(undefined, true);
      setNotice('API key disconnected and credential erased.');
      void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own catalog/session error state. */ });
    } catch (reason) {
      if (writeMayHaveCommitted(reason)) {
        setError('Disconnecting could not be confirmed. Refresh the key list before retrying.');
      } else {
        explainError(reason);
        setError(reason instanceof Error && !(reason instanceof TypeError) ? reason.message : 'Could not disconnect this key. Retry.');
      }
    } finally {
      setBusy(false);
    }
  }

  async function refreshConnections() {
    setError('');
    const generation = authGeneration.current;
    const signal = authController.current?.signal;
    setLoadingConnections(true);
    try { await reloadConnections(undefined, true); } catch (reason) {
      if (!signal?.aborted && generation === authGeneration.current) explainError(reason);
    } finally {
      if (!signal?.aborted && generation === authGeneration.current) setLoadingConnections(false);
    }
  }

  if (!canManage) {
    return <>
      <PageHeader title={uiT("Providers")} />
      <section className="panel vendor-access-denied" role="status">
        <span className="vendor-access-mark"><ShieldAlert size={18} /></span>
        <div><h2>{uiT("Platform administrator access required")}</h2><p>{uiT("Your account does not have permission to manage Providers. Contact a platform administrator if you need access.")}</p></div>
      </section>
    </>;
  }

  const modelsHref = providerSlug || providerId ? `/admin/providers/${encodeURIComponent(providerSlug ?? providerId ?? '')}` : '';
  const remainingActiveSiblings = (target: ProviderConnection | null) =>
    target
      ? pooledConnectionsFor(target, connections).filter(
          candidate => candidate.id !== target.id && candidate.enabled && candidate.has_credential,
        ).length
      : 0;
  const disconnectRemaining = remainingActiveSiblings(disconnectTarget);
  const editEndpointUnchanged = Boolean(
    activeConnection && editEndpointBase.trim() === activeConnection.api_base,
  );

  return <section className="empty-region min-w-0 space-y-4">
    {embedded ? (
      !fixedConnectionId && canManage && connections.length > 0 ? (
        <PageHeader
          title={uiT("API keys & health", "密钥与健康")}
          action={
            <div className="flex items-center gap-1.5">
              <Button type="button" size="icon-sm" variant="ghost" aria-label={uiT("Refresh API keys", "刷新 API 密钥")} title={uiT("Refresh API keys", "刷新 API 密钥")} disabled={busy || loadingConnections} onClick={() => void refreshConnections()}>
                <IconRefresh size={16} className={loadingConnections ? 'animate-spin' : undefined} aria-hidden="true" />
              </Button>
              <Button type="button" size="sm" variant={connections.some(c => c.enabled && c.has_credential) ? 'outline' : 'default'} onClick={event => { credentialTrigger.current = event.currentTarget; setError(''); openKeyForm(); }}>
                <IconPlus size={15} aria-hidden="true" />
                <span>{providerId ? uiT("Add API key", "添加密钥") : uiT("Add provider", "添加供应商")}</span>
              </Button>
            </div>
          }
        />
      ) : null
    ) : (
      <>
        <h2 className="sr-only">{uiT("API keys", "API 密钥")}</h2>
        <PageHeader
          title={uiT("API keys", "API 密钥")}
          action={!fixedConnectionId && canManage && (
            <div className="flex items-center gap-2">
              <Button type="button" size="sm" variant="outline" disabled={busy || loadingConnections} onClick={() => void refreshConnections()}>
                <IconRefresh size={15} aria-hidden="true" />
                <span>{uiT("Refresh")}</span>
              </Button>
              <Button type="button" size="sm" onClick={event => { credentialTrigger.current = event.currentTarget; setError(''); openKeyForm(); }}>
                <IconPlus size={15} aria-hidden="true" />
                <span>{providerId ? uiT("Add API key") : uiT("Add provider")}</span>
              </Button>
            </div>
          )}
        />
        <p className="text-sm text-muted-foreground">
          {uiT(
            "Keys with the same API format and endpoint can share traffic. Each additional key must pass verification for the model before it can receive requests.",
            "接口协议和地址相同的密钥可以分担流量。新增密钥需先通过对应模型的验证，才能承接请求。",
          )}
        </p>
      </>
    )}
    {notice && <p role="status" className="text-sm text-foreground">{uiT(notice)}</p>}
    {error && !addingConnection && !editingConnection && !reconnectingConnection && !resumeTarget && !disableTarget && !disconnectTarget && (
      <Alert variant="destructive">
        <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
          <span>{uiT(error)}</span>
          <Button type="button" size="sm" variant="outline" disabled={busy || loadingConnections} onClick={() => void refreshConnections()}>{uiT("Refresh API keys", "刷新密钥")}</Button>
        </AlertDescription>
      </Alert>
    )}

    {loadingConnections ? (
      <FormSectionSkeleton fields={3} label={uiT("Loading API keys…")} />
    ) : connections.length === 0 ? (
      fixedConnectionId ? (
        <Alert variant="destructive"><AlertDescription>{uiT("This connection is unavailable. Return to incidents and refresh before taking action.")}</AlertDescription></Alert>
      ) : (
        <Empty className="min-h-48">
          <EmptyHeader>
            <EmptyMedia variant="icon"><Router size={18} aria-hidden="true" /></EmptyMedia>
            <EmptyTitle>{uiT("API key not configured", "API 密钥未配置")}</EmptyTitle>
            <EmptyDescription>{uiT("Saving the key starts model discovery.", "保存密钥后会尝试获取模型列表。")}</EmptyDescription>
          </EmptyHeader>
          <EmptyContent>
            <Button type="button" onClick={event => { credentialTrigger.current = event.currentTarget; openKeyForm(); }}>{uiT("Configure API key", "配置 API 密钥")}</Button>
          </EmptyContent>
        </Empty>
      )
    ) : (() => {
      const sharedEndpoint = connections.length > 1 && connections.every(c => c.adapter === connections[0].adapter && c.api_base === connections[0].api_base)
        ? connections[0]
        : null;
      const sharedActivePoolCount = sharedEndpoint
        ? connections.filter(c => c.enabled && c.has_credential).length
        : 0;
      return (
      <>
        {(connections.length > 3 || keyFilter.trim().length > 0) && (
          <div className="flex flex-wrap items-center justify-between gap-2">
            <Input
              type="search"
              value={keyFilter}
              onChange={event => setKeyFilter(event.target.value)}
              placeholder={uiT("Search name, label, or last 4", "搜索名称、编号或尾号")}
              aria-label={uiT("Filter Provider API keys", "筛选供应商 API 密钥")}
              className="w-full sm:w-72"
            />
          </div>
        )}
        {sharedEndpoint && (
          <p className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-muted-foreground">
            <span>{uiT(providerAdapterApiLabels[sharedEndpoint.adapter])}</span>
            <span aria-hidden="true">·</span>
            <span className="font-mono break-all">{sharedEndpoint.api_base}</span>
            {sharedActivePoolCount > 1 && (
              <>
                <span aria-hidden="true">·</span>
                <span>{uiT(`${sharedActivePoolCount} keys share traffic`, `${sharedActivePoolCount} 把密钥按模型分流`)}</span>
              </>
            )}
          </p>
        )}
        <ul className="divide-y divide-border/70 border-y border-border/70" aria-label={uiT("Provider API keys", "供应商 API 密钥")}>
        {connections
          .filter(connection => {
            const q = keyFilter.trim().toLowerCase();
            if (!q) return true;
            const id = connection.identity;
            return (
              connection.name.toLowerCase().includes(q) ||
              Boolean(id?.short_label?.toLowerCase().includes(q)) ||
              Boolean(id?.key_last4?.toLowerCase().includes(q)) ||
              Boolean(id?.key_alias?.toLowerCase().includes(q))
            );
          })
          .map(connection => {
          const needsKey = !connection.has_credential;
          const legacyAdapter = Boolean(needsKey && resolvedBrand && resolvedBrand !== 'openrouter' && connection.adapter === 'openrouter');
          const isReady = connection.enabled && connection.has_credential;
          const badge = formatCredentialBadge(connection.identity);
          const onboarding = onboardingById[connection.id] ?? null;
          const latestJob = onboarding?.latest_job ?? null;
          const readinessRows = onboarding?.models ?? [];
          const callableModels = readinessRows.filter(r => r.callable_ready);
          const isolatedModels = readinessRows.filter(r => !r.callable_ready && Boolean(r.health_isolated));
          const disabledModels = readinessRows.filter(r => !r.callable_ready && !r.health_isolated && r.operator_disabled);
          const rotation = onboarding?.recent_jobs.find(j => j.job_kind === 'rotate_candidate' && j.status === 'succeeded');
          const pausedAliases = rotation?.coverage_diff?.unproven_account_deactivated_offers;
          const pausedByRotation = connection.enabled && connection.identity?.short_label &&
            Array.isArray(pausedAliases) && rotation?.candidate_revision === connection.revision
              ? disabledModels.filter(m => pausedAliases.includes(m.model_alias)) : [];
          const otherDisabled = disabledModels.length - pausedByRotation.length;
          const pendingModels = readinessRows.filter(r => !r.callable_ready && !r.health_isolated && !r.operator_disabled);
          const effectiveCallableCount =
            readinessRows.length > 0
              ? callableModels.length
              : (onboarding?.active_offers_count ?? connection.healthy_served_models_count ?? 0);
          const effectiveIsolatedCount =
            isolatedModels.length > 0
              ? isolatedModels.length
              : Math.max(onboarding?.isolated_offers_count ?? 0, connection.unhealthy_model_count ?? 0);
          const isCoolingDown = Boolean(connection.cooling_down);
          const isCooldownAwaitingVerification = Boolean(connection.cooldown_awaiting_verification);
          const isUpstreamIsolated =
            isReady && effectiveCallableCount === 0 && (isCoolingDown || effectiveIsolatedCount > 0);
          const quotedCount = pendingModels.filter(m => ['verified_official', 'verified_contract', 'verified_free'].includes(m.pricing_status)).length;
          const isWaitingPricing =
            isReady &&
            !isUpstreamIsolated &&
            effectiveCallableCount === 0 && !quotedCount && (latestJob?.status === 'waiting_pricing' ||
              pendingModels.some(r => r.pricing_status === 'missing_agreement' || r.pricing_status === 'awaiting_official_reference'));
          const isAwaitingRetail =
            isReady &&
            !isUpstreamIsolated &&
            effectiveCallableCount === 0 &&
            ((Boolean(latestJob && isRetailPendingJob(latestJob)) && disabledModels.length === 0 && effectiveIsolatedCount === 0) ||
              pendingModels.some(r => r.probe_status === 'verified' && !r.callable_ready));
          const isVerifyingNow =
            !needsKey && Boolean(latestJob && ['queued', 'running'].includes(latestJob.status));
          const statusBadgeLabel = needsKey
            ? uiT('API key not configured', 'API 密钥未配置')
            : !connection.enabled
              ? isVerifyingNow
                ? uiT('Re-verifying…', '正在重新验证…')
                : uiT('Paused', '已停用')
              : isVerifyingNow
                ? uiT('Verifying…', '正在核验…')
                : isUpstreamIsolated
                  ? isCoolingDown && isCooldownAwaitingVerification
                    ? uiT('Awaiting verification', '待验证恢复')
                    : isCoolingDown
                      ? uiT('Cooling down', '上游冷却中')
                      : uiT('Upstream isolated', '上游受阻')
                  : pausedByRotation.length > 0 && !effectiveCallableCount
                    ? uiT('Review costs after replacement', '换钥后待核价')
                  : isWaitingPricing
                    ? uiT('Awaiting procurement terms', '待补充采购约定')
                    : isAwaitingRetail
                      ? uiT('Awaiting retail price', '待发布标准售价')
                      : quotedCount > 0 && !effectiveCallableCount
                        ? uiT('Review prices and verify', '待核价与验证')
                      : effectiveCallableCount > 0
                        ? uiF('{0} callable', [effectiveCallableCount])
                        : disabledModels.length > 0
                          ? uiF('{0} callable', [0])
                          : uiT('Enabled', '已启用');
          const statusBadgeVariant = isReady && !isUpstreamIsolated && !isWaitingPricing && !isAwaitingRetail && !(effectiveCallableCount === 0 && disabledModels.length > 0)
            ? 'secondary'
            : 'outline';
          const statusBadgeClass = isUpstreamIsolated
            ? 'border-amber-500/45 text-amber-700 dark:text-amber-400'
            : undefined;
          const activePoolCount = pooledConnectionsFor(connection, connections).filter(
            candidate => candidate.enabled && candidate.has_credential,
          ).length;
          const identityLine = [
            connections.length > 1 && badge.shortLabel && !connection.name.endsWith(badge.shortLabel) ? badge.shortLabel : '',
            badge.maskedLast4 ?? '',
            badge.disambiguator ?? '',
          ].filter(Boolean).join(' · ');
          const needsVerifyBtn = !legacyAdapter && !needsKey && connection.enabled && connection.identity?.last_verification_status === 'discovered_unverified';
          const scopedModelsHref = modelsHref && connection.identity?.short_label
            ? `${modelsHref}?scope=1&key=${encodeURIComponent(connection.identity.short_label)}`
            : modelsHref;
          const keyModelsHref = !embedded && modelsHref ? modelsHref : scopedModelsHref;
          const openKeyPrimary = (targetEl: HTMLButtonElement | null) => {
            if (busy) return;
            if (needsKey) {
              credentialTrigger.current = targetEl;
              setError('');
              if (legacyAdapter) { openKeyForm(); return; }
              setReconnectApiKey('');
              setReconnectingConnection(connection);
              return;
            }
            if (!connection.enabled) {
              credentialTrigger.current = targetEl;
              setError('');
              setResumeProgressLost(false);
              resumeIdemRef.current = crypto.randomUUID();
              setResumeTarget(connection);
              return;
            }
            if (connection.rotation_pending) {
              openRotateKeyDialog(connection, targetEl);
              return;
            }
            if (needsVerifyBtn) {
              openVerifyDialog(connection, targetEl);
              return;
            }
            if (keyModelsHref) void navigate(keyModelsHref);
          };
          const keyRowInteractive = needsKey || !connection.enabled || connection.rotation_pending || needsVerifyBtn || Boolean(keyModelsHref);
          return (
            <li
              key={connection.id}
              className={`space-y-3 rounded-md px-2 -mx-2 py-4 transition-colors${keyRowInteractive ? ' cursor-pointer hover:bg-muted/40' : ''}`}
              onClick={
                keyRowInteractive
                  ? event => {
                      if (shouldIgnoreRowNavigation(event)) return;
                      openKeyPrimary(event.currentTarget.querySelector('button'));
                    }
                  : undefined
              }
            >
              <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-3">
                <div className="flex min-w-0 flex-1 items-start gap-3">
                  <span className="mt-0.5 flex size-9 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground" aria-hidden="true">
                    <IconKey size={16} />
                  </span>
                  <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <h2 className="text-sm font-semibold text-foreground break-words">{connection.name}</h2>
                      <Badge variant={statusBadgeVariant} className={statusBadgeClass}>
                        {statusBadgeLabel}
                      </Badge>
                      {isReady && !isUpstreamIsolated && !effectiveIsolatedCount && isCoolingDown && (
                        <Badge variant="outline" className="border-amber-500/45 text-amber-700 dark:text-amber-400">
                          {isCooldownAwaitingVerification
                            ? uiT('Awaiting verification', '待验证恢复')
                            : uiT('Cooling down', '冷却中')}
                        </Badge>
                      )}
                    </div>
                    <p className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-xs text-muted-foreground tabular-nums">
                      {identityLine && <span className="font-mono text-foreground/80">{identityLine}</span>}
                      {!sharedEndpoint && (
                        <>
                          <span>{uiT(providerAdapterApiLabels[connection.adapter])}</span>
                          <span className="font-mono break-all">{connection.api_base}</span>
                        </>
                      )}
                    </p>
                    {((!connection.enabled && connection.identity?.paused_at) || connection.identity?.last_rotated_at || (!sharedEndpoint && isReady && activePoolCount > 1)) && (
                      <p className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-muted-foreground">
                        {connection.identity?.last_rotated_at && (
                          <span>{uiF("Last replaced {0}", [connection.identity.last_rotated_at.slice(0, 10)])}</span>
                        )}
                        {!connection.enabled && connection.identity?.paused_at && (
                          <span>{uiF("Paused {0}", [connection.identity.paused_at.slice(0, 10)])}</span>
                        )}
                        {!sharedEndpoint && isReady && activePoolCount > 1 && (
                          <span>{uiT(`${activePoolCount} keys share this endpoint`, `同地址共 ${activePoolCount} 把密钥，按模型分流`)}</span>
                        )}
                      </p>
                    )}
                  </div>
                </div>

                <div className="flex shrink-0 flex-wrap items-center gap-1.5">
                  {needsKey ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={event => {
                        credentialTrigger.current = event.currentTarget;
                        setError('');
                        if (legacyAdapter) { openKeyForm(); return; }
                        setReconnectApiKey('');
                        setReconnectingConnection(connection);
                      }}
                    >
                      <span>{legacyAdapter ? uiT("Set up connection", "预设配置") : uiT("Enter API key", "配置密钥")}</span>
                    </Button>
                  ) : !connection.enabled ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={event => {
                        credentialTrigger.current = event.currentTarget;
                        setError('');
                        setResumeProgressLost(false);
                        resumeIdemRef.current = crypto.randomUUID();
                        setResumeTarget(connection);
                      }}
                    >
                      <IconPower size={14} aria-hidden="true" />
                      <span>{uiT("Resume", "恢复")}</span>
                    </Button>
                  ) : connection.rotation_pending ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={event => openRotateKeyDialog(connection, event.currentTarget)}
                    >
                      <span>{uiT('Review replacement', '查看换钥进度')}</span>
                    </Button>
                  ) : needsVerifyBtn ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={event => openVerifyDialog(connection, event.currentTarget)}
                    >
                      <span>{uiT("Verify models", "验证模型")}</span>
                    </Button>
                  ) : !embedded && modelsHref ? (
                    <Button asChild size="sm">
                      <Link to={modelsHref}>{uiT("Models", "管理模型")}</Link>
                    </Button>
                  ) : scopedModelsHref ? (
                    <Button asChild size="sm" variant="outline">
                      <Link to={scopedModelsHref}>{uiT("Models", "模型")}</Link>
                    </Button>
                  ) : null}
                  {(!legacyAdapter || !needsKey || connection.enabled) && (
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button type="button" variant="ghost" size="icon-sm" disabled={busy}
                          aria-label={uiF("Actions for {0}", [connection.name])}
                          onClick={event => { rateLimitTriggerRef.current = event.currentTarget; credentialTrigger.current = event.currentTarget; }}
                          onFocus={event => { rateLimitTriggerRef.current = event.currentTarget; credentialTrigger.current = event.currentTarget; }}>
                          <IconDots size={16} aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        {!legacyAdapter && !needsKey && !connection.rotation_pending && (
                          <DropdownMenuItem onSelect={() => openRotateKeyDialog(connection, rateLimitTriggerRef.current)}>
                            {uiT("Replace key", "替换密钥")}
                          </DropdownMenuItem>
                        )}
                        {!legacyAdapter && !needsKey && (
                          <DropdownMenuItem onSelect={() => openRenameKeyDialog(connection, rateLimitTriggerRef.current)}>
                            {uiT("Rename", "修改名称")}
                          </DropdownMenuItem>
                        )}
                        {!legacyAdapter && !needsKey && (providerSlug || providerId) && (
                          <DropdownMenuItem asChild>
                            <Link to={`/admin/providers/${encodeURIComponent(providerSlug ?? providerId ?? '')}/models?view=text&key=${encodeURIComponent(connection.identity?.short_label ?? '')}`}>
                              {uiT("Pricing rules", "采购约定")}
                            </Link>
                          </DropdownMenuItem>
                        )}
                        {isReady && !legacyAdapter && !needsVerifyBtn && (
                          <DropdownMenuItem onSelect={() => openVerifyDialog(connection, rateLimitTriggerRef.current)}>
                            {uiT("Verify models", "验证模型")}
                          </DropdownMenuItem>
                        )}
                        {!needsKey && (
                          <DropdownMenuItem onSelect={() => setRateLimitTarget(connection)}>
                            {uiT("Limits & health", "限流与健康")}
                          </DropdownMenuItem>
                        )}
                        {!legacyAdapter && (
                          <DropdownMenuItem onSelect={() => openEditEndpointDialog(connection, rateLimitTriggerRef.current)}>
                            {uiT("Edit endpoint", "修改接口地址")}
                          </DropdownMenuItem>
                        )}
                        {(isReady || connection.has_credential) && <DropdownMenuSeparator />}
                        {isReady && (
                          <DropdownMenuItem onSelect={() => { setError(''); setDisableTarget(connection); }}>
                            {uiT("Pause", "停用")}
                          </DropdownMenuItem>
                        )}
                        {connection.has_credential && (
                          <DropdownMenuItem variant="destructive" onSelect={() => { setError(''); setDisconnectTarget(connection); }}>
                            {uiT("Remove key", "移除密钥")}
                          </DropdownMenuItem>
                        )}
                      </DropdownMenuContent>
                    </DropdownMenu>
                  )}
                </div>
              </div>

              {needsKey && (
                <p className="text-xs text-muted-foreground" role="status">
                  {legacyAdapter ? uiT("This saved connection uses another Provider’s API format. Use the Provider preset to configure a new key.", "这条历史连接使用其他供应商的 API 格式，请通过当前供应商预设配置新密钥。") : uiT("API key not configured for this connection. Enter an API key to enable it.", "此连接尚未配置密钥，填写后即可启用。")}
                </p>
              )}
              {!needsKey && ((isReady && (effectiveIsolatedCount > 0 || isUpstreamIsolated)) || pendingModels.length > 0 || (connection.enabled && otherDisabled > 0)) && (() => {
                const hasIsolated = isReady && (effectiveIsolatedCount > 0 || isUpstreamIsolated);
                const hasPending = pendingModels.length > 0 || (connection.enabled && otherDisabled > 0);
                return (
                  <div
                    className={`flex flex-wrap items-center justify-between gap-x-3 gap-y-2 rounded-lg px-3 py-2 text-xs ${
                      hasIsolated ? 'bg-amber-500/8' : 'bg-muted/45'
                    }`}
                    data-testid={hasIsolated ? `connection-isolated-notice-${connection.id}` : undefined}
                  >
                    <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5">
                      {hasIsolated && (
                        <span className="font-medium text-foreground">
                          {isCoolingDown
                            ? isCooldownAwaitingVerification
                              ? uiT('Awaiting verification', '异常隔离中，待验证恢复')
                              : uiT('Cooling down', '上游冷却中')
                            : uiT(`${effectiveIsolatedCount} isolated`, `${effectiveIsolatedCount} 个模型受上游异常影响`)}
                          {isolatedModels.length > 0 && (
                            <span className="ml-1.5 font-mono font-normal text-muted-foreground break-all">
                              {isolatedModels.slice(0, 3).map(r => r.upstream_model || r.model_alias).join(' · ')}
                              {isolatedModels.length > 3 ? ` (+${isolatedModels.length - 3})` : ''}
                            </span>
                          )}
                        </span>
                      )}
                      {hasIsolated && hasPending && <span className="text-muted-foreground" aria-hidden="true">·</span>}
                      {hasPending && (
                        <span className="text-muted-foreground">
                          {pendingModels.length > 0 && (
                            quotedCount
                              ? uiT(`${pendingModels.length} pending (${quotedCount} priced)`, `${pendingModels.length} 个待核价或验证（${quotedCount} 个有报价）`)
                              : uiT(`${pendingModels.length} pending`, `${pendingModels.length} 个待核价或验证`)
                          )}
                          {pendingModels.length > 0 && otherDisabled > 0 && ' · '}
                          {otherDisabled > 0 && uiT(`${otherDisabled} disabled`, `${otherDisabled} 个已停用`)}
                        </span>
                      )}
                    </div>
                    <div className="flex shrink-0 items-center gap-1.5">
                      {hasIsolated && (
                        <Button
                          type="button"
                          size="xs"
                          variant="outline"
                          onClick={event => {
                            rateLimitTriggerRef.current = event.currentTarget;
                            setRateLimitTarget(connection);
                          }}
                        >
                          {uiT('Inspect', '查看原因')}
                        </Button>
                      )}
                      {hasPending && (providerSlug || providerId) && (
                        <Button asChild size="xs" variant="ghost">
                          <Link
                            to={`/admin/providers/${encodeURIComponent(providerSlug ?? providerId ?? '')}/models?scope=1&key=${encodeURIComponent(connection.identity?.short_label ?? '')}`}
                          >
                            {uiT('View models', '查看模型')}
                          </Link>
                        </Button>
                      )}
                    </div>
                  </div>
                );
              })()}
              {!needsKey && pausedByRotation.length > 0 && (providerSlug || providerId) && (
                <div className="space-y-2 rounded-lg bg-primary/6 px-3.5 py-2.5 text-sm">
                  <p className="font-medium">{uiT(
                    `Review ${pausedByRotation.length} prices paused by the key change`,
                    `换钥后有 ${pausedByRotation.length} 项报价待核对`,
                  )}</p>
                  <ul className="max-h-52 divide-y overflow-y-auto">
                    {pausedByRotation.map(model => (
                      <li key={model.model_alias} className="flex flex-wrap items-center justify-between gap-2 py-2">
                        <span className="break-all text-xs">{model.upstream_model || model.model_alias}</span>
                        <Button size="sm" variant="outline" asChild>
                          <Link to={`${modelsHref}/models?scope=1&key=${encodeURIComponent(connection.identity?.short_label ?? '')}&model=${encodeURIComponent(model.model_alias)}&review=paused`}>
                            {uiT('Review price', '核对报价')}
                          </Link>
                        </Button>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </li>
          );
        })}
      </ul>
      </>
      );
    })()}

    {/* Rate limit & cooldown modal */}
    <Dialog open={Boolean(rateLimitTarget)} onOpenChange={open => { if (!open) setRateLimitTarget(null); }}>
      <DialogContent
        className="sm:max-w-xl"
        onCloseAutoFocus={event => {
          if (rateLimitTriggerRef.current?.isConnected) {
            event.preventDefault();
            rateLimitTriggerRef.current.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{uiT("Limits & health", "限流与健康")}</DialogTitle>
          <DialogDescription>
            {rateLimitTarget?.name}
          </DialogDescription>
        </DialogHeader>
        {rateLimitTarget && (
          <div className="space-y-3">
            <CredentialRequestLimit withinDialog key={`${token}:${rateLimitTarget.id}`} token={token} vendorId={rateLimitTarget.id} />
            <CredentialCooldown
              key={`${token}:${rateLimitTarget.id}:cooldown`}
              token={token}
              vendorId={rateLimitTarget.id}
              onChanged={() => void reloadConnections(undefined, true)}
            />
            <ConnectionModelHealth
              apiBase={rateLimitTarget.api_base}
              key={`${token}:${rateLimitTarget.id}:health`}
              token={token}
              vendorId={rateLimitTarget.id}
              expectedRevision={rateLimitTarget.revision}
              onChanged={() => {
                void reloadConnections(undefined, true);
                void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own catalog/session error state. */ });
              }}
            />
          </div>
        )}
        <DialogFooter>
          <Button type="button" variant="outline" onClick={() => setRateLimitTarget(null)}>{uiT("Close")}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    {/* Quick reconnect modal for disconnected keys */}
    <Dialog open={Boolean(reconnectingConnection)} onOpenChange={open => { if (!open && !busy) { setReconnectingConnection(null); setReconnectApiKey(''); } }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        <DialogHeader>
          <DialogTitle>{uiT("Enter API key & enable", "填写 API 密钥并启用")}</DialogTitle>
          <DialogDescription>
            {reconnectingConnection?.name} · {uiT("Sends key to", "密钥发送至")} <span className="font-mono break-all">{reconnectingConnection?.api_base}</span>
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={event => void submitReconnect(event)} className="space-y-4">
          <div className="grid gap-2">
            <Label htmlFor="reconnect-api-key">{uiT("Provider API key")}</Label>
            <Input
              id="reconnect-api-key"
              type="password"
              autoComplete="new-password"
              required
              autoFocus
              disabled={busy}
              value={reconnectApiKey}
              onChange={event => setReconnectApiKey(event.target.value)}
              placeholder={uiT("Paste a provider key")}
            />
            <QwenTokenPlanKeyHint apiKey={reconnectApiKey} apiBase={reconnectingConnection?.api_base} integrationOrPresetId={resolvedBrand} />
          </div>
          {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
          <DialogFooter>
            <Button type="button" variant="outline" disabled={busy} onClick={() => { setReconnectingConnection(null); setReconnectApiKey(''); }}>{uiT("Cancel")}</Button>
            <Button type="submit" disabled={busy || !reconnectApiKey.trim()}>{busy ? uiT("Saving…") : uiT("Save & enable", "保存并启用")}</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>

    {/* Standalone Rename key dialog (display name only; never touches secret) */}
    <Dialog open={editMode === 'rename' && Boolean(activeConnection)} onOpenChange={open => { if (!open) closeEditDialog(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        {activeConnection && (
          <>
            <DialogHeader>
              <DialogTitle>{uiT("Rename API key", "修改名称")}</DialogTitle>
              <DialogDescription>
                {uiT("Only updates the display name. Model call names and stored secrets remain unchanged.", "仅改变显示名称，调用名称与已保存密钥不变。")}
              </DialogDescription>
            </DialogHeader>
            <form onSubmit={event => void submitRenameKey(event)} className="space-y-4">
              <div className="grid gap-2">
                <Label htmlFor="rename-key-display-name">{uiT("Display name", "显示名称")}</Label>
                <Input
                  id="rename-key-display-name"
                  required
                  maxLength={100}
                  autoFocus
                  autoComplete="off"
                  disabled={busy}
                  value={editKeyName}
                  onChange={event => setEditKeyName(event.target.value)}
                />
              </div>
              {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
              <DialogFooter>
                <Button type="button" variant="outline" disabled={busy} onClick={closeEditDialog}>{uiT("Cancel")}</Button>
                <Button type="submit" disabled={busy || !editKeyName.trim() || editKeyName.trim() === activeConnection.name}>
                  {busy ? uiT("Saving…") : uiT("Save name", "保存名称")}
                </Button>
              </DialogFooter>
            </form>
          </>
        )}
      </DialogContent>
    </Dialog>

    {/* Dedicated Edit endpoint modal (separated from key editing) */}
    <Dialog open={editMode === 'endpoint' && Boolean(activeConnection)} onOpenChange={open => { if (!open) closeEditDialog(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        {activeConnection && (
          <>
            <DialogHeader>
              <DialogTitle>{uiT("Edit endpoint", "修改接口地址")}</DialogTitle>
              <DialogDescription>
                {activeConnection.name} · {uiT(providerAdapterApiLabels[activeConnection.adapter])}
              </DialogDescription>
            </DialogHeader>
            <form onSubmit={event => void submitEditEndpoint(event)} className="space-y-4">
              <div className="space-y-2">
                <Label htmlFor="edit-endpoint-base">{uiT("API base URL")}</Label>
                <Input
                  id="edit-endpoint-base"
                  type="url"
                  inputMode="url"
                  autoFocus
                  maxLength={2048}
                  autoComplete="url"
                  required
                  value={editEndpointBase}
                  onChange={event => setEditEndpointBase(event.target.value)}
                  placeholder={activeConnection.adapter === 'ark' ? 'https://ark.cn-beijing.volces.com/api/v3' : defaultApiBase(activeConnection.adapter)}
                  disabled={busy}
                />
                <p className="text-xs text-muted-foreground">
                  {uiT(
                    "Changing this URL pauses active pricing until you verify the key again.",
                    "修改接口地址会暂停当前定价，保存后需重新验证。",
                  )}
                </p>
              </div>
              {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
              <DialogFooter>
                <Button type="button" variant="outline" disabled={busy} onClick={closeEditDialog}>{uiT("Cancel")}</Button>
                <Button type="submit" disabled={busy || !editEndpointBase.trim() || editEndpointUnchanged}>
                  {busy ? uiT("Saving…") : uiT("Save changes")}
                </Button>
              </DialogFooter>
            </form>
          </>
        )}
      </DialogContent>
    </Dialog>

    {/* Add API key / provider modal */}
    {connected && <ProviderConnectDialog initialResult={connected} onClose={()=>setConnected(undefined)} onSaved={()=>{void reloadConnections(undefined,true);window.dispatchEvent(new Event('niu:provider-connections-updated'));}}/>}
    <Dialog open={addingConnection} onOpenChange={open => {
      if (!open && !busy) {
        setAddingConnection(false);
        setQuickAddSecret('');
        setQuickAddAlias('');
        setQuickAddCustomMode(false);
      }
    }}>
      <DialogContent className={quickMode ? "sm:max-w-md" : "sm:max-w-2xl"} onCloseAutoFocus={restoreCredentialFocus}>
        <DialogHeader>
          <DialogTitle>{providerId ? uiT("Add API key", "添加密钥") : uiT("Add provider")}</DialogTitle>
          <DialogDescription>
            {quickMode
              ? reviewFirst ? reviewNotice : uiT("Free catalog and price lookup.", "保存后免费查目录和报价。")
              : uiT('Free catalog and price lookup after saving.', '保存后免费查目录和报价。')}
          </DialogDescription>
        </DialogHeader>
        {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
        {addingConnection ? (
          quickMode && keyTarget ? (
            <form onSubmit={event => void submitQuickAddKey(event)} className="space-y-4">
              <div className="grid gap-2">
                <Label htmlFor="quick-add-provider-key">{uiT("API key", "API 密钥")}</Label>
                <Input
                  id="quick-add-provider-key"
                  type="password"
                  required
                  autoFocus
                  autoComplete="new-password"
                  spellCheck={false}
                  disabled={busy}
                  value={quickAddSecret}
                  onChange={event => { setQuickAddSecret(event.target.value); setVerifyNewKey(false); }}
                  placeholder={uiT("Paste a provider key")}
                />
                <QwenTokenPlanKeyHint apiKey={quickAddSecret} apiBase={keyTarget.api_base} integrationOrPresetId={resolvedBrand} />
                <p className="break-all text-xs text-muted-foreground">{keyTarget.api_base}</p>
              </div>
              <div className="grid gap-2">
                <Label htmlFor="quick-add-provider-alias">{uiT("Display label (optional)", "显示名称（选填）")}</Label>
                <Input
                  id="quick-add-provider-alias"
                  maxLength={100}
                  autoComplete="off"
                  disabled={busy}
                  value={quickAddAlias}
                  onChange={event => setQuickAddAlias(event.target.value)}
                  placeholder={uiT("Auto-labeled if left blank", "留空自动生成短标签")}
                />
              </div>
              <details className="text-sm">
                <summary className="cursor-pointer select-none text-xs text-muted-foreground hover:text-foreground">
                  {uiT("Advanced options", "高级选项")}
                </summary>
                <div className="mt-3 space-y-3 border-t border-border/60 pt-3">
                  {!reviewFirst && (
                    <Label className="flex cursor-pointer items-center gap-2 text-xs font-normal">
                      <Checkbox checked={verifyNewKey} disabled={busy} onCheckedChange={v => setVerifyNewKey(v === true)} />
                      {uiT(`Auto-verify eligible models (up to ${capLabel})`, `自动试通已核价模型（上限 ${capLabel}）`)}
                    </Label>
                  )}
                  {verifyNewKey && connectionBudget(busy, true)}
                  <Button type="button" variant="ghost" size="sm" className="h-auto px-0 text-xs" disabled={busy} onClick={() => { setQuickAddSecret(''); setQuickAddCustomMode(true); }}>
                    {uiT("Use custom endpoint", "自定义接口地址")}
                  </Button>
                </div>
              </details>
              <DialogFooter>
                <Button type="button" variant="outline" disabled={busy} onClick={() => setAddingConnection(false)}>{uiT("Cancel")}</Button>
                <Button type="submit" disabled={busy || !quickAddSecret.trim()}>
                  {busy ? uiT("Saving…") : !verifyNewKey || reviewFirst ? uiT("Save and check prices","保存并查价") : uiT("Add and verify","添加并验证")}
                </Button>
              </DialogFooter>
            </form>
          ) : (
            <ProviderEditor
              key="new-vendor"
              explicitEndpoint
              token={token}
              initialProviderId={providerId}
              providerSlug={providerSlug}
              connection={null}
              existingConnections={connections}
              operatingMode={session.operating_mode}
              organizationId={organizationId}
              disabled={busy}
              onCreate={createConnection}
              onSave={async () => { /* Create mode does not call onSave. */ }}
            />
          )
        ) : null}
      </DialogContent>
    </Dialog>

    {/* Resume / Re-verify confirmation modal with durable live verification polling */}
    <Dialog open={Boolean(resumeTarget)} onOpenChange={open => { if (!open && !busy) { setResumeTarget(null); setResumeJob(null); setResumeAutoPublishRetail(false); } }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        <DialogHeader>
          <DialogTitle>{uiT("Re-verify & resume", "重新验证并恢复")}</DialogTitle>
          <DialogDescription>
            {uiT(`Up to ${capLabel}. Stays paused if verification fails.`, `预算上限 ${capLabel}；未通过则保持停用。`)}
          </DialogDescription>
        </DialogHeader>
        {resumeTarget && (
          <p className="text-sm font-medium">
            {resumeTarget.identity?.short_label && !resumeTarget.name.endsWith(resumeTarget.identity.short_label) ? `${resumeTarget.identity.short_label} · ` : ''}
            {resumeTarget.name}
            {resumeTarget.identity?.key_last4 ? ` (••••${resumeTarget.identity.key_last4})` : ''}
          </p>
        )}
        {(!resumeJob || resumeJob.status === 'failed' || resumeJob.status === 'waiting_pricing') && budgetFields(busy)}
        {(!resumeJob || (resumeJob.status === 'failed' && isRetailPendingJob(resumeJob))) && (
          <div className="flex items-start gap-2.5 border-t border-border/60 pt-3 text-sm">
            <Checkbox
              id="resume-auto-publish-retail"
              checked={resumeAutoPublishRetail}
              disabled={busy}
              onCheckedChange={checked => setResumeAutoPublishRetail(checked === true)}
              className="mt-0.5"
            />
            <Label htmlFor="resume-auto-publish-retail" className="cursor-pointer text-xs font-normal leading-snug">
              {uiT(
                "Fill missing selling prices at verified cost (existing prices stay unchanged)",
                "为缺失售价的模型按核定成本发布标准售价（已有售价不变）",
              )}
            </Label>
          </div>
        )}
        {resumeJob && (
          <div className="space-y-1.5 border-t border-border/60 pt-3 text-sm" role="status">
            {['queued', 'running'].includes(resumeJob.status) && (
              <p className="text-muted-foreground">
                {resumeProgressLost
                  ? uiT("Unable to refresh progress right now. No need to resubmit.", "暂时无法读取进度，无需重复提交。")
                  : uiT("Verifying in background… key stays paused until done.", "正在后台验证，通过前保持停用。")}
              </p>
            )}
            {resumeJob.status === 'succeeded' && resumeJob.ready_count > 0 && (
              <p className="font-medium text-emerald-700 dark:text-emerald-400">
                {uiT(`Resumed · ${resumeJob.ready_count} model(s) ready.`, `已恢复 · ${resumeJob.ready_count} 个模型可用。`)}
              </p>
            )}
            {(resumeJob.status === 'failed' || resumeJob.status === 'waiting_pricing' || (resumeJob.status === 'succeeded' && resumeJob.ready_count === 0)) && (
              <p className="text-destructive" role="alert">
                {describeJobFailure(resumeJob, 'resume', uiT)}
              </p>
            )}
          </div>
        )}
        {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
        <DialogFooter className="flex-wrap gap-2">
          {!resumeJob ? (
            <>
              <Button type="button" variant="outline" disabled={busy} onClick={() => { setResumeTarget(null); setResumeJob(null); setResumeAutoPublishRetail(false); }}>{uiT("Cancel")}</Button>
              <Button type="button" disabled={busy} onClick={() => resumeTarget && void enableDirect(resumeTarget, resumeAutoPublishRetail)}>
                {busy ? uiT("Starting re-verification…", "正在启动验证…") : uiT("Re-verify & resume", "重新验证")}
              </Button>
            </>
          ) : ['queued', 'running'].includes(resumeJob.status) ? (
            <Button type="button" variant="outline" onClick={() => { setResumeTarget(null); setResumeJob(null); setResumeAutoPublishRetail(false); }}>{uiT("Close")}</Button>
          ) : resumeJob.status === 'succeeded' && resumeJob.ready_count > 0 ? (
            <Button type="button" onClick={() => { setResumeTarget(null); setResumeJob(null); setResumeAutoPublishRetail(false); }}>{uiT("Done", "完成")}</Button>
          ) : (
            <>
              {resumeTarget && (providerSlug || providerId) && resumeJob.status === 'waiting_pricing' && (
                <Button asChild size="sm" variant="outline">
                  <Link
                    to={`/admin/providers/${encodeURIComponent(providerSlug ?? providerId ?? '')}/models?view=text&key=${encodeURIComponent(resumeTarget.identity?.short_label ?? '')}`}
                    onClick={() => { setResumeTarget(null); setResumeJob(null); setResumeAutoPublishRetail(false); }}
                  >
                    {uiT("Set procurement terms", "补充采购约定")}
                  </Link>
                </Button>
              )}
              {resumeTarget && isRetailPendingJob(resumeJob) && (
                <Button asChild size="sm" variant="outline">
                  <Link
                    to="/admin/pricing"
                    onClick={() => { setResumeTarget(null); setResumeJob(null); setResumeAutoPublishRetail(false); }}
                  >
                    {uiT("Set retail pricing", "去设置标准售价")}
                  </Link>
                </Button>
              )}
              {resumeTarget && resumeJob.error_category === 'auth' && (
                <Button
                  type="button"
                  variant="outline"
                  onClick={() => {
                    const target = resumeTarget;
                    setResumeTarget(null);
                    setResumeJob(null);
                    setResumeAutoPublishRetail(false);
                    openRotateKeyDialog(target, credentialTrigger.current);
                  }}
                >
                  {uiT("Replace key", "替换密钥")}
                </Button>
              )}
              <Button type="button" variant="outline" onClick={() => { setResumeTarget(null); setResumeJob(null); setResumeAutoPublishRetail(false); }}>{uiT("Close")}</Button>
              <Button type="button" disabled={busy} onClick={() => { setResumeJob(null); if (resumeTarget) void enableDirect(resumeTarget, resumeAutoPublishRetail); }}>
                {uiT("Retry re-verification", "重新验证")}
              </Button>
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>

    {/* Explicit verification modal (e.g. continuing after free discovery) */}
    <Dialog open={editMode === 'verify' && Boolean(activeConnection)} onOpenChange={open => { if (!open) closeEditDialog(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        {activeConnection && (
          <>
            <DialogHeader>
              <DialogTitle>{uiT("Verify available models", "核验可用模型")}</DialogTitle>
              <DialogDescription>
                {activeConnection.identity?.short_label && !activeConnection.name.endsWith(activeConnection.identity.short_label) ? `${activeConnection.identity.short_label} · ` : ''}
                {activeConnection.name}
                {activeConnection.identity?.key_last4 ? ` (••••${activeConnection.identity.key_last4})` : ''}
              </DialogDescription>
            </DialogHeader>

            {!verifyJob ? (
              <div className="space-y-4">
                <div className="space-y-2 text-xs text-muted-foreground">
                  {budgetFields(busy)}
                  <p>{uiT(`Up to ${capLabel}. Existing prices and access stay unchanged.`, `预算上限 ${capLabel}。已有售价和客户权限不变。`)}</p>
                </div>
                {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
                <DialogFooter className="flex-wrap gap-2">
                  <Button type="button" variant="outline" disabled={busy} onClick={closeEditDialog}>{uiT("Cancel")}</Button>
                  <Button type="button" variant="outline" disabled={busy} onClick={() => void startCredentialVerification(activeConnection, true)}>
                    {busy ? uiT("Starting…", "启动中…") : uiT("Verify & publish at cost", "验证并按成本发布")}
                  </Button>
                  <Button type="button" disabled={busy} onClick={() => void startCredentialVerification(activeConnection, false)}>
                    {busy ? uiT("Starting…", "启动中…") : uiT("Verify models", "验证模型")}
                  </Button>
                </DialogFooter>
              </div>
            ) : (
              <div className="space-y-4">
                <div className="space-y-1.5 text-sm" role="status">
                  <p className="font-medium tabular-nums">
                    {uiT(
                      `Found ${verifyJob.discovered_count} · priced ${verifyJob.priced_count} · verified ${verifyJob.verified_count} · ready ${verifyJob.ready_count}`,
                      `已发现 ${verifyJob.discovered_count} 个 · 有报价 ${verifyJob.priced_count} 个 · 已验证 ${verifyJob.verified_count} 个 · 可用 ${verifyJob.ready_count} 个`,
                    )}
                  </p>
                  {['queued', 'running'].includes(verifyJob.status) && (
                    <p className="text-xs text-muted-foreground">
                      {verifyProgressLost
                        ? uiT("Unable to refresh progress right now. No need to resubmit.", "暂时无法读取进度，无需重复提交。")
                        : uiT("Safe to close; runs in background.", "可关闭窗口，后台会继续。")}
                    </p>
                  )}
                  {verifyJob.error_message && (
                    <p className="text-xs text-destructive" role="alert">{describeJobFailure(verifyJob, 'verify', uiT)}</p>
                  )}
                </div>
                <DialogFooter>
                  <Button type="button" onClick={closeEditDialog}>{uiT("Close")}</Button>
                </DialogFooter>
              </div>
            )}
          </>
        )}
      </DialogContent>
    </Dialog>

    {/* Candidate-before-cutover Replace API key modal */}
    <Dialog open={editMode === 'rotate' && Boolean(activeConnection)} onOpenChange={open => { if (!open) closeEditDialog(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        {activeConnection && (() => {
          const lostModels = Array.isArray(rotateJob?.coverage_diff?.lost_models)
            ? (rotateJob.coverage_diff.lost_models as string[])
            : [];
          const unverified = Array.isArray(rotateJob?.coverage_diff?.unverified_models)
            ? (rotateJob.coverage_diff.unverified_models as string[]) : [];
          const unprovenOffers = Array.isArray(rotateJob?.coverage_diff?.unproven_account_offers)
            ? (rotateJob.coverage_diff.unproven_account_offers as string[])
            : [];
          return (
            <>
              <DialogHeader>
                <DialogTitle>{uiT("Replace API key", "替换 API 密钥")}</DialogTitle>
                <DialogDescription>
                  {activeConnection.identity?.short_label && !activeConnection.name.endsWith(activeConnection.identity.short_label) ? `${activeConnection.identity.short_label} · ` : ''}
                  {activeConnection.name}
                  {activeConnection.identity?.key_last4 ? ` (••••${activeConnection.identity.key_last4})` : ''}
                </DialogDescription>
              </DialogHeader>

              {!rotateJob && activeConnection.rotation_pending ? (
                <>
                  {error ? <p role="alert" className="text-sm text-destructive">{uiT(error)}</p>
                    : <ListRowsSkeleton rows={2} label={uiT('Checking the pending replacement…', '正在读取换钥进度…')} />}
                  <DialogFooter>
                    <Button variant="outline" disabled={busy} onClick={closeEditDialog}>{uiT('Close')}</Button>
                    {error && <Button disabled={busy} onClick={()=>openRotateKeyDialog(activeConnection,null)}>{uiT('Retry')}</Button>}
                  </DialogFooter>
                </>
              ) : !rotateJob ? (
                <form
                  onSubmit={event => {
                    event.preventDefault();
                    if (!editKeySecret.trim()) return;
                    void startCandidateRotation(activeConnection, editKeySecret.trim());
                  }}
                  className="space-y-4"
                >
                  <div className="space-y-2">
                    {pauseImpactLoading ? (
                      <ListRowsSkeleton rows={1} label={uiT('Checking backup sources…', '正在检查备用来源…')} />
                    ) : currentImpact ? (
                      currentImpact.affected_models.length > 0 ? (
                        <details className="text-sm">
                          <summary className="cursor-pointer select-none text-xs text-muted-foreground hover:text-foreground">
                            {uiT(
                              `${currentImpact.affected_model_count} active models use this key${currentImpact.models_losing_all_coverage > 0 ? ` · ${currentImpact.models_losing_all_coverage} without backup` : ''}`,
                              `${currentImpact.affected_model_count} 个启用模型使用此密钥${currentImpact.models_losing_all_coverage > 0 ? ` · ${currentImpact.models_losing_all_coverage} 个无备用` : ''}`,
                            )}
                          </summary>
                          <ul className="mt-2 max-h-36 divide-y overflow-y-auto border-y border-border/60 text-xs">
                            {currentImpact.affected_models.map(item => (
                              <li key={item.alias} className="flex flex-wrap items-center justify-between gap-2 py-1">
                                <span className="break-all">{item.alias}</span>
                                <Badge variant={item.loses_all_coverage ? 'destructive' : 'secondary'}>
                                  {item.loses_all_coverage ? uiT('No backup source', '无备用来源') : uiF('{0} backup', [item.remaining_healthy_sources])}
                                </Badge>
                              </li>
                            ))}
                          </ul>
                        </details>
                      ) : (
                        <p className="text-xs text-muted-foreground">
                          {uiT('No active models use this key yet.', '暂无启用中模型使用此密钥。')}
                        </p>
                      )
                    ) : <p className="text-xs text-muted-foreground">{uiT('Backup availability is unknown.', '暂时无法确认备用来源。')}</p>}
                    <Label htmlFor="rotate-candidate-secret">{uiT("New provider API key", "新供应商 API 密钥")}</Label>
                    <Input
                      id="rotate-candidate-secret"
                      type="password"
                      autoFocus
                      autoComplete="new-password"
                      spellCheck={false}
                      required
                      disabled={busy}
                      value={editKeySecret}
                      onChange={event => setEditKeySecret(event.target.value)}
                      placeholder={uiT("Paste the replacement API key", "粘贴替换用的新 API 密钥")}
                    />
                    <QwenTokenPlanKeyHint apiKey={editKeySecret} apiBase={activeConnection.api_base} integrationOrPresetId={resolvedBrand} />
                    <details className="text-sm">
                      <summary className="cursor-pointer select-none text-xs text-muted-foreground hover:text-foreground">
                        {uiT(`Verification limit · ${capLabel}`, `验证上限 · ${capLabel}`)}
                      </summary>
                      <div className="mt-2 border-t border-border/60 pt-2">
                        {budgetFields(busy)}
                      </div>
                    </details>
                    <p className="text-xs text-muted-foreground">
                      {uiT(
                        'Your current key keeps working until the new one passes.',
                        '新密钥验证通过前，原密钥持续提供服务。',
                      )}
                    </p>
                  </div>
                  {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
                  <DialogFooter>
                    <Button type="button" variant="outline" disabled={busy} onClick={closeEditDialog}>{uiT("Cancel")}</Button>
                    <Button type="submit" disabled={busy || !editKeySecret.trim()}>
                      {busy ? uiT("Starting verification…", "正在启动核验…") : uiT("Verify & replace", "核验并替换")}
                    </Button>
                  </DialogFooter>
                </form>
              ) : (
                <div className="space-y-4">
                  <div className="space-y-2 text-sm" role="status">
                    {['queued', 'running'].includes(rotateJob.status) && (
                      <p>
                        {rotateProgressLost
                          ? uiT("Unable to refresh progress right now. Your active key remains in service.", "暂时无法读取换钥进度，原密钥仍持续提供服务。")
                          : uiT("Verifying candidate API key in the background… Your active key remains in service.", "正在后台核验候选密钥… 当前密钥持续提供服务。")}
                      </p>
                    )}
                    {rotateJob.status === 'succeeded' && (
                      <p>{uiT("New key is live. Your pricing didn’t change.", "新密钥已生效，已有报价不变。")}</p>
                    )}
                    {rotateJob.status === 'failed' && (
                      <div className="space-y-2" role="alert">
                        <p className="text-destructive">
                          {describeJobFailure(rotateJob, 'rotate', uiT)}
                        </p>
                        {unverified.length > 0 && <p className="break-all">{unverified.join(" · ")}</p>}
                      </div>
                    )}
                    {rotateJob.status === 'waiting_confirmation' && (
                      <div className="space-y-2.5">
                        <p className="font-medium text-amber-700 dark:text-amber-400">
                          {uiT("Confirmation required before switching", "切换前需要您明确确认")}
                        </p>
                        {rotateJob.candidate_last4 && <p className="text-sm">{uiT('New key','新密钥')} · ••••{rotateJob.candidate_last4}</p>}
                        <p className="text-xs text-muted-foreground">{uiT('The current key stays active until you confirm.', '确认切换前，原密钥继续提供服务。')}</p>
                        {lostModels.length > 0 && (
                          <div className="space-y-1.5 text-xs">
                            <p className="font-medium">{uiT("Models not verified on the new key:", "新密钥未能覆盖的模型：")}</p>
                            <ul className="list-disc break-all pl-4 font-mono">
                              {lostModels.map(m => <li key={m}>{m}</li>)}
                            </ul>
                            <Label className="flex cursor-pointer items-start gap-2 pt-1 font-normal">
                              <Checkbox
                                id="acknowledge-lost-models"
                                checked={acknowledgeLostModels}
                                onCheckedChange={checked => setAcknowledgeLostModels(checked === true)}
                                disabled={busy}
                              />
                              {uiT('I understand these models are not covered on the new key', '我确认已知晓以上模型未被新密钥覆盖')}
                            </Label>
                          </div>
                        )}
                        {unprovenOffers.length > 0 && (
                          <div className="space-y-3">
                            <p className="text-sm">{uiT(
                              `The new billing account is unverified. Switching will pause ${unprovenOffers.length} prices until you review their costs.`,
                              `新密钥的计费账户尚未核实。切换后将暂停 ${unprovenOffers.length} 项报价，核对成本后可重新启用。`
                            )}</p>
                            <ul className="max-h-[22dvh] divide-y overflow-y-auto text-xs">
                              {unprovenOffers.map(model => {
                                const source = currentImpact?.affected_models.find(item => item.alias === model);
                                return (
                                  <li className="break-all py-2" key={model}>
                                    {model}
                                    <p className={source?.loses_all_coverage ? 'text-destructive' : 'text-muted-foreground'}>
                                      {!source ? uiT('Backup availability unknown', '备用来源待核实')
                                        : source.loses_all_coverage ? uiT('No backup. Requests will stop until enabled.', '无备用来源，重新启用前将无法调用。')
                                        : uiF('{0} backup', [source.remaining_healthy_sources])}
                                    </p>
                                  </li>
                                );
                              })}
                            </ul>
                            <Label className="flex cursor-pointer items-start gap-2">
                              <Checkbox id="allow-unproven-deactivation"
                                checked={allowUnprovenDeactivation}
                                onCheckedChange={checked => setAllowUnprovenDeactivation(checked === true)}
                                disabled={busy} />
                              {uiT('Pause these prices when switching keys', '我同意换钥时暂停以上报价')}
                            </Label>
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                  {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
                  <DialogFooter>
                    {rotateJob.status === 'waiting_confirmation' ? (
                      <>
                        <Button type="button" variant="outline" disabled={busy} onClick={() => void cancelCandidateRotation()}>
                          {uiT("Cancel replacement", "取消本次替换")}
                        </Button>
                        <Button
                          type="button"
                          variant="destructive"
                          disabled={busy || (unprovenOffers.length > 0 && !allowUnprovenDeactivation) || (lostModels.length > 0 && !acknowledgeLostModels)}
                          onClick={() => void confirmCandidateRotation()}
                        >
                          {busy ? uiT("Switching…", "正在切换…") : uiT("Confirm replacement", "确认替换")}
                        </Button>
                      </>
                    ) : ['queued', 'running'].includes(rotateJob.status) ? (
                      <>
                        <Button type="button" variant="outline" disabled={busy} onClick={() => void cancelCandidateRotation()}>
                          {uiT("Cancel replacement", "取消本次替换")}
                        </Button>
                        <Button type="button" onClick={closeEditDialog}>{uiT("Close")}</Button>
                      </>
                    ) : rotateJob.status === 'failed' ? (
                      <>
                        <Button type="button" variant="outline" onClick={() => { setRotateJob(null); setEditKeySecret(''); setError(''); }}>
                          {uiT("Try another key", "更换密钥重试")}
                        </Button>
                        <Button type="button" onClick={closeEditDialog}>{uiT("Close")}</Button>
                      </>
                    ) : (
                      <Button type="button" onClick={closeEditDialog}>{uiT("Close")}</Button>
                    )}
                  </DialogFooter>
                </div>
              )}
            </>
          );
        })()}
      </DialogContent>
    </Dialog>

    {/* Disable / Pause confirmation modal with revision-pinned impact preview */}
    <Dialog open={Boolean(disableTarget)} onOpenChange={open => { if (!open && !busy) setDisableTarget(null); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        <DialogHeader>
          <DialogTitle>{uiT("Disable this API key?")}</DialogTitle>
          <DialogDescription>
            {currentImpact ? (
              currentImpact.models_losing_all_coverage > 0
                ? uiT(
                    `${currentImpact.models_losing_all_coverage} model(s) will have no backup (${currentImpact.affected_model_count} affected). Key is kept for recovery.`,
                    `${currentImpact.models_losing_all_coverage} 个模型将无备用来源（共影响 ${currentImpact.affected_model_count} 个），密钥会保留以便恢复。`,
                  )
                : currentImpact.affected_model_count > 0
                  ? uiT(
                      `${currentImpact.affected_model_count} affected model(s) have backup keys. Key is kept for recovery.`,
                      `受影响的 ${currentImpact.affected_model_count} 个模型均有备用密钥，密钥会保留以便恢复。`,
                    )
                  : uiT("No active models use this key. It can be re-enabled anytime.", "无启用中模型依赖此密钥，随时可恢复。")
            ) : uiT('Stops new requests on this key. Key is kept for recovery.',
              '暂停后不再接收新请求，密钥会保留以便恢复。')}
          </DialogDescription>
        </DialogHeader>
        {disableTarget?.rotation_pending && <p className="text-sm">{uiT('Pausing also cancels the pending key replacement.', '暂停也会取消待处理的密钥替换。')}</p>}
        {!pauseImpactLoading && !currentImpact && <p role="alert" className="text-sm">{uiT('Backup availability is unknown.', '暂时无法确认备用来源。')}</p>}
        {pauseImpactLoading && (
          <ListRowsSkeleton rows={2} label={uiT("Checking affected models…", "正在核对受影响模型…")} />
        )}
        {currentImpact && currentImpact.affected_models.length > 0 && (
          <ul className="max-h-40 divide-y divide-border/60 overflow-y-auto border-y border-border/60 text-xs">
            {currentImpact.affected_models.map(item => (
              <li key={item.alias} className="flex items-center justify-between gap-2 py-1.5">
                <span className="truncate font-mono">{item.alias}</span>
                <Badge variant={item.loses_all_coverage ? 'destructive' : 'secondary'}>
                  {item.loses_all_coverage
                    ? uiT("No backup source", "无备用来源")
                    : uiF("{0} backup", [item.remaining_healthy_sources])}
                </Badge>
              </li>
            ))}
          </ul>
        )}
        {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={() => setDisableTarget(null)}>{uiT("Cancel")}</Button>
          <Button type="button" variant="destructive" disabled={busy} onClick={() => disableTarget && void confirmDisable(disableTarget)}>{busy ? uiT("Saving…") : uiT("Pause", "停用")}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    {/* Disconnect & erase confirmation modal */}
    <Dialog open={Boolean(disconnectTarget)} onOpenChange={open => { if (!open && !busy) setDisconnectTarget(null); }}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{uiT("Remove this API key?", "移除此 API 密钥？")}</DialogTitle>
          <DialogDescription>
            {disconnectRemaining > 0
              ? uiT(
                  `${disconnectRemaining} other key(s) keep serving. This key is erased; history is kept.`,
                  `其余 ${disconnectRemaining} 把密钥继续提供服务；本密钥已清除，历史记录保留。`,
                )
              : uiT("Stops new requests and erases the key. Billing and audit history are kept.", "立即停止新请求并清除密钥，保留账单与审计记录。")}
          </DialogDescription>
        </DialogHeader>
        {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={() => setDisconnectTarget(null)}>{uiT("Cancel")}</Button>
          <Button type="button" variant="destructive" disabled={busy} onClick={() => void retireConnection()}>{busy ? uiT("Removing…", "移除中…") : uiT("Remove key", "移除密钥")}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </section>;
}
