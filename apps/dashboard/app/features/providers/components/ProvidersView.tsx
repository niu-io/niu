import ProviderConnectDialog from './ProviderConnectDialog';
import { useProbeBudget } from '@/features/providers/use-probe-budget';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useProviderParams } from '@/shell/provider-route';
import { Link, useSearchParams } from 'react-router';
import { IconDots, IconKey, IconPencil as Pencil, IconServer2 as Router, IconPlus, IconPower, IconRefresh, IconShieldExclamation as ShieldAlert } from '@tabler/icons-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { Badge } from '@/components/ui/badge';
import { Checkbox } from '@/components/ui/checkbox';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { pooledConnectionsFor } from '@/features/provider-business/provider-model-actions';
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import PageHeader from '@/components/PageHeader';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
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
  type ProviderCredentialOnboardingState,
  type ProviderCredentialPauseImpact,
  type VendorOnboardingJob,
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
      'The current key is still active. Check prices and the verification budget for the models below.',
      '原密钥仍在使用。以下模型尚未通过验证，请核对采购价和本次预算。',
    );
    if (isAuth) {
      return uiT(
        'The candidate API key was rejected by the Provider (HTTP 401/403). It did not take over — your original API key remains active and serving requests. You can check the key and try again.',
        '候选 API 密钥未通过上游鉴权（HTTP 401/403），未接手服务。原密钥保持生效并继续承接请求，请核对新密钥后重试。',
      );
    }
    if (is451) {
      return uiT(
        'The candidate check was blocked by an upstream regional restriction (HTTP 451). The key was not switched; your original key remains active.',
        '候选密钥受上游地区限制（HTTP 451），未切换。原密钥继续提供服务。',
      );
    }
    if (isQuota) {
      return uiT(
        'The Provider rate-limited or reported quota exhaustion (HTTP 429) on the candidate key. Your original key remains active; retry shortly.',
        '候选密钥触发上游限流或配额不足（HTTP 429），未接手服务。原密钥保持生效，请稍后重试。',
      );
    }
    if (isPricing) {
      return uiT(
        'No discovered models on the candidate key have verified applicable pricing yet. Your original key remains active.',
        '候选密钥发现的模型尚无经核实的适用采购价格，未切换。原密钥继续提供服务。',
      );
    }
    if (isTimeout || isNetwork) {
      return uiT(
        'Could not reach the Provider while verifying the candidate key. Your original key remains active; retry when connectivity recovers.',
        '核验候选密钥时未能连通上游，未接手服务。原密钥继续提供服务，可稍后重试。',
      );
    }
    return uiT(
      'Candidate verification did not pass, so the key was not switched. Your original API key remains active and serving requests.',
      '候选密钥核验未通过，未接手服务。原密钥保持生效并继续提供服务，可重试或更换其他密钥。',
    );
  }

  if (context === 'resume') {
    if (isAuth) {
      return uiT(
        'Re-verification failed upstream authentication (HTTP 401/403). This key remains paused and isolated from traffic. Replace the key or check permissions before retrying.',
        '重新验证未通过上游鉴权（HTTP 401/403），该密钥继续保持停用与隔离，不会接单。请核对权限或替换密钥后重试。',
      );
    }
    if (is451) {
      return uiT(
        'Re-verification hit an upstream regional restriction (HTTP 451). This key remains paused and isolated from traffic.',
        '重新验证遇到上游地区限制（HTTP 451），该密钥继续保持停用与隔离。',
      );
    }
    if (isCandidateMissing) {
      if (code === 'resume_no_models_discovered') {
        return uiT(
          'Upstream returned no discoverable models for this key. This key remains paused; check the endpoint or model permissions before retrying.',
          '上游未返回任何可发现模型，该密钥继续保持停用与隔离。请核对接入地址或上游模型权限后重试。',
        );
      }
      return uiT(
        'Discovered model candidates were not registered in routing yet, so activation did not proceed. Retry re-verification to save candidates cleanly.',
        '已发现的模型候选尚未登记为路由记录，未启用接单。请重试重新验证以自动保存候选模型。',
      );
    }
    if (isPricing) {
      return uiT(
        'Models were discovered, but no model has verified applicable procurement pricing or active procurement terms yet. This key remains paused — set procurement terms, then retry.',
        '已发现模型，但尚无经核实的适用采购报价或采购约定，该密钥继续保持停用与隔离。请补充采购约定后重试。',
      );
    }
    if (isRetailPending) {
      if (code === 'resume_retail_below_cost' || code === 'retail_below_cost') {
        return uiT(
          'Upstream check and procurement pricing succeeded, but the existing standard selling price or promotion is below the verified purchase cost. Adjust retail pricing before resuming.',
          '上游实测与采购约定均已通过，但现行标准售价或活动价低于核定采购成本。请先前往标准售价页调整价格后再恢复。',
        );
      }
      if (code === 'resume_retail_currency_mismatch' || code === 'retail_currency_mismatch') {
        return uiT(
          'Upstream check and procurement pricing succeeded, but the platform settlement currency is unset or does not match the procurement currency. Check currency settings or set retail pricing.',
          '上游实测与采购约定均已通过，但平台结算币种未配置或与采购币种不一致，无法自动发布标准售价。请核对币种设置后重试。',
        );
      }
      if (code === 'resume_existing_offer_inactive') {
        return uiT(
          'Upstream check succeeded, but an existing procurement offer for this model is paused or pending authorization and was not overwritten. Review offers before resuming.',
          '上游实测已通过，但该模型已有未启用或待授权的采购报价，平台未覆盖原记录。请核对采购报价后再恢复。',
        );
      }
      return uiT(
        'Upstream check and procurement pricing succeeded, but no standard retail price is published yet. Authorize publishing a standard retail price below or set one in Retail pricing, then retry.',
        '上游实测与采购约定均已通过，但该模型尚未发布标准售价，密钥继续保持停用与隔离。可在下方明确授权按核定成本发布标准售价后重试，或前往「标准售价」手动定价。',
      );
    }
    if (code === 'activation_storage_error' || code === 'verification_storage_error') {
      return uiT(
        'Upstream verification ran, but saving the activated route encountered an internal storage error. This key remains paused and isolated and will not automatically replay paid probes.',
        '上游实测已完成，但路由激活写入遇到内部存储异常。该密钥继续保持停用与隔离，不会自动重复发起计费探测。',
      );
    }
    return uiT(
      'Live re-verification did not confirm any callable model, so this key remains paused and isolated from traffic.',
      '实测复验未能确认任何可调用模型，该密钥继续保持停用与隔离。',
    );
  }

  if (isAuth) {
    return uiT('Upstream rejected the API key (HTTP 401/403).', '上游拒绝了此 API 密钥（HTTP 401/403）。');
  }
  if (is451) {
    return uiT('Upstream region restriction (HTTP 451); the API key was not marked invalid.', '上游返回地区限制（HTTP 451），未将密钥判为无效。');
  }
  if (isCandidateMissing) {
    return uiT('Discovered model candidates could not be registered; no probe budget was spent.', '已发现的模型候选未能登记，未消耗探测预算，请核对地址后重试。');
  }
  if (isRetailPending) {
    return uiT(
      'Upstream check and procurement pricing succeeded, but standard retail pricing has not been published yet.',
      '上游实测与采购约定均已通过，但尚未发布标准售价，请前往「标准售价」或授权发布。',
    );
  }
  if (isPricing) {
    return uiT('Models discovered, waiting for verified pricing or procurement terms.', '已发现模型，等待确认官方报价或补充采购约定。');
  }
  return msg || uiT('Verification did not complete.', '核验未完成。');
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
  const { probeCurrency, capLabel, capNanos, resetBudget, budgetFields } = useProbeBudget();
  const [search] = useSearchParams();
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
  const [editMode, setEditMode] = useState<'key' | 'rename' | 'endpoint' | 'rotate' | 'verify' | null>(null);
  const [quickAddSecret, setQuickAddSecret] = useState('');
  const [quickAddAlias, setQuickAddAlias] = useState('');
  const [quickAddCustomMode, setQuickAddCustomMode] = useState(false);
  const quickAddIdemRef = useRef<string>(crypto.randomUUID());
  const [resumeTarget, setResumeTarget] = useState<ProviderConnection | null>(null);
  const [resumeAutoPublishRetail, setResumeAutoPublishRetail] = useState(false);
  const [resumeJob, setResumeJob] = useState<VendorOnboardingJob | null>(null);
  const [onboardingById, setOnboardingById] = useState<Record<string, ProviderCredentialOnboardingState>>({});
  const [editKeyName, setEditKeyName] = useState('');
  const [editKeySecret, setEditKeySecret] = useState('');
  const [editEndpointBase, setEditEndpointBase] = useState('');
  const [keyFilter, setKeyFilter] = useState('');
  const [rotateJob, setRotateJob] = useState<VendorOnboardingJob | null>(null);
  const [verifyJob, setVerifyJob] = useState<VendorOnboardingJob | null>(null);
  const [allowUnprovenDeactivation, setAllowUnprovenDeactivation] = useState(false);
  const [reconnectingConnection, setReconnectingConnection] = useState<ProviderConnection | null>(null);
  const [reconnectApiKey, setReconnectApiKey] = useState('');
  const [disableTarget, setDisableTarget] = useState<ProviderConnection | null>(null);
  const [pauseImpact, setPauseImpact] = useState<ProviderCredentialPauseImpact | null>(null);
  const [pauseImpactLoading, setPauseImpactLoading] = useState(false);
  const pauseImpactCache = useRef(new Map<string, ProviderCredentialPauseImpact>());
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
  const authGeneration = useRef(0);
  useEffect(() => {
    if (!editMode && !addingConnection && !resumeTarget && !reconnectingConnection) resetBudget();
  }, [editMode, addingConnection, resumeTarget, reconnectingConnection, resetBudget]);
  const busyRef = useRef(false);
  const currentScope = useRef({ activeConnectionId, token, canManage });
  currentScope.current = { activeConnectionId, token, canManage };

  const activeConnection = connections.find(connection => connection.id === activeConnectionId) ?? connections[0] ?? null;
  const editingConnection = editMode !== null;

  function openRenameKeyDialog(connection: ProviderConnection, trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setActiveConnectionId(connection.id);
    setEditKeyName(connection.name);
    setEditMode('rename');
  }

  function openEditKeyDialog(connection: ProviderConnection, trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setRotateJob(null);
    setAllowUnprovenDeactivation(false);
    setActiveConnectionId(connection.id);
    setEditKeyName(connection.name);
    setEditKeySecret('');
    setEditMode('key');
  }

  function openRotateKeyDialog(connection: ProviderConnection, trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setRotateJob(null);
    setVerifyJob(null);
    setAllowUnprovenDeactivation(false);
    setActiveConnectionId(connection.id);
    setEditKeySecret('');
    setEditMode('rotate');
    if(connection.rotation_pending) {
      void mutate(async(signal,generation)=>{
        const {data}=await request<{data:ProviderCredentialOnboardingState}>(token,`/api/v1/admin/providers/connections/${encodeURIComponent(connection.id)}/onboarding`,'GET',undefined,signal);
        if(signal.aborted || generation!==authGeneration.current)return;
        if(data.active_rotation) setRotateJob(data.active_rotation);
        else await reloadConnections(signal,true);
      }).catch(()=>{ /* mutate reports the error */ });
    }
  }

  function openVerifyDialog(connection: ProviderConnection, trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setRotateJob(null);
    setVerifyJob(null);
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
    setEditMode(null);
    setEditKeyName('');
    setEditKeySecret('');
    setEditEndpointBase('');
    setRotateJob(null);
    setVerifyJob(null);
    setAllowUnprovenDeactivation(false);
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
    if (visible.length > 0) setAddingConnection(false);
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
    void cachedGet<{ data: ProviderConnection[] }>(token, connectionsPath, { signal: controller.signal })
      .then(result => {
        if (controller.signal.aborted || generation !== authGeneration.current) return;
        const visible = fixedConnectionId ? result.data.filter(connection => connection.id === fixedConnectionId) : result.data;
        setConnections(visible);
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
  }, [canManage, token, explainError, connectionsPath, fixedConnectionId]);

  useEffect(() => {
    if (!canManage || !token || !providerId || !resolvedBrand || loadingConnections || connections.length > 0) return;
    if (peekCachedGet(token, '/api/v1/admin/providers/presets')) return;
    const controller = new AbortController();
    void cachedGet(token, '/api/v1/admin/providers/presets', { signal: controller.signal }).catch(() => {
      // Preset prefetch is optional ergonomics; ProviderEditor falls back cleanly if unavailable.
    });
    return () => controller.abort();
  }, [canManage, token, providerId, resolvedBrand, loadingConnections, connections.length]);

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
        probe_budget_authorized:true,probe_budget_currency:probeCurrency,probe_budget_cap_nanos:capNanos,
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

  useEffect(() => {
    if (!disableTarget || !token) {
      setPauseImpact(null);
      setPauseImpactLoading(false);
      return;
    }
    const cacheKey = `${disableTarget.id}:${disableTarget.revision}`;
    const cached = pauseImpactCache.current.get(cacheKey);
    if (cached) {
      setPauseImpact(cached);
      setPauseImpactLoading(false);
      return;
    }
    const controller = new AbortController();
    setPauseImpact(null);
    setPauseImpactLoading(true);
    void request<{ data: ProviderCredentialPauseImpact }>(
      token,
      `/api/v1/admin/providers/connections/${encodeURIComponent(disableTarget.id)}/impact`,
      'GET',
      undefined,
      controller.signal,
    )
      .then(res => {
        if (controller.signal.aborted || !res?.data) return;
        pauseImpactCache.current.set(cacheKey, res.data);
        setPauseImpact(res.data);
      })
      .catch(() => {
        // Fallback summary from pooled siblings remains available if impact read fails.
      })
      .finally(() => {
        if (!controller.signal.aborted) setPauseImpactLoading(false);
      });
    return () => controller.abort();
  }, [disableTarget, token]);

  const onboardingRequestRef = useRef<AbortController | null>(null);
  const loadOnboardingStates = useCallback(() => {
    onboardingRequestRef.current?.abort();
    if (!canManage || !token || connections.length === 0) {
      setOnboardingById({});
      return;
    }
    const controller = new AbortController();
    onboardingRequestRef.current = controller;
    void Promise.all(
      connections
        .filter(c => c.has_credential)
        .map(async conn => {
          try {
            const res = await request<{ data: ProviderCredentialOnboardingState }>(
              token,
              `/api/v1/admin/providers/connections/${encodeURIComponent(conn.id)}/onboarding`,
              'GET',
              undefined,
              controller.signal,
            );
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
    loadOnboardingStates();
    const onModelsUpdated = () => loadOnboardingStates();
    window.addEventListener('niu:provider-models-updated', onModelsUpdated);
    return () => {
      window.removeEventListener('niu:provider-models-updated', onModelsUpdated);
      onboardingRequestRef.current?.abort();
    };
  }, [loadOnboardingStates]);

  const resumePolling = Boolean(
    resumeTarget &&
    resumeJob &&
    ['queued', 'running'].includes(resumeJob.status),
  );

  useEffect(() => {
    if (!resumePolling || !resumeTarget || !resumeJob || !token) return;
    let cancelled = false;
    const poll = async () => {
      try {
        const res = await request<{ data: ProviderCredentialOnboardingState }>(
          token,
          `/api/v1/admin/providers/connections/${encodeURIComponent(resumeTarget.id)}/onboarding`,
        );
        if (cancelled) return;
        setOnboardingById(prev => ({ ...prev, [resumeTarget.id]: res.data }));
        const found = res.data.recent_jobs.find(j => j.id === resumeJob.id) ?? res.data.latest_job;
        if (found) {
          setResumeJob(found);
          if (!['queued', 'running'].includes(found.status)) {
            invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
            window.dispatchEvent(new Event('niu:provider-profile-updated'));
            window.dispatchEvent(new Event('niu:provider-connections-updated'));
            await reloadConnections(undefined, true);
            void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
            if (found.status === 'succeeded' && found.ready_count > 0) {
              setNotice(
                uiT(
                  'API key re-verified and resumed. No live traffic requests have arrived since recovery yet.',
                  '密钥已重新验证并恢复服务；恢复后尚未收到新的实际请求。',
                ),
              );
            }
          }
        }
      } catch {
        // Retry on next tick.
      }
    };
    const timer = window.setInterval(() => { void poll(); }, 1500);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [resumePolling, resumeTarget, resumeJob, token, reloadConnections, refreshWorkspace, uiT]);

  const rotationPolling = Boolean(
    editMode === 'rotate' &&
    activeConnection &&
    rotateJob &&
    ['queued', 'running'].includes(rotateJob.status),
  );

  useEffect(() => {
    if (!rotationPolling || !activeConnection || !rotateJob || !token) return;
    let cancelled = false;
    const poll = async () => {
      try {
        const res = await request<{ data: ProviderCredentialOnboardingState }>(
          token,
          `/api/v1/admin/providers/connections/${encodeURIComponent(activeConnection.id)}/onboarding`,
        );
        if (cancelled) return;
        const found = res.data.recent_jobs.find(j => j.id === rotateJob.id) ?? res.data.active_rotation;
        if (found) {
          setRotateJob(found);
          if (found.status === 'succeeded') {
            invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
            window.dispatchEvent(new Event('niu:provider-profile-updated'));
            window.dispatchEvent(new Event('niu:provider-connections-updated'));
            await reloadConnections(undefined, true);
            void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
            setNotice(uiT('Replacement API key verified and switched into service.', '替换密钥已核验并切换生效。'));
          }
        }
      } catch {
        // Retry on next tick.
      }
    };
    const timer = window.setInterval(() => { void poll(); }, 1500);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [rotationPolling, activeConnection, rotateJob, token, reloadConnections, refreshWorkspace, uiT]);

  const verifyPolling = Boolean(
    editMode === 'verify' &&
    activeConnection &&
    verifyJob &&
    ['queued', 'running'].includes(verifyJob.status),
  );

  useEffect(() => {
    if (!verifyPolling || !activeConnection || !verifyJob || !token) return;
    let cancelled = false;
    const poll = async () => {
      try {
        const res = await request<{ data: ProviderCredentialOnboardingState }>(
          token,
          `/api/v1/admin/providers/connections/${encodeURIComponent(activeConnection.id)}/onboarding`,
        );
        if (cancelled) return;
        const found = res.data.recent_jobs.find(j => j.id === verifyJob.id) ?? res.data.latest_job;
        if (found) {
          setVerifyJob(found);
          if (!['queued', 'running'].includes(found.status)) {
            invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
            window.dispatchEvent(new Event('niu:provider-profile-updated'));
            window.dispatchEvent(new Event('niu:provider-connections-updated'));
            await reloadConnections(undefined, true);
            void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
          }
        }
      } catch {
        // Retry on next tick.
      }
    };
    const timer = window.setInterval(() => { void poll(); }, 1500);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [verifyPolling, activeConnection, verifyJob, token, reloadConnections, refreshWorkspace]);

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
        },
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current) return;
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

  async function submitEditKey(event: FormEvent) {
    event.preventDefault();
    if (!activeConnection || !editKeyName.trim()) return;
    if (editKeySecret.trim()) {
      // Never blindly overwrite a serving key: stage candidate-before-cutover verification!
      await startCandidateRotation(activeConnection, editKeySecret.trim(), editKeyName.trim() !== activeConnection.name ? editKeyName.trim() : null);
      return;
    }
    await renameConnectionAlias(activeConnection, editKeyName.trim());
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

  async function startCandidateRotation(connection: ProviderConnection, candidateSecret: string, updatedName: string | null = null) {
    await mutate(async (signal, generation) => {
      let currentConn = connection;
      if (updatedName) {
        const renamed = await request<{ data: { vendor_id: string; key_alias: string | null } }>(
          token,
          `/api/v1/admin/providers/connections/${encodeURIComponent(connection.id)}`,
          'PATCH',
          { key_alias: updatedName },
          signal,
        );
        if (signal.aborted || generation !== authGeneration.current) return;
        const savedName = renamed.data?.key_alias || updatedName;
        currentConn = {
          ...connection,
          name: savedName,
          identity: connection.identity ? { ...connection.identity, key_alias: savedName } : connection.identity,
        };
        setConnections(prev => prev.map(item => item.id === currentConn.id ? currentConn : item));
      }
      const res = await request<{ data: VendorOnboardingJob }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(currentConn.id)}/rotate`,
        'POST',
        {
          api_key: candidateSecret,
          expected_revision: currentConn.revision,
          probe_budget_authorized: true,
          probe_budget_currency: probeCurrency,
          probe_budget_cap_nanos: capNanos,
        },
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current) return;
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
        setNotice(uiT('Replacement API key verified and switched into service.', '替换密钥已核验并切换生效。'));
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
      setNotice(uiT('Replacement API key confirmed and switched into service.', '已确认并切换至新密钥。'));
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
      setNotice(uiT('Replacement cancelled. Current active key remains in service.', '已取消本次替换，原密钥继续提供服务。'));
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
    if (!secret || !providerId) return;
    const referenceConn = connections[0];
    const presetOrAdapter = resolvedBrand || referenceConn?.adapter || 'openai';
    const apiBase = referenceConn?.api_base || defaultApiBase(referenceConn?.adapter ?? 'openai');
    await mutate(async (signal, generation) => {
      const res = await request<{ data: OnboardProviderCredentialResult }>(
        token,
        '/api/v1/admin/providers/connections/onboard',
        'POST',
        {
          provider_id: providerId,
          preset_id: resolvedBrand || null,
          adapter: referenceConn?.adapter ?? presetOrAdapter,
          api_base: apiBase,
          api_key: secret,
          key_alias: quickAddAlias.trim() || null,
          probe_budget_authorized: true,
          probe_budget_currency: probeCurrency,
          probe_budget_cap_nanos: capNanos,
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
          idempotency_key: crypto.randomUUID(),
        },
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current) return;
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
      explainError(reason);
      setError(reason instanceof Error && !(reason instanceof TypeError) ? reason.message : 'Could not disconnect this Provider. Nothing was changed. Retry.');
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

  const modelsHref = providerId ? `/admin/providers/${encodeURIComponent(providerSlug ?? providerId)}` : '';
  const remainingActiveSiblings = (target: ProviderConnection | null) =>
    target
      ? pooledConnectionsFor(target, connections).filter(
          candidate => candidate.id !== target.id && candidate.enabled && candidate.has_credential,
        ).length
      : 0;
  const disableRemaining = remainingActiveSiblings(disableTarget);
  const disconnectRemaining = remainingActiveSiblings(disconnectTarget);
  const editKeyUnchanged = Boolean(
    activeConnection && editKeyName.trim() === activeConnection.name && !editKeySecret.trim(),
  );
  const editEndpointUnchanged = Boolean(
    activeConnection && editEndpointBase.trim() === activeConnection.api_base,
  );

  return <section className="empty-region min-w-0 space-y-4">
    {embedded ? (
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-1">
          <h2 className="text-[15px] font-semibold">{uiT("API keys", "API 密钥")}</h2>
        </div>
        {!fixedConnectionId && canManage && connections.length > 0 && (
          <div className="flex items-center gap-2">
            <Button type="button" size="icon-sm" variant="ghost" aria-label={uiT("Refresh API keys", "刷新 API 密钥")} title={uiT("Refresh API keys", "刷新 API 密钥")} disabled={busy || loadingConnections} onClick={() => void refreshConnections()}>
              <IconRefresh size={15} className={loadingConnections ? 'animate-spin' : undefined} aria-hidden="true" />
            </Button>
            <Button type="button" size="sm" variant={connections.some(c => c.enabled && c.has_credential) ? 'outline' : 'default'} onClick={event => { credentialTrigger.current = event.currentTarget; quickAddIdemRef.current = crypto.randomUUID(); setError(''); setAddingConnection(true); }}>
              <IconPlus size={15} aria-hidden="true" />
              <span>{providerId ? uiT("Add API key") : uiT("Add provider")}</span>
            </Button>
          </div>
        )}
      </div>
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
              <Button type="button" size="sm" onClick={event => { credentialTrigger.current = event.currentTarget; setError(''); setAddingConnection(true); }}>
                <IconPlus size={15} aria-hidden="true" />
                <span>{providerId ? uiT("Add API key") : uiT("Add provider")}</span>
              </Button>
            </div>
          )}
        />
        <p className="text-sm text-muted-foreground">
          {uiT(
            "Step 1: connect or enable upstream API keys for this Provider. Multiple enabled keys with the same API format and base URL automatically share models, load-balance traffic, and fail over on cooldown, rate limits, or disable.",
            "第一步：连接或启用此供应商的上游 API 密钥。相同 API 格式与接口地址的多个已启用密钥会自动共享模型列表、轮询负载均衡，并在冷却、限流或停用时自动故障切换。",
          )}
        </p>
      </>
    )}
    {notice && <p role="status" className="text-sm text-foreground">{uiT(notice)}</p>}
    {error && !addingConnection && !editingConnection && !reconnectingConnection && (
      <Alert variant="destructive">
        <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
          <span>{uiT(error)}</span>
          <Button type="button" size="sm" variant="outline" disabled={busy || loadingConnections} onClick={() => void refreshConnections()}>{uiT("Refresh API keys", "刷新密钥")}</Button>
        </AlertDescription>
      </Alert>
    )}

    {loadingConnections ? (
      <section className="rounded-[var(--radius-panel)] bg-card p-5"><FormSectionSkeleton fields={3} label={uiT("Loading API keys…")} /></section>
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
            <Button type="button" onClick={event => { credentialTrigger.current = event.currentTarget; setAddingConnection(true); }}>{uiT("Configure API key", "配置 API 密钥")}</Button>
          </EmptyContent>
        </Empty>
      )
    ) : (
      <>
        {connections.length > 1 && (
          <div className="flex flex-wrap items-center justify-between gap-2">
            <Input
              type="search"
              value={keyFilter}
              onChange={event => setKeyFilter(event.target.value)}
              placeholder={uiT("Filter keys by label, K-01, or last 4 digits…", "按名称、编号（如 K-01）或尾号筛选密钥…")}
              aria-label={uiT("Filter Provider API keys", "筛选供应商 API 密钥")}
              className="w-full sm:w-72"
            />
          </div>
        )}
        <ul className="space-y-3" aria-label={uiT("Provider API keys", "供应商 API 密钥")}>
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
          const isWaitingPricing =
            isReady &&
            !isUpstreamIsolated &&
            (latestJob?.status === 'waiting_pricing' ||
              (effectiveCallableCount === 0 && pendingModels.some(r => r.pricing_status === 'missing_agreement' || r.pricing_status === 'awaiting_official_reference')));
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
                      : uiT('Upstream isolated', '上游隔离待验证')
                  : isWaitingPricing
                    ? uiT('Awaiting procurement terms', '待补充采购约定')
                    : isAwaitingRetail
                      ? uiT('Awaiting retail price', '待发布标准售价')
                      : effectiveCallableCount > 0
                        ? uiF('{0} callable', [effectiveCallableCount])
                        : disabledModels.length > 0
                          ? uiF('{0} callable', [0])
                          : uiT('Enabled', '已启用');
          const statusBadgeVariant = isUpstreamIsolated
            ? 'destructive'
            : isReady && !isWaitingPricing && !isAwaitingRetail && !(effectiveCallableCount === 0 && disabledModels.length > 0)
              ? 'secondary'
              : 'outline';
          const activePoolCount = pooledConnectionsFor(connection, connections).filter(
            candidate => candidate.enabled && candidate.has_credential,
          ).length;
          return (
            <li key={connection.id} className="rounded-[var(--radius-panel)] bg-card p-5 space-y-4">
              <div className="flex flex-wrap items-start justify-between gap-4">
                <div className="flex min-w-0 items-center gap-3">
                  <span className="flex size-10 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground" aria-hidden="true">
                    <IconKey size={18} />
                  </span>
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      {badge.shortLabel && !connection.name.endsWith(badge.shortLabel) && <Badge variant="secondary" className="font-mono text-xs">{badge.shortLabel}</Badge>}
                      <h2 className="font-semibold break-words">{connection.name}</h2>
                      {badge.maskedLast4 && <span className="font-mono text-xs text-muted-foreground">{badge.maskedLast4}</span>}
                      {badge.disambiguator && <Badge variant="outline" className="font-mono text-xs">{badge.disambiguator}</Badge>}
                      <Badge variant={statusBadgeVariant}>
                        {statusBadgeLabel}
                      </Badge>
                      {isReady && !isUpstreamIsolated && isCoolingDown && (
                        <Badge variant="destructive">
                          {isCooldownAwaitingVerification
                            ? uiT('Awaiting verification', '待验证恢复')
                            : uiT('Cooling down', '冷却中')}
                        </Badge>
                      )}
                      {isReady && !isUpstreamIsolated && effectiveIsolatedCount > 0 && (
                        <Badge variant="destructive">
                          {uiF('{0} upstream isolated', [effectiveIsolatedCount])}
                        </Badge>
                      )}
                      {isReady && activePoolCount > 1 && (
                        <Badge variant="outline">
                          {uiF("Pooled · {0} active keys", [activePoolCount])}
                        </Badge>
                      )}
                    </div>
                    <p className="mt-0.5 text-xs text-muted-foreground">
                      {uiT(providerAdapterApiLabels[connection.adapter])} · <span className="font-mono break-all">{connection.api_base}</span>
                    </p>
                    {connection.identity && (
                      <p className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-muted-foreground">
                        {connection.identity.added_at && (
                          <span>{uiF("Added {0}", [connection.identity.added_at.slice(0, 10)])}</span>
                        )}
                        {connection.identity.last_rotated_at && (
                          <span>{uiF("Last replaced {0}", [connection.identity.last_rotated_at.slice(0, 10)])}</span>
                        )}
                        {!connection.enabled && connection.identity.paused_at && (
                          <span>{uiF("Paused {0}", [connection.identity.paused_at.slice(0, 10)])}</span>
                        )}
                      </p>
                    )}
                  </div>
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  {needsKey ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={event => {
                        credentialTrigger.current = event.currentTarget;
                        setError('');
                        if (legacyAdapter) { setAddingConnection(true); return; }
                        setReconnectApiKey('');
                        setReconnectingConnection(connection);
                      }}
                    >
                      <IconKey size={15} aria-hidden="true" />
                      <span>{legacyAdapter ? uiT("Set up Provider connection", "使用供应商预设配置") : uiT("Enter API key & enable", "配置 API 密钥并启用")}</span>
                    </Button>
                  ) : !connection.enabled ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={event => {
                        credentialTrigger.current = event.currentTarget;
                        setError('');
                        setResumeTarget(connection);
                      }}
                    >
                      <IconPower size={15} aria-hidden="true" />
                      <span>{uiT("Resume key", "恢复密钥")}</span>
                    </Button>
                  ) : !embedded && modelsHref ? (
                    <Button asChild size="sm">
                      <Link to={modelsHref}>{uiT("Select models", "选择可用模型")}</Link>
                    </Button>
                  ) : null}
                  {!legacyAdapter && !needsKey && connection.enabled && connection.identity?.last_verification_status === 'discovered_unverified' && (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={event => openVerifyDialog(connection, event.currentTarget)}
                    >
                      <span>{uiT("Continue verification", "继续实测验证")}</span>
                    </Button>
                  )}
                  {!legacyAdapter && !needsKey && (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={busy}
                      onClick={event => openRotateKeyDialog(connection, event.currentTarget)}
                    >
                      <IconKey size={14} aria-hidden="true" />
                      <span>{connection.rotation_pending ? uiT('Review replacement','查看待处理的换钥') : uiT("Replace key", "替换密钥")}</span>
                    </Button>
                  )}
                  {!legacyAdapter && !needsKey && (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={busy}
                      onClick={event => openRenameKeyDialog(connection, event.currentTarget)}
                    >
                      <Pencil size={14} aria-hidden="true" />
                      <span>{uiT("Rename", "修改名称")}</span>
                    </Button>
                  )}
                  {!legacyAdapter && !needsKey && (providerSlug || providerId) && (
                    <Button asChild type="button" size="sm" variant="outline">
                      <Link
                        to={`/admin/providers/${encodeURIComponent(providerSlug ?? providerId ?? '')}/models?vendor=${encodeURIComponent(connection.id)}&action=edit-agreement`}
                      >
                        <span>{uiT("Procurement terms", "采购约定")}</span>
                      </Link>
                    </Button>
                  )}
                  {!legacyAdapter && needsKey && <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={busy}
                    onClick={event => openEditEndpointDialog(connection, event.currentTarget)}
                  >
                    <Pencil size={14} aria-hidden="true" />
                    <span>{uiT("Edit endpoint", "修改接口地址")}</span>
                  </Button>}
                  {(!needsKey || connection.enabled) && (
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button type="button" variant="ghost" size="icon-sm" disabled={busy}
                          aria-label={uiF("Actions for {0}", [connection.name])}
                          onClick={event => { rateLimitTriggerRef.current = event.currentTarget; credentialTrigger.current = event.currentTarget; }}
                          onFocus={event => { rateLimitTriggerRef.current = event.currentTarget; credentialTrigger.current = event.currentTarget; }}>
                          <IconDots aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        {isReady && !legacyAdapter && <DropdownMenuItem onSelect={() => openVerifyDialog(connection, rateLimitTriggerRef.current)}>
                          {uiT("Verify models", "核验可用模型")}
                        </DropdownMenuItem>}
                        {!needsKey && <DropdownMenuItem onSelect={() => setRateLimitTarget(connection)}>
                          {uiT("Limits & health", "限流与健康")}
                        </DropdownMenuItem>}
                        {!needsKey && <DropdownMenuItem onSelect={() => openEditKeyDialog(connection, rateLimitTriggerRef.current)}>
                          {uiT("Edit key")}
                        </DropdownMenuItem>}
                        {!needsKey && <DropdownMenuItem onSelect={() => openEditEndpointDialog(connection, rateLimitTriggerRef.current)}>
                          {uiT("Edit endpoint", "修改接口地址")}
                        </DropdownMenuItem>}
                        {isReady && <DropdownMenuItem onSelect={() => { setError(''); setDisableTarget(connection); }}>
                          {uiT("Disable", "停用")}
                        </DropdownMenuItem>}
                        {connection.has_credential && <DropdownMenuItem variant="destructive" onSelect={() => { setError(''); setDisconnectTarget(connection); }}>
                          {uiT("Disconnect")}
                        </DropdownMenuItem>}
                      </DropdownMenuContent>
                    </DropdownMenu>
                  )}
                </div>
              </div>

              {needsKey && (
                <p className="text-sm text-muted-foreground" role="status">
                  {legacyAdapter ? uiT("This saved connection uses another Provider’s API format. Use the Provider preset to configure a new key.", "这条历史连接使用其他供应商的 API 格式。请通过当前供应商预设配置新密钥。") : uiT("API key not configured for this connection. Enter an API key to enable it.", "此连接尚未配置 API 密钥，请填写 API 密钥以启用。")}
                </p>
              )}
              {!needsKey && isReady && (isolatedModels.length > 0 || isUpstreamIsolated) && (
                <div
                  className="rounded-lg border border-destructive/30 bg-destructive/5 px-3.5 py-2.5 text-xs space-y-1.5"
                  data-testid={`connection-isolated-notice-${connection.id}`}
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="font-medium text-foreground">
                      {isCoolingDown
                        ? isCooldownAwaitingVerification
                          ? uiT(
                              'This key is isolated after upstream failures and requires fresh execution evidence to recover.',
                              '此密钥因上游失败处于隔离状态，等待新的有效执行证据后方可恢复。',
                            )
                          : uiT(
                              'This key is temporarily isolated due to upstream failures or Retry-After wait.',
                              '此密钥因上游故障或 Retry-After 等待暂时隔离。',
                            )
                        : uiF(
                            '{0} enabled and priced model(s) isolated by upstream refusal or rate limit (re-pricing is not required).',
                            [effectiveIsolatedCount],
                          )}
                    </span>
                    <Button
                      type="button"
                      size="xs"
                      variant="outline"
                      onClick={event => {
                        rateLimitTriggerRef.current = event.currentTarget;
                        setRateLimitTarget(connection);
                      }}
                    >
                      {uiT('Inspect & verify', '查看原因与复查')}
                    </Button>
                  </div>
                  {isolatedModels.length > 0 && (
                    <p className="font-mono text-muted-foreground break-all">
                      {isolatedModels.slice(0, 6).map(r => r.upstream_model || r.model_alias).join(' · ')}
                      {isolatedModels.length > 6 ? ` (+${isolatedModels.length - 6})` : ''}
                    </p>
                  )}
                </div>
              )}
              {!needsKey && pendingModels.length > 0 && (
                <div className="rounded-lg border border-border/60 bg-muted/20 px-3.5 py-2.5 text-xs space-y-1.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="font-medium text-foreground">
                      {uiF('Discovered {0} model(s) awaiting pricing or verification (not callable yet)', [pendingModels.length])}
                    </span>
                    {(providerSlug || providerId) && (
                      <Button asChild size="xs" variant="outline">
                        <Link
                          to={`/admin/providers/${encodeURIComponent(providerSlug ?? providerId ?? '')}/models?vendor=${encodeURIComponent(connection.id)}&action=edit-agreement`}
                        >
                          {uiT('Set procurement terms', '补充采购约定')}
                        </Link>
                      </Button>
                    )}
                  </div>
                  <p className="font-mono text-muted-foreground break-all">
                    {pendingModels.slice(0, 6).map(r => r.upstream_model || r.model_alias).join(' · ')}
                    {pendingModels.length > 6 ? ` (+${pendingModels.length - 6})` : ''}
                  </p>
                </div>
              )}
            </li>
          );
        })}
      </ul>
      </>
    )}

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
          <DialogTitle>{uiT("Rate limit, cooldown & model health", "限流、冷却与模型健康")}</DialogTitle>
          <DialogDescription>
            {rateLimitTarget?.name} · <span className="font-mono">{rateLimitTarget?.api_base}</span>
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
            {providerSlug ?? reconnectingConnection?.name} · {uiT("Credential destination", "密钥发送至")} <span className="font-mono break-all">{reconnectingConnection?.api_base}</span>
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={event => void submitReconnect(event)} className="space-y-4">
              {budgetFields(busy)}
          <div className="space-y-2">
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

    {/* Dedicated Edit key modal (strictly key name + optional key replacement) */}
    <Dialog open={editMode === 'key' && Boolean(activeConnection)} onOpenChange={open => { if (!open) closeEditDialog(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        {activeConnection && (
          <>
            <DialogHeader>
              <DialogTitle>{uiT("Edit key")}</DialogTitle>
              <DialogDescription>
                {uiT(providerAdapterApiLabels[activeConnection.adapter])} · <span className="font-mono break-all">{activeConnection.api_base}</span>
              </DialogDescription>
            </DialogHeader>
            <form onSubmit={event => void submitEditKey(event)} className="space-y-4">
              <div className="space-y-2">
                <Label htmlFor="edit-key-name">{uiT("API key name")}</Label>
                <Input
                  id="edit-key-name"
                  value={editKeyName}
                  onChange={event => setEditKeyName(event.target.value)}
                  maxLength={100}
                  autoComplete="off"
                  required
                  disabled={busy}
                />
              </div>
              <div className="space-y-2">
                <Label htmlFor="edit-key-secret">{uiT("Replace provider API key (optional)")}</Label>
                <Input
                  id="edit-key-secret"
                  type="password"
                  autoFocus
                  autoComplete="new-password"
                  spellCheck={false}
                  value={editKeySecret}
                  onChange={event => setEditKeySecret(event.target.value)}
                  placeholder={uiT("Leave blank to keep the current credential")}
                  disabled={busy}
                />
                    <QwenTokenPlanKeyHint apiKey={editKeySecret} apiBase={activeConnection.api_base} integrationOrPresetId={resolvedBrand} />
                {editKeySecret.trim().length > 0 && (
                  <p className="text-xs text-muted-foreground">
                    {uiT(
                      "The new key will be staged and verified before switching over. Current serving routes, active offers, and any upstream health or Retry-After isolation stay unchanged until the candidate key passes verification.",
                      "新密钥会先在后台完成候选验证后再切换生效；在通过实测验证前，现有路由、生效报价及上游健康或 Retry-After 隔离状态保持不变，不会自动清空标记。",
                    )}
                  </p>
                )}
              </div>
              {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
              <DialogFooter>
                <Button type="button" variant="outline" disabled={busy} onClick={closeEditDialog}>{uiT("Cancel")}</Button>
                <Button type="submit" disabled={busy || !editKeyName.trim() || editKeyUnchanged}>
                  {busy ? uiT("Saving…") : uiT("Save changes")}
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
                  placeholder={activeConnection.adapter === 'ark' ? 'https://fastrouter.wecitytech.com/doubao/api/v3' : defaultApiBase(activeConnection.adapter)}
                  disabled={busy}
                />
                <p className="text-xs text-muted-foreground">
                  {uiT(
                    "Changing the API base URL invalidates active commercial offers and requires re-authorization.",
                    "修改接口地址将使当前生效的商业报价失效，保存后需重新授权。",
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
      <DialogContent className={providerId && !quickAddCustomMode ? "sm:max-w-md" : "sm:max-w-2xl"} onCloseAutoFocus={restoreCredentialFocus}>
        <DialogHeader>
          <DialogTitle>{providerId ? uiT("Add API key", "添加密钥") : uiT("Add provider")}</DialogTitle>
          <DialogDescription>
            {providerId && !quickAddCustomMode
              ? uiT(`Duplicate keys automatically locate the existing record. Platform pays verification cost, up to ${capLabel} this run.`, `同一把密钥会自动定位到已有记录。由平台支付验证费用，本次最多 ${capLabel}。`)
              : uiT(`Save and verify models for up to ${capLabel}. No prices will be published.`, `保存后验证模型，平台最多支付 ${capLabel}。不会发布售价。`)}
          </DialogDescription>
        </DialogHeader>
        {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
        {addingConnection ? (
          providerId && !quickAddCustomMode && (resolvedBrand || connections.length > 0) ? (
            <form onSubmit={event => void submitQuickAddKey(event)} className="space-y-4">
              {budgetFields(busy)}
              <div className="grid gap-2">
                <Label htmlFor="quick-add-provider-key">{uiT("API key", "密钥")}</Label>
                <Input
                  id="quick-add-provider-key"
                  type="password"
                  required
                  autoFocus
                  autoComplete="new-password"
                  spellCheck={false}
                  disabled={busy}
                  value={quickAddSecret}
                  onChange={event => setQuickAddSecret(event.target.value)}
                  placeholder={uiT("Paste a provider key")}
                />
                <QwenTokenPlanKeyHint apiKey={quickAddSecret} apiBase={connections[0]?.api_base} integrationOrPresetId={resolvedBrand} />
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
              <DialogFooter className="flex-wrap justify-between gap-2">
                <Button type="button" variant="ghost" size="sm" disabled={busy} onClick={() => setQuickAddCustomMode(true)}>
                  {uiT("Custom endpoint…", "自定义地址…")}
                </Button>
                <div className="flex gap-2">
                  <Button type="button" variant="outline" disabled={busy} onClick={() => setAddingConnection(false)}>{uiT("Cancel")}</Button>
                  <Button type="submit" disabled={busy || !quickAddSecret.trim()}>
                    {busy ? uiT("Saving…") : uiT("Confirm add", "确认添加")}
                  </Button>
                </div>
              </DialogFooter>
            </form>
          ) : (
            <ProviderEditor
              key="new-vendor"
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
          <DialogTitle>{uiT("Re-verify & resume API key", "重新验证并恢复密钥")}</DialogTitle>
          <DialogDescription>
            {uiT(
              `Re-checks upstream access, models, pricing, and availability before restoring traffic (platform pays verification cost, up to ${capLabel} this run). Stays paused if any check fails.`,
              `恢复前会重新核验上游访问、模型、报价与可用性（由平台支付验证费用，本次最多 ${capLabel}）；任一环节未通过则继续保持停用与隔离。`,
            )}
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
          <div className="space-y-2 rounded-[var(--radius-panel)] border border-border/70 p-3.5 text-sm">
            <div className="flex items-start gap-2.5">
              <Checkbox
                id="resume-auto-publish-retail"
                checked={resumeAutoPublishRetail}
                disabled={busy}
                onCheckedChange={checked => setResumeAutoPublishRetail(checked === true)}
                className="mt-0.5"
              />
              <div className="space-y-1">
                <Label htmlFor="resume-auto-publish-retail" className="leading-snug font-medium">
                  {uiT(
                    "Authorize publishing standard retail price for verified models with no existing price",
                    "同时授权为已核实成本且尚无标准售价的模型发布标准售价",
                  )}
                </Label>
                <p className="text-xs leading-relaxed text-muted-foreground">
                  {uiT(
                    "Applies only to models verified on this key in the platform settlement currency that do not yet have a standard selling price (using approved margin policy or verified cost). Never overwrites existing prices or grants access to all customers.",
                    "仅适用于本次核实通过、与平台结算币种一致且尚无现行标准售价的模型（按已批准毛利规则或核定成本原价发布）；不会覆盖已有售价，也不会自动授予全体客户调用权限。",
                  )}
                </p>
              </div>
            </div>
          </div>
        )}
        {resumeJob && (
          <div className="space-y-2 rounded-[var(--radius-panel)] border border-border/70 p-3.5 text-sm" role="status">
            {['queued', 'running'].includes(resumeJob.status) && (
              <p>{uiT("Running durable re-verification in the background… This key stays paused until verification passes.", "正在后台持久执行重新验证… 验证通过前该密钥保持停用与隔离。")}</p>
            )}
            {resumeJob.status === 'succeeded' && resumeJob.ready_count > 0 && (
              <div className="space-y-1">
                <p className="font-medium text-emerald-700 dark:text-emerald-400">
                  {uiF("Re-verified and resumed · {0} model(s) ready.", [resumeJob.ready_count])}
                </p>
                <p className="text-xs text-muted-foreground">
                  {uiT("No live traffic requests have been served since recovery yet.", "恢复后尚未承接首笔实际请求。")}
                </p>
              </div>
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
                    to={`/admin/providers/${encodeURIComponent(providerSlug ?? providerId ?? '')}/models?vendor=${encodeURIComponent(resumeTarget.id)}&action=edit-agreement`}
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
                <div className="space-y-1.5 rounded-[var(--radius-panel)] border border-border/70 px-3.5 py-3 text-xs leading-relaxed text-muted-foreground">
                  {budgetFields(busy)}
                  <p>{uiT(`Platform pays verification cost, up to ${capLabel} this run.`, `由平台支付验证费用，本次最多 ${capLabel}。`)}</p>
                  <p>
                    {uiT(
                      "Publishes verified models without a selling price at purchase cost; existing prices and customer access stay unchanged.",
                      "为已验证且没有售价的模型按采购价发布，不改变已有售价或客户权限。",
                    )}
                  </p>
                </div>
                <details>
                  <summary className="cursor-pointer text-sm text-muted-foreground">
                    {uiT("Verification details", "详细条件")}
                  </summary>
                  <ul className="mt-2 list-disc space-y-1 pl-4 text-xs leading-relaxed text-muted-foreground">
                    <li>
                      {uiT(
                        "Uses the saved API key to check official pricing and test only models with verified rates and verifiable token limits.",
                        "复用已保存密钥核对官方报价，仅对有核实价格且可约束用量的模型执行验证。",
                      )}
                    </li>
                    <li>
                      {uiT(
                        "Initial selling prices apply only to verified models in the matching platform currency with no existing selling price, block below-cost conflicts, never grant access to all customers, and record an audit trail.",
                        "标准售价仅适用于同币种、已验证且尚无现行售价的模型，自动阻断低于成本冲突，不向全体客户自动授权，并保留审计记录。",
                      )}
                    </li>
                  </ul>
                </details>
                {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
                <DialogFooter className="flex-wrap gap-2">
                  <Button type="button" variant="outline" disabled={busy} onClick={closeEditDialog}>{uiT("Cancel")}</Button>
                  <Button type="button" variant="outline" disabled={busy} onClick={() => void startCredentialVerification(activeConnection, false)}>
                    {busy ? uiT("Starting verification…", "正在启动验证…") : uiT("Verify only", "仅验证，不发布售价")}
                  </Button>
                  <Button type="button" disabled={busy} onClick={() => void startCredentialVerification(activeConnection, true)}>
                    {busy ? uiT("Starting verification…", "正在启动验证…") : uiT("Verify & publish prices", "验证并发布售价")}
                  </Button>
                </DialogFooter>
              </div>
            ) : (
              <div className="space-y-4">
                <div className="space-y-1.5 rounded-[var(--radius-panel)] border border-border/70 p-3.5 text-sm" role="status">
                  <p className="font-medium">
                    {uiF("Discovered {0} · priced {1} · live-verified {2} · ready {3}", [
                      verifyJob.discovered_count,
                      verifyJob.priced_count,
                      verifyJob.verified_count,
                      verifyJob.ready_count,
                    ])}
                  </p>
                  {['queued', 'running'].includes(verifyJob.status) && (
                    <p className="text-xs text-muted-foreground">
                      {uiT("Verification is running durably in the background; closing this window will not interrupt it.", "核验正在后台持久执行，关闭弹窗不会中断当前进度。")}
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

              {!rotateJob ? (
                <form
                  onSubmit={event => {
                    event.preventDefault();
                    if (!editKeySecret.trim()) return;
                    void startCandidateRotation(activeConnection, editKeySecret.trim());
                  }}
                  className="space-y-4"
                >
                  <div className="space-y-2">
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
                    {budgetFields(busy)}
                    <QwenTokenPlanKeyHint apiKey={editKeySecret} apiBase={activeConnection.api_base} integrationOrPresetId={resolvedBrand} />
                    <p className="text-xs leading-relaxed text-muted-foreground">
                      {uiT(
                        `Niu verifies the replacement key with a bounded probe (up to ${capLabel}, paid by platform) BEFORE switching. Your current key stays in service if verification fails.`,
                        `牛元会在切换前对新密钥执行受限实测验证（上限 ${capLabel}，由平台承担）。若验证失败，当前生效密钥不受影响并继续提供服务。`,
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
                  <div className="space-y-2 rounded-[var(--radius-panel)] border border-border/70 p-3.5 text-sm" role="status">
                    {['queued', 'running'].includes(rotateJob.status) && (
                      <p>{uiT("Verifying candidate API key in the background… Your active key remains in service.", "正在后台核验候选密钥… 当前密钥持续提供服务。")}</p>
                    )}
                    {rotateJob.status === 'succeeded' && (
                      <p>{uiT("Candidate verified and switched into service. Active commercial offers were preserved.", "候选密钥已核验并切换生效，有效商业报价已自动保留。")}</p>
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
                        <p className="text-xs text-muted-foreground">{uiT('The current key stays active until you confirm.', '确认切换前，原密钥继续提供服务。')}</p>
                        {lostModels.length > 0 && (
                          <div className="space-y-1 text-xs">
                            <p className="font-medium">{uiT("Models not verified on the new key:", "新密钥未能覆盖的模型：")}</p>
                            <ul className="list-disc pl-4 font-mono">
                              {lostModels.map(m => <li key={m}>{m}</li>)}
                            </ul>
                          </div>
                        )}
                        {unprovenOffers.length > 0 && (
                          <div className="flex items-start gap-2 pt-1">
                            <Checkbox
                              id="allow-unproven-deactivation"
                              checked={allowUnprovenDeactivation}
                              onCheckedChange={checked => setAllowUnprovenDeactivation(checked === true)}
                              disabled={busy}
                              className="mt-0.5"
                            />
                            <Label htmlFor="allow-unproven-deactivation" className="cursor-pointer text-xs leading-snug">
                              {uiT(
                                "Deactivate private contract offers whose procurement account differs from the previous key.",
                                "新密钥的采购账户尚未核实。切换后将停用以下报价，需要重新确认成本才能恢复服务。",
                              )}
                              <span className="block break-all">{unprovenOffers.join(' · ')}</span>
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
                          disabled={busy || (unprovenOffers.length > 0 && !allowUnprovenDeactivation)}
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
            {pauseImpact ? (
              pauseImpact.models_losing_all_coverage > 0
                ? uiF("{0} active model(s) will lose all coverage if this key is paused ({1} total affected). The stored API key is kept and can be re-enabled anytime.", [pauseImpact.models_losing_all_coverage, pauseImpact.affected_model_count])
                : pauseImpact.affected_model_count > 0
                  ? uiF("All {0} affected model(s) still have healthy backup keys that will continue serving traffic. The stored API key is kept and can be re-enabled anytime.", [pauseImpact.affected_model_count])
                  : uiT("No active models currently depend on this key. The stored API key is kept and can be re-enabled anytime.", "当前没有启用中的模型依赖此密钥。暂停后会保留密钥，随时可重新启用。")
            ) : disableRemaining > 0
              ? uiF("Other enabled API keys on this endpoint ({0} remaining) will continue serving traffic automatically. The stored API key is kept and can be re-enabled anytime.", [disableRemaining])
              : uiT("This is the last enabled key for this endpoint. Models using it will stop receiving new requests until another key is enabled. The stored API key is kept and can be re-enabled anytime.", "这是此接口地址的最后一个已启用密钥。停用后相关模型将暂停接收新请求，密钥会保留并可随时重新启用。")}
          </DialogDescription>
        </DialogHeader>
        {disableTarget?.rotation_pending && <p className="text-sm">{uiT('Pausing also cancels the pending key replacement.', '暂停也会取消待处理的密钥替换。')}</p>}
        {pauseImpactLoading && (
          <p className="text-xs text-muted-foreground" role="status">{uiT("Checking affected models…", "正在核对受影响模型…")}</p>
        )}
        {pauseImpact && pauseImpact.affected_models.length > 0 && (
          <ul className="max-h-40 space-y-1 overflow-y-auto rounded-[var(--radius-panel)] border border-border/70 p-3 text-xs">
            {pauseImpact.affected_models.map(item => (
              <li key={item.alias} className="flex items-center justify-between gap-2">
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
        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={() => setDisableTarget(null)}>{uiT("Cancel")}</Button>
          <Button type="button" variant="destructive" disabled={busy} onClick={() => disableTarget && void confirmDisable(disableTarget)}>{busy ? uiT("Saving…") : uiT("Disable", "停用")}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    {/* Disconnect & erase confirmation modal */}
    <Dialog open={Boolean(disconnectTarget)} onOpenChange={open => { if (!open && !busy) setDisconnectTarget(null); }}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{uiT("Disconnect this Provider connection?")}</DialogTitle>
          <DialogDescription>
            {disconnectRemaining > 0
              ? uiF("Other enabled API keys on this endpoint ({0} remaining) will continue serving traffic automatically. This key's stored credential will be erased while requests, billing, incidents, and audit history are retained.", [disconnectRemaining])
              : uiT("New requests stop immediately, all model bindings are disabled and the stored credential is erased. In-flight requests may finish. Requests, billing, incidents and audit history are retained.")}
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={() => setDisconnectTarget(null)}>{uiT("Cancel")}</Button>
          <Button type="button" variant="destructive" disabled={busy} onClick={() => void retireConnection()}>{busy ? uiT("Disconnecting…") : uiT("Disconnect")}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </section>;
}
