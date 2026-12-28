import { SpendingReview, useSpendingReview } from './spending';
import { PolicyLinks } from '@/features/policies/policies';
import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useLocation, useNavigate, useSearchParams } from 'react-router';
import {
  IconAlertTriangle as AlertTriangle,
  IconCheck as Check,
  IconChevronDown,
  IconSelector as ChevronsUpDown,
  IconExternalLink as ExternalLink,
  IconLanguage,
  IconLoader2,
  IconRefresh as RefreshCw,
  IconShieldCheck as ShieldCheck,
  IconSparkles as Sparkles,
  IconUserCog as UserRoundCog,
  IconX,
} from '@tabler/icons-react';
import { canManagePlatform, useDashboardContext } from '@/shell/dashboard-context';
import { organizationDisplayName, resolveWorkspacePathSegment, workspacePathSegment } from '@/shell/workspace-route';
import { authJourneyHref } from '@/shell/login-return';
import { useBranding } from '@/shell/branding';
import { useLocale, type Locale } from '@/shell/ui-locale';
import ThemeMenu from '@/shell/ThemeMenu';
import NiuBrand from '@/components/NiuBrand';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { TooltipProvider } from '@/components/ui/tooltip';
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import { WorkspaceFundingBanner } from '@/components/WorkspaceFundingBanner';
import { catalogTitle } from '@/lib/providers';
import { money } from '@/lib/money';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { cachedGet, request } from '@/lib/api-client';

type Grant = { client_name: string; state: string; capabilities?: string[]; task?: string | null };
type ModelScopeMode = 'all' | 'specific';
const ALL_PROTOCOLS = ['chat', 'responses', 'messages', 'content', 'decisions', 'embeddings', 'video'];
const DEFAULT_PROTOCOLS = ['chat', 'responses', 'messages', 'content', 'embeddings'];
class RequestLoadError extends Error {}

type ApprovedSummary = {
  payer: string;
  clientName: string;
  workspaceName: string;
  ttlLabel: string;
  invocationAllowed: boolean;
  modelScopeMode: ModelScopeMode;
  models: string[];
  protocols: string[];
  capabilities: string[];
};

type TtlOption = {
  value: string;
  seconds: number | null;
  en: string;
  zh: string;
};

const DEFAULT_TTL_SECONDS = 2_592_000; // 30 days
const TTL_OPTIONS: readonly TtlOption[] = [
  { value: '3600', seconds: 3600, en: '1 hour', zh: '1 小时' },
  { value: '86400', seconds: 86400, en: '24 hours', zh: '24 小时' },
  { value: '604800', seconds: 604800, en: '7 days', zh: '7 天' },
  { value: '2592000', seconds: 2_592_000, en: '30 days', zh: '30 天' },
  { value: '7776000', seconds: 7_776_000, en: '90 days', zh: '90 天' },
  { value: '31536000', seconds: 31_536_000, en: '365 days', zh: '365 天' },
  { value: 'never', seconds: null, en: 'No expiration (until revoked)', zh: '永不过期（直至手动撤销）' },
];

type WorkspaceModelSummary =
  | { status: 'loading' }
  | { status: 'ready'; count: number }
  | { status: 'error' };

type OrgBalanceAccount = {
  currency: string;
  available_nanos: string;
  balance_nanos?: string;
  unlimited_credit?: boolean;
};

type OrgBalanceSummary =
  | { status: 'ready'; kind: 'unfunded' | 'unlimited' | 'amount'; amount?: string; currency?: string; funded: boolean }
  | { status: 'unavailable' };

type BlockerAction = {
  label: string;
  onClick?: () => void;
  href?: string;
  external?: boolean;
  icon?: 'external' | 'refresh';
  variant?: 'default' | 'outline' | 'secondary';
};

type BlockerItem = {
  id: string;
  testId?: string;
  message: string;
  actions?: BlockerAction[];
};

export default function ConnectAgent() {
  const context = useDashboardContext();
  const { settings, logo } = useBranding();
  const { currency: platformCurrency } = usePlatformCurrency();
  const { locale, setLocale, t } = useLocale();
  const location = useLocation();
  const navigate = useNavigate();
  const [query, setQuery] = useSearchParams();
  const code = (query.get('code') ?? '').replace(/[^0-9A-Za-z]/g, '').toUpperCase();
  const workspaceHint = (query.get('workspace') ?? '').trim();

  const workspaceTriggerRef = useRef<HTMLButtonElement | null>(null);
  const modelTriggerRef = useRef<HTMLButtonElement | null>(null);

  const [manualCode, setManualCode] = useState('');
  const [grant, setGrant] = useState<Grant | null>(null);
  const [oauthRedirectTo, setOauthRedirectTo] = useState<string | null>(null);
  const [workspaceId, setWorkspaceId] = useState('');
  const [confirmedReview, setConfirmedReview] = useState('');
  const [invocationAllowed, setInvocationAllowed] = useState(false);
  const [modelScopeMode, setModelScopeMode] = useState<ModelScopeMode>('specific');
  const [invocationProtocols, setInvocationProtocols] = useState<string[]>(DEFAULT_PROTOCOLS);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [selectedModels, setSelectedModels] = useState<string[]>([]);
  const [ttlSeconds, setTtlSeconds] = useState<number | null>(DEFAULT_TTL_SECONDS);
  const [approvedCapabilities, setApprovedCapabilities] = useState<string[]>([]);
  const [approvedSummary, setApprovedSummary] = useState<ApprovedSummary | null>(null);
  const [catalog, setCatalog] = useState<{ scope: string; status: 'idle' | 'loading' | 'ready' | 'error'; models: string[] }>({
    scope: '',
    status: 'idle',
    models: [],
  });
  const [workspaceModelCounts, setWorkspaceModelCounts] = useState<Record<string, WorkspaceModelSummary>>({});
  const [orgBalances, setOrgBalances] = useState<Record<string, OrgBalanceSummary>>({});
  const [modelRetry, setModelRetry] = useState(0);
  const [modelQuery, setModelQuery] = useState('');
  const [pending, setPending] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const grantRequestRef = useRef<AbortController | null>(null);
  const tRef = useRef(t);
  tRef.current = t;

  const validCode = /^[0-9A-F]{12}$/.test(code);
  const capabilityLabels: Record<string, string> = {
    'pools:read': t('Read workspace model routing', '读取工作空间模型路由'),
    'pools:write': t('Create and change workspace model routing', '创建和修改工作空间模型路由'),
    'events:read': t('Read workspace event subscriptions and delivery status', '读取工作空间事件订阅与投递状态'),
    'events:write': t('Create and change workspace event subscriptions', '创建和修改工作空间事件订阅'),
    'evaluations:read': t('Read workspace evaluation evidence', '读取工作空间评估证据'),
    'evaluations:write': t('Record workspace evaluation evidence', '记录工作空间评估证据'),
    'activity:read': t('Read workspace request activity and charges', '读取工作空间请求活动与费用'),
  };
  const unsupported = Boolean(grant?.capabilities?.some(capability => !capabilityLabels[capability]));
  const protocolLabels: Record<string, string> = {
    chat: t('Chat and images', '对话和生图'),
    responses: t('Responses', 'Responses'),
    messages: t('Messages', 'Messages'),
    content: t('GenerateContent', 'GenerateContent'),
    decisions: t('Structured decisions', '结构化决策'),
    embeddings: t('Embeddings', 'Embeddings'),
    video: t('Video', '视频'),
  };

  const workspace = context.workspaces.find(item => item.id === workspaceId);
  const isPlatformAdmin = canManagePlatform(context.session);
  const modelScope = workspace?.id
    ? JSON.stringify([context.token, code, workspace.organization_id, workspace.id, modelRetry])
    : '';
  const spending = useSpendingReview(
    context.token, modelScope, grant?.state === 'pending' && invocationAllowed ? workspace?.id : undefined, modelRetry,
  );
  const payer = organizationDisplayName(workspace?.organization_name);
  const review = JSON.stringify([
    code, workspace?.id, workspace?.organization_id, payer, ttlSeconds,
    invocationAllowed, modelScopeMode, selectedModels, invocationProtocols, approvedCapabilities,
    invocationAllowed ? spending : null,
  ]);
  const consent = confirmedReview === review;
  useEffect(() => {
    if (confirmedReview && confirmedReview !== review) setConfirmedReview('');
  }, [confirmedReview, review]);

  const catalogLoadedForScope = Boolean(modelScope) && catalog.scope === modelScope;
  const catalogReady = catalogLoadedForScope && catalog.status === 'ready';
  const catalogLoading = Boolean(workspace?.id) && (!catalogLoadedForScope || catalog.status === 'loading');
  const catalogError = catalogLoadedForScope && catalog.status === 'error';
  const noModelsAvailable = catalogReady && catalog.models.length === 0;
  const specificModelsMissing =
    invocationAllowed &&
    catalogReady &&
    catalog.models.length > 0 &&
    modelScopeMode === 'specific' &&
    (selectedModels.length === 0 || !selectedModels.every(model => catalog.models.includes(model)));
  const invocationReady =
    !invocationAllowed ||
    (Boolean(spending && payer) && invocationProtocols.length > 0 &&
      catalogReady &&
      catalog.models.length > 0 &&
      (modelScopeMode === 'all' ||
        (selectedModels.length > 0 && selectedModels.every(model => catalog.models.includes(model)))));

  const headers = { authorization: `Bearer ${context.token}`, 'content-type': 'application/json' };
  const workspaceModelsHref = workspace
    ? `/workspaces/${workspacePathSegment(workspace, context.workspaces)}/models`
    : '/models';
  const workspaceBillingHref = workspace
    ? `/workspaces/${workspacePathSegment(workspace, context.workspaces)}/billing`
    : '/settings/billing';
  const configureModelsHref = isPlatformAdmin ? '/admin/providers' : workspaceModelsHref;

  // Load authorization request metadata.
  const loadGrant = useCallback(() => {
    grantRequestRef.current?.abort();
    const controller = new AbortController();
    grantRequestRef.current = controller;
    setGrant(null);
    setError('');
    setLoading(true);
    setConfirmedReview('');
    setWorkspaceId('');
    setInvocationAllowed(false);
    setModelScopeMode('specific');
    setSelectedModels([]);
    setInvocationProtocols(DEFAULT_PROTOCOLS);
    setAdvancedOpen(false);
    setTtlSeconds(DEFAULT_TTL_SECONDS);
    setApprovedCapabilities([]);
    setApprovedSummary(null);
    if (!code) {
      setLoading(false);
      return;
    }
    if (!validCode) {
      setError(tRef.current('Enter the 12-character verification code supplied by your agent.', '请输入 Agent 提供的 12 位验证码。'));
      setLoading(false);
      return;
    }
    void fetch(`/api/v1/auth/agents/${code}`, {
      headers: { authorization: `Bearer ${context.token}` },
      signal: controller.signal,
    })
      .then(async response => {
        if (!response.ok) {
          throw new RequestLoadError(
            response.status === 401
              ? tRef.current('Sign in again to review this connection.', '请重新登录以审核连接。')
              : response.status === 404
                ? tRef.current('This request is unavailable or expired. Ask your agent to start again.', '请求不可用或已过期，请让 Agent 重新发起。')
                : tRef.current('Could not load the request. Try again.', '无法加载请求，请重试。'),
          );
        }
        return response.json();
      })
      .then(result => {
        if (!controller.signal.aborted) {
          setGrant(result.data);
          setApprovedCapabilities([]);
        }
      })
      .catch(cause => {
        if (!controller.signal.aborted) {
          setError(cause instanceof RequestLoadError ? cause.message : tRef.current('Could not load the request. Try again.', '无法加载请求，请重试。'));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
  }, [code, validCode, context.token, workspaceHint]);

  useEffect(() => {
    loadGrant();
    return () => grantRequestRef.current?.abort();
  }, [loadGrant]);

  // Upfront model availability probe for the currently selected workspace.
  useEffect(() => {
    const controller = new AbortController();
    setSelectedModels([]);
    setModelQuery('');
    if (!workspace?.id) {
      setCatalog({ scope: '', status: 'idle', models: [] });
      return () => controller.abort();
    }
    setCatalog({ scope: modelScope, status: 'loading', models: [] });
    setWorkspaceModelCounts(prev => ({ ...prev, [workspace.id]: { status: 'loading' } }));
    const params = new URLSearchParams({
      organization_id: workspace.organization_id,
      project_id: workspace.id,
    });
    void request<{ data: { id: string; callable?: boolean }[] }>(context.token, `/api/v1/models?${params}`, 'GET', undefined, controller.signal)
      .then(result => {
        if (
          !Array.isArray(result?.data) ||
          result.data.some(model => !model || typeof model.id !== 'string' || !model.id.trim() || model.id === '*')
        ) {
          throw new Error('Invalid model catalog');
        }
        const unique = [...new Set(result.data.filter(model => model.callable === true).map(model => model.id))].sort();
        if (!controller.signal.aborted) {
          setCatalog({ scope: modelScope, status: 'ready', models: unique });
          setWorkspaceModelCounts(prev => ({ ...prev, [workspace.id]: { status: 'ready', count: unique.length } }));
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) {
          setCatalog({ scope: modelScope, status: 'error', models: [] });
          setWorkspaceModelCounts(prev => ({ ...prev, [workspace.id]: { status: 'error' } }));
        }
      });
    return () => controller.abort();
  }, [modelScope, workspace?.id, workspace?.organization_id, context.token]);

  // Silently preflight model counts for sibling workspaces (up to 10).
  useEffect(() => {
    void modelRetry;
    if (grant?.state !== 'pending' || context.workspaces.length <= 1 || context.workspaces.length > 10) return;
    const controller = new AbortController();
    for (const item of context.workspaces) {
      if (item.id === workspaceId) continue;
      const params = new URLSearchParams({
        organization_id: item.organization_id,
        project_id: item.id,
      });
      void cachedGet<{ data: { id: string; callable?: boolean }[] }>(context.token, `/api/v1/models?${params}`, { signal: controller.signal, force: modelRetry > 0 })
        .then(result => {
          if (controller.signal.aborted || !Array.isArray(result?.data)) return;
          const validIds = result.data.filter(m => m?.callable === true && typeof m.id === 'string' && m.id.trim() && m.id !== '*');
          setWorkspaceModelCounts(prev => ({
            ...prev,
            [item.id]: { status: 'ready', count: new Set(validIds.map(m => m.id)).size },
          }));
        })
        .catch(() => {
          if (!controller.signal.aborted) {
            setWorkspaceModelCounts(prev => ({ ...prev, [item.id]: { status: 'error' } }));
          }
        });
    }
    return () => controller.abort();
  }, [grant?.state, context.workspaces, context.token, modelRetry, workspaceId]);

  // Silently preflight organization balances (deduped up to 10 orgs) so the workspace
  // picker surfaces funded vs unfunded status before approval.
  useEffect(() => {
    void modelRetry;
    if (grant?.state !== 'pending' || !context.token || context.workspaces.length === 0) return;
    const distinctOrgIds = [...new Set([
      workspace?.organization_id, ...context.workspaces.map(item => item.organization_id),
    ].filter((id): id is string => Boolean(id)))].slice(0, 10);
    if (distinctOrgIds.length === 0) return;
    const controller = new AbortController();
    for (const orgId of distinctOrgIds) {
      void cachedGet<{ data: OrgBalanceAccount[] }>(
        context.token,
        `/api/v1/organizations/${encodeURIComponent(orgId)}/billing/balance`,
        { signal: controller.signal, force: modelRetry > 0 },
      )
        .then(result => {
          if (controller.signal.aborted || !Array.isArray(result?.data)) return;
          const primary =
            (platformCurrency ? result.data.find(acct => acct.currency === platformCurrency) : undefined)
            ?? result.data[0]
            ?? null;
          if (!primary) {
            setOrgBalances(prev => ({
              ...prev,
              [orgId]: { status: 'ready', kind: 'unfunded', funded: false },
            }));
            return;
          }
          if (primary.unlimited_credit) {
            setOrgBalances(prev => ({
              ...prev,
              [orgId]: { status: 'ready', kind: 'unlimited', funded: true },
            }));
            return;
          }
          if (!/^-?\d+$/.test(primary.available_nanos)) {
            setOrgBalances(prev => ({ ...prev, [orgId]: { status: 'unavailable' } }));
            return;
          }
          const funded = BigInt(primary.available_nanos) > 0n;
          setOrgBalances(prev => ({
            ...prev,
            [orgId]: { status: 'ready', kind: 'amount', amount: primary.available_nanos, currency: primary.currency, funded },
          }));
        })
        .catch(() => {
          if (!controller.signal.aborted) {
            setOrgBalances(prev => ({ ...prev, [orgId]: { status: 'unavailable' } }));
          }
        });
    }
    return () => controller.abort();
  }, [grant?.state, context.workspaces, context.token, platformCurrency, modelRetry, workspace?.organization_id]);

  const formatBalanceLabel = (bal: Extract<OrgBalanceSummary, { status: 'ready' }>) => {
    if (bal.kind === 'unfunded') return t('Unfunded', '未入账');
    if (bal.kind === 'unlimited') return t('Unlimited credit', '无限授信');
    return money(bal.amount ?? '0', bal.currency ?? platformCurrency ?? 'USD');
  };

  const hintedWorkspace = workspaceHint
    ? resolveWorkspacePathSegment(workspaceHint, context.workspaces)
    : null;
  const requestedWorkspaceUnauthorized = Boolean(
    workspaceHint && context.session && !hintedWorkspace,
  );

  // Preselect hinted workspace ONLY if the signed-in user actually holds access to it.
  // NEVER fall back to another workspace when an explicit `?workspace=` hint is unauthorized!
  useEffect(() => {
    if (grant?.state !== 'pending' || workspaceId) return;
    if (workspaceHint) {
      if (hintedWorkspace) {
        setWorkspaceId(hintedWorkspace.id);
      }
      return;
    }
    if (context.workspaces.length === 1) {
      setWorkspaceId(context.workspaces[0].id);
    }
  }, [grant?.state, workspaceId, workspaceHint, hintedWorkspace, context.workspaces]);

  async function switchAccount() {
    const returnTo = `${location.pathname}${location.search}`;
    await context.signOut();
    navigate(authJourneyHref('/login', returnTo), { replace: true });
  }

  function submitManualCode(event: FormEvent) {
    event.preventDefault();
    const cleaned = manualCode.replace(/[^0-9A-Za-z]/g, '').toUpperCase();
    if (!cleaned) return;
    setQuery(workspaceHint ? { code: cleaned, workspace: workspaceHint } : { code: cleaned }, { replace: true });
  }

  async function decide(approve: boolean) {
    if (pending || !grant || grant.state !== 'pending' || (approve && (approvalBlocked || !consent))) return;
    setPending(true);
    setError('');
    try {
      const ttlOption = TTL_OPTIONS.find(item => item.seconds === ttlSeconds) ?? TTL_OPTIONS[3];
      const allowedModels =
        !invocationAllowed || modelScopeMode === 'all' ? ['*'] : selectedModels;
      const response = await fetch(`/api/v1/auth/agents/${code}`, {
        method: 'POST',
        headers,
        body: JSON.stringify(
          approve && workspace
            ? {
                approve: true,
                organization_id: workspace.organization_id,
                workspace_id: workspace.id,
                allowed_models: allowedModels,
                ttl_seconds: ttlSeconds,
                invocation_allowed: invocationAllowed,
                ...(invocationAllowed ? { invocation_protocols: invocationProtocols } : {}),
                capabilities: approvedCapabilities,
              }
            : { approve: false },
        ),
      });
      if (!response.ok) {
        throw new Error(
          t(
            'The decision was not confirmed. Reload the request before trying again.',
            '未能确认操作结果，请重新加载请求后再试。',
          ),
        );
      }
      let redirectTo: string | null = null;
      if (response.status === 200) {
        try {
          const payload = (await response.json()) as { redirect_to?: unknown };
          if (typeof payload?.redirect_to === 'string' && payload.redirect_to.trim()) {
            redirectTo = payload.redirect_to.trim();
          }
        } catch {
          // Non-JSON 200 response falls back to standard confirmation state.
        }
      }
      if (approve && workspace) {
        setApprovedSummary({
          payer,
          clientName: grant.client_name,
          workspaceName: workspace.name,
          ttlLabel: t(ttlOption.en, ttlOption.zh),
          invocationAllowed,
          modelScopeMode,
          models: invocationAllowed ? [...allowedModels] : [],
          protocols: invocationAllowed ? [...invocationProtocols] : [],
          capabilities: [...approvedCapabilities],
        });
      }
      setGrant({ ...grant, state: approve ? 'approved' : 'denied' });
      if (redirectTo) {
        setOauthRedirectTo(redirectTo);
        window.location.assign(redirectTo);
      }
    } catch {
      setError(t('The decision was not confirmed. Reload the request before trying again.', '未能确认操作结果，请重新加载请求后再试。'));
    } finally {
      setPending(false);
    }
  }

  const selectedTtlOption = TTL_OPTIONS.find(item => item.seconds === ttlSeconds) ?? TTL_OPTIONS[3];
  const terminal = grant && grant.state !== 'pending';
  const canApprove = context.session?.kind === 'operator' && context.session.permissions.write;

  const blockers: BlockerItem[] = [];
  if (requestedWorkspaceUnauthorized) {
    blockers.push({
      id: 'unauthorized-requested-workspace',
      testId: 'connect-unauthorized-workspace-alert',
      message: t(
        `Your current account is not an authorized member of workspace "/${workspaceHint}". Agent delegation must be approved by a member of that workspace — Niu will not switch to another billing workspace automatically.`,
        `当前登录账号不是工作空间「/${workspaceHint}」的有权成员。委托必须由该工作空间成员本人批准，牛元不会自动切换到您名下的其他付费工作空间。`,
      ),
      actions: [
        {
          label: t('Switch to workspace owner account', '切换为工作空间负责人账号'),
          onClick: () => void switchAccount(),
          variant: 'default',
        },
      ],
    });
  }
  if (grant && !terminal) {
    if (!canApprove) {
      blockers.push({
        id: 'permission',
        message: t(
          'Your current account cannot authorize agent connections for this workspace. Sign in with a workspace owner or admin account.',
          '当前账号没有管理该工作空间的授权权限，请切换为具有工作空间管理权限的账号。',
        ),
        actions: [
          {
            label: t('Switch account', '切换其他账号登录'),
            onClick: () => void switchAccount(),
            variant: 'default',
          },
        ],
      });
    } else if (context.workspaces.length === 0) {
      blockers.push({
        id: 'no-workspaces',
        message: t(
          'This account has no workspaces yet. Create a workspace or switch to another account.',
          '当前账号下还没有任何工作空间。请先创建工作空间，或切换其他账号登录。',
        ),
        actions: [
          {
            label: t('Open Dashboard', '前往控制台'),
            href: '/workspaces',
            external: true,
            icon: 'external',
            variant: 'default',
          },
          { label: t('Switch account', '切换其他账号登录'), onClick: () => void switchAccount(), variant: 'outline' },
        ],
      });
    } else if (!workspace) {
      blockers.push({
        id: 'workspace',
        message: t(
          'Select a workspace first so the agent knows which models and spending limits to use.',
          '请先选择要授权的工作空间。',
        ),
        actions: [
          {
            label: t('Choose workspace', '前往选择工作空间'),
            onClick: () => {
              workspaceTriggerRef.current?.scrollIntoView({ behavior: 'smooth', block: 'center' });
              workspaceTriggerRef.current?.focus();
            },
            variant: 'outline',
          },
        ],
      });
    }
    if (unsupported) {
      blockers.push({
        id: 'unsupported',
        message: t(
          'This request asks for an unrecognized permission and cannot be approved. Decline this request.',
          '此请求包含系统无法识别的权限，无法批准，请直接拒绝。',
        ),
      });
    }
    if (workspace && invocationAllowed) {
      if (spending === null || !payer) {
        blockers.push({
          id: 'spending-unavailable',
          message: t('Could not verify the payer or workspace limits. Retry or continue without model calls.', '无法核实付款方或工作空间限额。请重试或关闭模型调用。'),
          actions: [
            { label: t('Retry', '重试'), onClick: () => setModelRetry(value => value + 1), variant: 'outline' },
            { label: t('Continue without model calls', '暂不开启模型调用，继续授权'), onClick: () => setInvocationAllowed(false), variant: 'outline' },
          ],
        });
      }
      if (catalogLoading) {
        blockers.push({
          id: 'loading-models',
          message: t('Checking available models in this workspace…', '正在检测当前工作空间的可用模型…'),
        });
      } else if (catalogError) {
        blockers.push({
          id: 'catalog-error',
          message: t(
            'Could not load available models for this workspace. Retry, continue with discovery and management only, or switch account.',
            '无法加载当前工作空间的模型列表。你可以重新检测、暂不开启模型调用继续授权，或切换账号。',
          ),
          actions: [
            {
              label: t('Re-check models', '重新检测可用模型'),
              onClick: () => setModelRetry(value => value + 1),
              icon: 'refresh',
              variant: 'default',
            },
            {
              label: t('Continue without model calls', '暂不开启模型调用，继续授权'),
              onClick: () => setInvocationAllowed(false),
              variant: 'outline',
            },
            {
              label: t('Switch account', '切换其他账号登录'),
              onClick: () => void switchAccount(),
              variant: 'outline',
            },
          ],
        });
      } else if (noModelsAvailable) {
        blockers.push({
          id: 'no-models',
          testId: 'connect-no-models-alert',
          message: t(
            'This workspace has 0 available models, so model calls cannot be enabled yet. Configure models or Providers (opens in a new tab), re-check, switch account, or continue with discovery & management access only.',
            '当前工作空间暂无可用模型（0 个），暂无法开启模型调用。你可以先去配置模型/供应商（新标签页打开，不丢失当前进度）、重新检测、切换账号，或暂不开启模型调用继续授权。',
          ),
          actions: [
            {
              label: isPlatformAdmin ? t('Configure Providers', '去配置模型 / 供应商') : t('Open workspace models', '去查看工作空间模型'),
              href: configureModelsHref,
              external: true,
              icon: 'external',
              variant: 'default',
            },
            {
              label: t('Re-check available models', '重新检测可用模型'),
              onClick: () => setModelRetry(value => value + 1),
              icon: 'refresh',
              variant: 'outline',
            },
            {
              label: t('Continue without model calls', '暂不开启模型调用，继续授权'),
              onClick: () => setInvocationAllowed(false),
              variant: 'outline',
            },
            {
              label: t('Switch account', '切换其他账号登录'),
              onClick: () => void switchAccount(),
              variant: 'outline',
            },
          ],
        });
      } else if (specificModelsMissing) {
        blockers.push({
          id: 'specific-models',
          message: t(
            'Choose at least one model for this agent.',
            '请至少为此 Agent 选择一个模型。',
          ),
          actions: [
            {
              label: t('Choose models', '去选择模型'),
              onClick: () => {
                modelTriggerRef.current?.scrollIntoView({ behavior: 'smooth', block: 'center' });
                modelTriggerRef.current?.focus();
              },
              variant: 'outline',
            },
          ],
        });
      }
      if (invocationProtocols.length === 0) {
        blockers.push({
          id: 'protocols',
          message: t(
            'Select at least one model interface under Customize permissions, or disable model calls.',
            '请在“自定义权限”中至少选择一个模型接口，或关闭模型调用。',
          ),
          actions: [
            {
              label: t('Restore default interfaces', '恢复默认接口'),
              onClick: () => setInvocationProtocols(DEFAULT_PROTOCOLS),
              variant: 'outline',
            },
          ],
        });
      }
    }
  }

  const approvalBlocked = blockers.length > 0 || !workspace || !canApprove || unsupported || !invocationReady;
  const accountLabel =
    context.session?.profile?.email ||
    context.session?.profile?.name ||
    t('Your Niu account', '你的 Niu 账户');

  const workspaceCountLabel = (id: string) => {
    const info = workspaceModelCounts[id];
    if (!info || info.status === 'loading') return null;
    if (info.status === 'error') return t('Models unavailable', '模型检测失败');
    return info.count === 0
      ? t('0 models', '0 个模型')
      : info.count === 1
        ? t('1 model', '1 个模型')
        : t(`${info.count} models`, `${info.count} 个模型`);
  };

  return (
    <main className="dashboard-login">
      <header className="dashboard-login-topbar">
        <Link className="dashboard-login-brand" to="/" aria-label={t(`${settings.display_name} home`, `${settings.display_name} 首页`)}>
          {settings.display_name === 'Niu' && !settings.logo_data_url ? (
            <NiuBrand locale={locale} />
          ) : (
            <>
              <img src={logo} alt="" />
              <span>{settings.display_name}</span>
            </>
          )}
        </Link>
        <nav aria-label={t('Account and display options', '账户与显示选项')} className="dashboard-login-nav">
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button type="button" variant="ghost" size="sm" aria-label={t('Language', '语言')}>
                <IconLanguage size={16} aria-hidden="true" />
                <span className="max-sm:sr-only">{locale === 'zh-CN' ? '简体中文' : 'English'}</span>
                <IconChevronDown size={14} className="max-sm:hidden" aria-hidden="true" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuRadioGroup value={locale} onValueChange={value => setLocale(value as Locale)}>
                <DropdownMenuRadioItem value="en">English</DropdownMenuRadioItem>
                <DropdownMenuRadioItem value="zh-CN">简体中文</DropdownMenuRadioItem>
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>
          <TooltipProvider>
            <ThemeMenu context={context} side="bottom" />
          </TooltipProvider>
          {context.session && (
            <>
              <span className="mx-1 hidden h-4 w-px shrink-0 bg-border sm:block" aria-hidden="true" />
              <span
                className="hidden max-w-[190px] truncate px-1 text-xs text-muted-foreground md:inline"
                title={accountLabel}
              >
                {accountLabel}
              </span>
              <Button type="button" variant="ghost" size="sm" onClick={() => void switchAccount()}>
                <UserRoundCog className="hidden size-3.5 sm:inline-block" aria-hidden="true" />
                <span>{t('Switch account', '切换账号')}</span>
              </Button>
              <Button type="button" variant="ghost" size="sm" onClick={() => void context.signOut()}>
                {t('Sign out', '退出登录')}
              </Button>
            </>
          )}
        </nav>
      </header>

      <div className="dashboard-login-stage">
        <div className="w-full max-w-[600px] space-y-4">
          {grant && !terminal && workspace && (
            <WorkspaceFundingBanner
              organizationId={workspace.organization_id}
              billingHref={workspaceBillingHref}
              openInNewTab
            />
          )}

          <section
            className="overflow-hidden rounded-[20px] border border-border/70 bg-card shadow-[var(--shadow-subtle)]"
            aria-labelledby="connect-title"
          >
            {/* Unified panel header */}
            <header className="border-b border-border/70 px-6 py-5">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="min-w-0">
                  {grant && !terminal && (
                    <p className="text-xs font-medium text-muted-foreground">
                      {t('Connect your agent', '连接你的 Agent')}
                    </p>
                  )}
                  <h1
                    id="connect-title"
                    className={
                      grant && !terminal
                        ? 'mt-1 text-xl font-semibold tracking-tight text-foreground'
                        : 'text-xl font-semibold tracking-tight text-foreground'
                    }
                  >
                    {grant && !terminal ? (
                      <>
                        <span>{t('Authorize', '授权')}</span>{' '}
                        <bdi className="[overflow-wrap:anywhere]">{grant.client_name}</bdi>
                      </>
                    ) : (
                      t('Connect your agent', '连接你的 Agent')
                    )}
                  </h1>
                </div>
                {grant && !terminal && code && (
                  <Badge variant="outline" className="mt-0.5 shrink-0 font-mono text-xs tracking-wider">
                    {code.match(/.{1,4}/g)?.join('-')}
                  </Badge>
                )}
              </div>
              <p className="mt-1.5 text-sm leading-relaxed text-muted-foreground">
                {t(
                  'Approve scoped workspace access for your coding agent or MCP client. Revoke anytime in workspace API keys.',
                  '批准编码 Agent 或 MCP 客户端访问指定工作空间，签发的凭据可随时在工作空间 API 密钥页一键撤销。',
                )}
              </p>
            </header>

            {loading && (
              <div className="px-6 py-6">
                <FormSectionSkeleton fields={3} label={t('Loading connection request…', '正在加载连接请求…')} />
              </div>
            )}

            {!loading && !error && !grant && !code && (
              <div className="space-y-4 px-6 py-6 text-sm">
                {requestedWorkspaceUnauthorized && (
                  <Alert variant="destructive" data-testid="connect-unauthorized-workspace-alert">
                    <AlertTriangle className="size-4" aria-hidden="true" />
                    <AlertTitle>{t('Workspace authorization required', '需要目标工作空间成员权限')}</AlertTitle>
                    <AlertDescription className="space-y-3">
                      <p>
                        {t(
                          `Your current account is not an authorized member of workspace "/${workspaceHint}". Agent delegation must be approved by a member of that workspace — Niu will not switch to another billing workspace automatically.`,
                          `当前登录账号不是工作空间「/${workspaceHint}」的有权成员。委托必须由该工作空间成员本人批准，牛元不会自动切换到您名下的其他付费工作空间。`,
                        )}
                      </p>
                      <div>
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          className="bg-background/90 text-foreground hover:bg-background"
                          onClick={() => void switchAccount()}
                        >
                          {t('Switch to workspace owner account', '切换为工作空间负责人账号')}
                        </Button>
                      </div>
                    </AlertDescription>
                  </Alert>
                )}
                {hintedWorkspace && (
                  <div className="rounded-lg border border-border/60 bg-muted/35 px-3.5 py-2.5 text-xs">
                    <span className="text-muted-foreground">{t('Target workspace:', '目标工作空间：')}</span>{' '}
                    <span className="font-medium text-foreground">{hintedWorkspace.name}</span>{' '}
                    <span className="font-mono text-muted-foreground">(/{workspaceHint})</span>
                  </div>
                )}
                <p className="text-muted-foreground">
                  {t(
                    'Enter the 12-character verification code shown by your coding agent, or open the verification link it provided.',
                    '请输入编码 Agent 显示的 12 位验证码，或直接打开其提供的验证链接。',
                  )}
                </p>
                <form onSubmit={submitManualCode} className="grid gap-2">
                  <Label htmlFor="agent-verification-code">{t('Verification code', '验证码')}</Label>
                  <div className="flex flex-col gap-2 sm:flex-row">
                    <Input
                      id="agent-verification-code"
                      value={manualCode}
                      disabled={requestedWorkspaceUnauthorized}
                      onChange={event => setManualCode(event.target.value)}
                      placeholder={t('ABCD-1234-EF56', 'ABCD-1234-EF56')}
                      className="flex-1 font-mono uppercase"
                      maxLength={20}
                    />
                    <Button type="submit" disabled={requestedWorkspaceUnauthorized || !manualCode.trim()} className="sm:min-w-[112px]">
                      {t('Continue', '继续')}
                    </Button>
                  </div>
                </form>
              </div>
            )}

            {error && (
              <div className="space-y-5 px-6 py-6 text-sm">
                <Alert variant="destructive">
                  <AlertTriangle className="size-4" aria-hidden="true" />
                  <AlertTitle>{t('Connection request issue', '连接请求异常')}</AlertTitle>
                  <AlertDescription className="space-y-3">
                    <p>{t(error)}</p>
                    {validCode && (
                      <div>
                        <Button
                          variant="outline"
                          size="sm"
                          className="bg-background/90 text-foreground hover:bg-background"
                          disabled={pending}
                          onClick={loadGrant}
                        >
                          <RefreshCw className="size-3.5" aria-hidden="true" />
                          {t('Reload request', '重新加载请求')}
                        </Button>
                      </div>
                    )}
                  </AlertDescription>
                </Alert>

                {!grant && (
                  <form onSubmit={submitManualCode} className="grid gap-2">
                    <Label htmlFor="agent-verification-code">{t('Verification code', '验证码')}</Label>
                    <div className="flex flex-col gap-2 sm:flex-row">
                      <Input
                        id="agent-verification-code"
                        value={manualCode}
                        onChange={event => setManualCode(event.target.value)}
                        placeholder={t('ABCD-1234-EF56', 'ABCD-1234-EF56')}
                        className="flex-1 font-mono uppercase"
                        maxLength={20}
                      />
                      <Button type="submit" disabled={!manualCode.trim()} className="sm:min-w-[112px]">
                        {t('Continue', '继续')}
                      </Button>
                    </div>
                  </form>
                )}
              </div>
            )}

            {terminal && (
              <div role="status" className="divide-y divide-border/70">
                <div className="flex items-start gap-3 px-6 py-5">
                  <div className={grant.state === 'denied'
                    ? 'mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-full bg-muted text-muted-foreground'
                    : 'mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-full bg-primary/10 text-primary'}>
                    {grant.state === 'denied' ? <IconX className="size-4" aria-hidden="true" /> : <Check className="size-4" aria-hidden="true" />}
                  </div>
                  <div className="space-y-1">
                    <h2 className="text-base font-semibold">
                      {grant.state === 'denied' ? t('Connection declined', '已拒绝连接') : t('Authorization approved', '已批准授权')}
                    </h2>
                    <p className="text-sm leading-relaxed text-muted-foreground">
                      {grant.state === 'denied'
                        ? t('Your agent has not been granted access.', '尚未向 Agent 授予访问权限。')
                        : t(
                            'Return to your agent — it will receive the credential automatically and can verify connectivity immediately. You can revoke it anytime under API keys.',
                            '请返回你的 Agent，它将自动接收凭据并立即验证连通性。你随时可在 API 密钥页面撤销此凭据。',
                          )}
                    </p>
                  </div>
                </div>

                {grant.state === 'approved' && approvedSummary && (
                  <dl className="grid min-w-0 grid-cols-1 gap-x-6 gap-y-4 px-6 py-5 text-sm [overflow-wrap:anywhere] sm:grid-cols-2">
                    <div>
                      <dt className="text-xs text-muted-foreground">{t('Agent client', 'Agent 客户端')}</dt>
                      <dd className="mt-1 font-medium">{approvedSummary.clientName}</dd>
                    </div>
                    <div>
                      <dt className="text-xs text-muted-foreground">{t('Workspace', '工作空间')}</dt>
                      <dd className="mt-1 font-medium">{approvedSummary.workspaceName}</dd>
                    </div>
                    <div>
                      <dt className="text-xs text-muted-foreground">{t('Session duration', '授权有效期')}</dt>
                      <dd className="mt-1 font-medium">{approvedSummary.ttlLabel}</dd>
                    </div>
                    <div>
                      <dt className="text-xs text-muted-foreground">{t('Model calls', '模型调用')}</dt>
                      <dd className="mt-1 font-medium">
                        {!approvedSummary.invocationAllowed
                          ? t('Disabled (discovery & management only)', '已禁用（仅发现模型与管理）')
                          : approvedSummary.modelScopeMode === 'all'
                            ? t('All workspace models (updates automatically)', '工作空间全部模型（自动跟随更新）')
                            : approvedSummary.models.join(' · ')}
                      </dd>
                    </div>
                    {approvedSummary.invocationAllowed && (
                      <>
                        <div>
                          <dt className="text-xs text-muted-foreground">{t('Who pays', '付款方')}</dt>
                          <dd className="mt-1 font-medium">{approvedSummary.payer}</dd>
                        </div>
                        <div>
                          <dt className="text-xs text-muted-foreground">{t('Interfaces', '接口')}</dt>
                          <dd className="mt-1 font-medium">
                            {approvedSummary.protocols.map(protocol => protocolLabels[protocol]).join(' · ')}
                          </dd>
                        </div>
                      </>
                    )}
                    {approvedSummary.capabilities.length > 0 && (
                      <div className="sm:col-span-2">
                        <dt className="text-xs text-muted-foreground">{t('Approved management access', '已批准的管理权限')}</dt>
                        <dd className="mt-1.5 flex flex-wrap gap-1.5">
                          {approvedSummary.capabilities.map(capability => (
                            <Badge key={capability} variant="secondary" className="font-normal">
                              {capabilityLabels[capability] || capability}
                            </Badge>
                          ))}
                        </dd>
                      </div>
                    )}
                  </dl>
                )}

                {oauthRedirectTo && (
                  <div className="flex flex-wrap items-center justify-between gap-3 bg-muted/30 px-6 py-4 text-sm">
                    <span className="text-muted-foreground">
                      {t(
                        `Redirecting back to ${grant.client_name}…`,
                        `正在返回 ${grant.client_name}…`,
                      )}
                    </span>
                    <Button asChild size="sm">
                      <a href={oauthRedirectTo}>
                        {t(`Return to ${grant.client_name}`, `返回 ${grant.client_name}`)}
                      </a>
                    </Button>
                  </div>
                )}

                {grant.state === 'approved' && workspace && (
                  <div className="flex flex-wrap items-center justify-end gap-2 bg-muted/30 px-6 py-4">
                    <Button asChild variant="ghost" size="sm">
                      <Link to={workspaceModelsHref}>
                        {t('Open Models', '查看模型目录')}
                      </Link>
                    </Button>
                    <Button asChild variant="outline" size="sm">
                      <Link to={`/workspaces/${workspacePathSegment(workspace, context.workspaces)}/keys`}>
                        {t('Open API keys', '打开 API 密钥')}
                      </Link>
                    </Button>
                  </div>
                )}
              </div>
            )}

            {grant && !terminal && (
              <div className="divide-y divide-border/70">
                {/* 1. Balanced 2-column Workspace + Session duration row */}
                <div className="grid grid-cols-1 gap-4 px-6 py-5 sm:grid-cols-2">
                  <div className="grid content-start gap-2">
                    <div className="flex min-h-5 items-center justify-between gap-2">
                      <Label>{t('Workspace', '工作空间')}</Label>
                      {workspace && (
                        catalogLoading ? (
                          <span className="text-xs text-muted-foreground">{t('Checking…', '检测中…')}</span>
                        ) : catalogError ? (
                          <Badge variant="destructive" className="h-5 px-1.5 text-[11px]">
                            {t('Check failed', '检测失败')}
                          </Badge>
                        ) : noModelsAvailable ? (
                          <Badge variant="destructive" className="h-5 px-1.5 text-[11px]">
                            {t('0 models', '0 个模型')}
                          </Badge>
                        ) : (
                          <Badge variant="secondary" className="h-5 gap-1 px-1.5 text-[11px] font-medium">
                            <Sparkles className="size-3" aria-hidden="true" />
                            {catalog.models.length === 1
                              ? t('1 available model', '1 个可用模型')
                              : t(`${catalog.models.length} available models`, `${catalog.models.length} 个可用模型`)}
                          </Badge>
                        )
                      )}
                    </div>
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          ref={workspaceTriggerRef}
                          variant="outline"
                          className="h-9 w-full justify-between font-normal"
                          disabled={pending || !canApprove || context.workspaces.length === 0}
                        >
                          <span className="truncate">
                            {workspace?.name || t('Choose a workspace', '选择工作空间')}
                          </span>
                          <ChevronsUpDown className="size-4 shrink-0 opacity-60" aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="start" className="min-w-[var(--radix-dropdown-menu-trigger-width)] max-w-sm">
                        <DropdownMenuRadioGroup
                          value={workspaceId}
                          onValueChange={value => {
                            setWorkspaceId(value);
                            setConfirmedReview('');
                            setInvocationAllowed(false);
                            setModelScopeMode('specific');
                            setInvocationProtocols(DEFAULT_PROTOCOLS);
                            setApprovedCapabilities([]);
                          }}
                        >
                          {context.workspaces.map(item => {
                            const countText = workspaceCountLabel(item.id);
                            const bal = orgBalances[item.organization_id];
                            const hasMultipleOrgs = new Set(context.workspaces.map(w => w.organization_id)).size > 1;
                            const orgName = organizationDisplayName(item.organization_name);
                            return (
                              <DropdownMenuRadioItem key={item.id} value={item.id} className="items-start py-2">
                                <span className="flex min-w-0 flex-col gap-0.5 pr-4">
                                  <span className="truncate font-medium">
                                    {item.name}
                                    {hasMultipleOrgs && orgName && (
                                      <span className="ml-1.5 text-xs font-normal text-muted-foreground">
                                        {orgName}
                                      </span>
                                    )}
                                  </span>
                                  {(countText || bal?.status === 'ready') && (
                                    <span className="flex flex-wrap items-center gap-x-1.5 text-xs tabular-nums text-muted-foreground">
                                      {countText && <span>{countText}</span>}
                                      {countText && bal?.status === 'ready' && <span aria-hidden="true">·</span>}
                                      {bal?.status === 'ready' && (
                                        <span className={bal.funded ? 'text-muted-foreground' : 'text-destructive'}>
                                          {bal.funded
                                            ? formatBalanceLabel(bal)
                                            : `${formatBalanceLabel(bal)} (${t('Unfunded', '余额不足')})`}
                                        </span>
                                      )}
                                    </span>
                                  )}
                                </span>
                              </DropdownMenuRadioItem>
                            );
                          })}
                        </DropdownMenuRadioGroup>
                      </DropdownMenuContent>
                    </DropdownMenu>
                    {(() => {
                      const activeBalance = workspace ? orgBalances[workspace.organization_id] : undefined;
                      const otherFundedWorkspace =
                        activeBalance?.status === 'ready' && !activeBalance.funded
                          ? context.workspaces.find(
                              item =>
                                item.organization_id !== workspace?.organization_id
                                && orgBalances[item.organization_id]?.status === 'ready'
                                && (orgBalances[item.organization_id] as { status: 'ready'; funded: boolean }).funded,
                            )
                          : undefined;
                      return (
                        <div className="space-y-1 text-xs text-muted-foreground">
                          <p className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
                            <span>
                              {workspace?.organization_name
                                ? `${t('Organization', '组织')}: ${organizationDisplayName(workspace.organization_name)}`
                                : t('Scoped to one workspace only.', '仅限授权所选工作空间。')}
                            </span>
                            {activeBalance?.status === 'ready' && (
                              <span className={activeBalance.funded ? 'tabular-nums text-foreground/80' : 'tabular-nums text-destructive'}>
                                · {t('Balance', '余额')}: {formatBalanceLabel(activeBalance)}
                                {!activeBalance.funded && ` (${t('Unfunded', '余额不足')})`}
                              </span>
                            )}
                            {workspace && activeBalance?.status === 'ready' && !activeBalance.funded && (
                              <Link
                                to={workspaceBillingHref}
                                target="_blank"
                                rel="noopener noreferrer"
                                className="underline underline-offset-4 hover:text-foreground"
                              >
                                {t('Workspace billing', '工作空间账单')}
                              </Link>
                            )}
                          </p>
                          {otherFundedWorkspace && (
                            <p className="text-foreground/80">
                              {t(
                                `Workspace "${otherFundedWorkspace.name}" has available balance — you can switch above.`,
                                `工作空间「${otherFundedWorkspace.name}」已有可用余额，可在上方切换。`,
                              )}
                            </p>
                          )}
                        </div>
                      );
                    })()}
                  </div>

                  <div className="grid content-start gap-2">
                    <div className="flex min-h-5 items-center justify-between gap-2">
                      <Label>{t('Session duration', '授权有效期')}</Label>
                    </div>
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          variant="outline"
                          className="h-9 w-full justify-between font-normal"
                          disabled={pending || !canApprove}
                          aria-label={t('Session duration', '授权有效期')}
                        >
                          <span className="truncate">{t(selectedTtlOption.en, selectedTtlOption.zh)}</span>
                          <ChevronsUpDown className="size-4 shrink-0 opacity-60" aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="start" className="w-[var(--radix-dropdown-menu-trigger-width)]">
                        <DropdownMenuRadioGroup
                          value={selectedTtlOption.value}
                          onValueChange={value => {
                            const found = TTL_OPTIONS.find(option => option.value === value);
                            setTtlSeconds(found ? found.seconds : DEFAULT_TTL_SECONDS);
                          }}
                        >
                          {TTL_OPTIONS.map(option => (
                            <DropdownMenuRadioItem key={option.value} value={option.value}>
                              {t(option.en, option.zh)}
                            </DropdownMenuRadioItem>
                          ))}
                        </DropdownMenuRadioGroup>
                      </DropdownMenuContent>
                    </DropdownMenu>
                    <p className="text-xs text-muted-foreground">
                      {t('Revoke anytime from workspace API keys.', '可随时在工作空间 API 密钥页撤销。')}
                    </p>
                  </div>
                </div>

                {/* 2. Model calls toggle + equal-width scope control */}
                <div className="space-y-4 px-6 py-5 text-sm">
                  <div className="flex items-start gap-3">
                    <Checkbox
                      id="agent-invocation"
                      className="mt-0.5"
                      checked={invocationAllowed}
                      disabled={pending || !workspace || !canApprove}
                      onCheckedChange={value => {
                        setInvocationAllowed(value === true);
                        setModelScopeMode('specific');
                        setSelectedModels([]);
                      }}
                    />
                    <div className="min-w-0 flex-1 space-y-1">
                      <Label htmlFor="agent-invocation" className="text-sm font-medium">
                        {t('Allow billable model calls', '允许付费调用模型')}
                      </Label>
                      <p className="text-xs leading-relaxed text-muted-foreground">
                        {invocationAllowed
                          ? t(
                              'The agent can make repeated calls at the applicable model prices.',
                              'Agent 可以按适用模型价格多次发起调用。',
                            )
                          : t(
                              'The agent can discover models and use only the additional permissions you select. Model calls are blocked.',
                              '仅允许发现模型并使用你额外勾选的权限。所有模型调用均被拒绝。',
                            )}
                      </p>
                    </div>
                  </div>

                  {invocationAllowed && workspace && catalogLoading && (
                    <p role="status" className="text-xs text-muted-foreground">
                      {t('Loading workspace models…', '正在加载工作空间模型…')}
                    </p>
                  )}

                  {invocationAllowed && workspace && catalogReady && catalog.models.length > 0 && (
                    <div className="space-y-3 pt-1">
                      <div className="grid gap-2">
                        <Label className="text-xs font-medium text-muted-foreground">
                          {t('Model access scope', '允许调用的模型范围')}
                        </Label>
                        <fieldset
                          className="m-0 grid grid-cols-1 gap-2 border-0 p-0 sm:grid-cols-2"
                          aria-label={t('Model access scope', '允许调用的模型范围')}
                        >
                          <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            className="h-auto min-h-9 w-full justify-center px-3 py-1.5 whitespace-normal text-center leading-snug"
                            aria-pressed={modelScopeMode === 'all'}
                            disabled={pending}
                            onClick={() => setModelScopeMode('all')}
                          >
                            {t('All current and future models', '当前及未来全部模型')}
                          </Button>
                          <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            className="h-auto min-h-9 w-full justify-center px-3 py-1.5 whitespace-normal text-center leading-snug"
                            aria-pressed={modelScopeMode === 'specific'}
                            disabled={pending}
                            onClick={() => setModelScopeMode('specific')}
                          >
                            {t('Specific models only', '仅限指定模型')}
                          </Button>
                        </fieldset>
                        <p className="text-xs text-muted-foreground">
                          {modelScopeMode === 'all'
                            ? t(
                                `Allows all ${catalog.models.length} current model(s) and automatically includes future models added to this workspace.`,
                                `允许调用当前工作空间的全部 ${catalog.models.length} 个模型，并自动跟随后续新增模型。`,
                              )
                            : t(
                                'Restricts calls strictly to the models selected below.',
                                '仅允许调用下方手动勾选的指定模型。',
                              )}
                        </p>
                      </div>

                      {modelScopeMode === 'specific' && (
                        <div className="grid gap-2">
                          <Label>{t('Allowed models', '允许的模型')}</Label>
                          <DropdownMenu>
                            <DropdownMenuTrigger asChild>
                              <Button
                                ref={modelTriggerRef}
                                variant="outline"
                                className="h-9 w-full justify-between font-normal"
                                disabled={pending}
                                aria-label={t('Allowed models', '允许的模型')}
                              >
                                <span className="truncate">
                                  {selectedModels.length === 1
                                    ? t('1 model selected', '已选择 1 个模型')
                                    : selectedModels.length
                                      ? t(`${selectedModels.length} models selected`, `已选择 ${selectedModels.length} 个模型`)
                                      : t('Choose models', '选择模型')}
                                </span>
                                <ChevronsUpDown className="size-4 shrink-0 opacity-60" aria-hidden="true" />
                              </Button>
                            </DropdownMenuTrigger>
                            <DropdownMenuContent
                              align="start"
                              className="max-h-80 w-[var(--radix-dropdown-menu-trigger-width)] max-w-[calc(100vw-2rem)] overflow-y-auto"
                            >
                              <div className="p-2">
                                <Input
                                  aria-label={t('Filter models', '筛选模型')}
                                  placeholder={t('Filter models', '筛选模型')}
                                  value={modelQuery}
                                  onChange={event => setModelQuery(event.target.value)}
                                  onKeyDown={event => {
                                    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                                      event.preventDefault();
                                      event.stopPropagation();
                                      const items = event.currentTarget
                                        .closest('[role="menu"]')
                                        ?.querySelectorAll<HTMLElement>('[role="menuitemcheckbox"]:not([data-disabled])');
                                      (event.key === 'ArrowDown' ? items?.[0] : items?.[items.length - 1])?.focus();
                                    } else if (event.key !== 'Escape' && event.key !== 'Tab') {
                                      event.stopPropagation();
                                    }
                                  }}
                                />
                              </div>
                              <DropdownMenuItem
                                onSelect={event => {
                                  event.preventDefault();
                                  setSelectedModels(catalog.models);
                                }}
                              >
                                {t('Select all current models', '选择当前所有模型')}
                              </DropdownMenuItem>
                              <DropdownMenuItem
                                onSelect={event => {
                                  event.preventDefault();
                                  setSelectedModels([]);
                                }}
                              >
                                {t('Clear selection', '清空已选')}
                              </DropdownMenuItem>
                              <DropdownMenuSeparator />
                              {catalog.models
                                .filter(model => {
                                  const title = catalogTitle(model);
                                  const q = modelQuery.trim().toLocaleLowerCase();
                                  return model.toLocaleLowerCase().includes(q) || title.toLocaleLowerCase().includes(q);
                                })
                                .map(model => {
                                  const found = context.models?.find(item => item.id === model);
                                  const title = found?.catalog?.name?.trim() ? catalogTitle(found) : model;
                                  return (
                                    <DropdownMenuCheckboxItem
                                      key={model}
                                      checked={selectedModels.includes(model)}
                                      onSelect={event => event.preventDefault()}
                                      onCheckedChange={checked => {
                                        setSelectedModels(current =>
                                          checked ? [...current, model] : current.filter(value => value !== model),
                                        );
                                      }}
                                    >
                                      {title}
                                      {title !== model && <span className="sr-only"> {model}</span>}
                                    </DropdownMenuCheckboxItem>
                                  );
                                })}
                              {!catalog.models.some(model => {
                                const title = catalogTitle(model);
                                const q = modelQuery.trim().toLocaleLowerCase();
                                return model.toLocaleLowerCase().includes(q) || title.toLocaleLowerCase().includes(q);
                              }) && <DropdownMenuItem disabled>{t('No matching models', '没有匹配的模型')}</DropdownMenuItem>}
                            </DropdownMenuContent>
                          </DropdownMenu>
                        </div>
                      )}
                    </div>
                  )}
                </div>

                {/* 3. Requested management capabilities (compact scannable pills) */}
                {Boolean(grant.capabilities?.length) && (
                  <div className="space-y-2.5 px-6 py-4 text-sm">
                    <div className="flex items-center justify-between gap-2">
                      <h2 className="text-xs font-medium text-muted-foreground">
                        {t('Requested permissions', '请求的权限')}
                      </h2>
                      <span className="text-xs text-muted-foreground">
                        {approvedCapabilities.length}/{grant.capabilities?.length}
                      </span>
                    </div>
                    <div className="space-y-2">
                      {grant.capabilities?.map(capability => {
                        const label =
                          capabilityLabels[capability] ||
                          t('Unrecognized permission — decline this request.', '无法识别的权限，请拒绝此请求。');
                        const checked = approvedCapabilities.includes(capability);
                        const id = `agent-capability-${capability.replace(/[^a-z0-9]/gi, '-')}`;
                        return (
                          <div key={capability} className="flex items-start gap-2.5">
                            <Checkbox
                              id={id}
                              className="mt-0.5"
                              checked={checked}
                              disabled={pending || !canApprove}
                              onCheckedChange={value => {
                                setApprovedCapabilities(current =>
                                  value === true
                                    ? (grant.capabilities ?? []).filter(item => item === capability || current.includes(item))
                                    : current.filter(item => item !== capability),
                                );
                              }}
                            />
                            <Label htmlFor={id} className="font-normal">
                              {label}
                            </Label>
                          </div>
                        );
                      })}
                    </div>

                  </div>
                )}

                {/* 4. Flush full-width Advanced options disclosure inside the panel */}
                <Collapsible open={advancedOpen} onOpenChange={setAdvancedOpen}>
                  <CollapsibleTrigger asChild>
                    <Button
                      type="button"
                      variant="ghost"
                      className="h-auto w-full justify-between rounded-none px-6 py-3.5 text-sm font-medium text-muted-foreground hover:bg-muted/40 hover:text-foreground"
                      aria-expanded={advancedOpen}
                    >
                      <span>{advancedOpen ? t('Hide permission details', '收起权限明细') : t('Customize permissions', '自定义权限')}</span>
                      <IconChevronDown
                        className={advancedOpen ? 'size-4 rotate-180 transition-transform' : 'size-4 transition-transform'}
                        aria-hidden="true"
                      />
                    </Button>
                  </CollapsibleTrigger>
                  <CollapsibleContent className="space-y-5 border-t border-border/60 bg-muted/20 px-6 py-5 text-sm">
                    <div className="space-y-1">
                      <h3 className="text-xs font-medium text-muted-foreground">{t('Task supplied by the client', '客户端提供的任务说明')}</h3>
                      <p className="text-sm text-foreground [overflow-wrap:anywhere]">
                        {grant.task || t('No task description was supplied by the client.', '客户端未提供任务说明。')}
                      </p>
                    </div>
                    {invocationAllowed && (
                      <div className="space-y-2.5">
                        <div className="space-y-1">
                          <h3 className="text-xs font-medium text-muted-foreground">{t('Model interfaces', '模型接口')}</h3>
                          <p className="text-xs text-muted-foreground">
                            {t(
                              'Unchecked interfaces are denied even when model calls are allowed.',
                              '即使允许模型调用，未勾选的接口也会被拒绝。',
                            )}
                          </p>
                        </div>
                        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                          {ALL_PROTOCOLS.map(protocol => (
                            <div key={protocol} className="flex items-center gap-2.5">
                              <Checkbox
                                id={`agent-protocol-${protocol}`}
                                checked={invocationProtocols.includes(protocol)}
                                disabled={pending}
                                onCheckedChange={value => {
                                  setInvocationProtocols(current =>
                                    value === true ? [...current, protocol] : current.filter(item => item !== protocol),
                                  );
                                }}
                              />
                              <Label htmlFor={`agent-protocol-${protocol}`} className="font-normal">
                                {protocolLabels[protocol]}
                              </Label>
                            </div>
                          ))}
                        </div>
                      </div>
                    )}
                  </CollapsibleContent>
                </Collapsible>

                {/* 5. Unified blockers, security boundary, consent & action footer */}
                <footer className="space-y-4 bg-muted/30 px-6 py-5">
                  {blockers.length > 0 && (
                    <Alert
                      variant={blockers.every(b => b.id === 'loading-models') ? 'default' : 'destructive'}
                      data-testid="connect-submit-blockers"
                    >
                      {blockers.every(b => b.id === 'loading-models') ? (
                        <IconLoader2 className="size-4 animate-spin" aria-hidden="true" />
                      ) : (
                        <AlertTriangle className="size-4" aria-hidden="true" />
                      )}
                      <AlertTitle>
                        {blockers.every(b => b.id === 'loading-models')
                          ? t('Preparing workspace…', '正在准备授权信息…')
                          : t('Action needed before authorizing', '需先处理以下事项才能继续授权')}
                      </AlertTitle>
                      <AlertDescription className="space-y-3">
                        {blockers.map(item => (
                          <div key={item.id} data-testid={item.testId} className="space-y-2.5">
                            <p>{item.message}</p>
                            {item.actions && item.actions.length > 0 && (
                              <div className="flex flex-wrap gap-2">
                                {item.actions.map(action =>
                                  action.href ? (
                                    <Button
                                      key={action.label}
                                      asChild
                                      size="sm"
                                      variant={action.variant ?? 'outline'}
                                      className={
                                        action.variant === 'outline'
                                          ? 'bg-background/90 text-foreground hover:bg-background'
                                          : undefined
                                      }
                                    >
                                      <Link
                                        to={action.href}
                                        target={action.external ? '_blank' : undefined}
                                        rel={action.external ? 'noopener noreferrer' : undefined}
                                      >
                                        {action.icon === 'external' && (
                                          <ExternalLink className="size-3.5" aria-hidden="true" />
                                        )}
                                        {action.label}
                                      </Link>
                                    </Button>
                                  ) : (
                                    <Button
                                      key={action.label}
                                      type="button"
                                      size="sm"
                                      variant={action.variant ?? 'outline'}
                                      className={
                                        action.variant === 'outline'
                                          ? 'bg-background/90 text-foreground hover:bg-background'
                                          : undefined
                                      }
                                      onClick={action.onClick}
                                    >
                                      {action.icon === 'refresh' && (
                                        <RefreshCw className="size-3.5" aria-hidden="true" />
                                      )}
                                      {action.label}
                                    </Button>
                                  ),
                                )}
                              </div>
                            )}
                          </div>
                        ))}
                      </AlertDescription>
                    </Alert>
                  )}

                  <div className="flex items-start gap-2 text-xs leading-relaxed text-muted-foreground">
                    <ShieldCheck className="mt-0.5 size-3.5 shrink-0 text-primary" aria-hidden="true" />
                    <span>
                      {t(
                        'Access applies only to this workspace. Platform administration is excluded.',
                        '仅限当前工作空间，不包含平台管理权限。',
                      )}
                    </span>
                  </div>

                  {invocationAllowed && spending === undefined && (
                    <p role="status">{t('Checking workspace spending limits…', '正在核对工作空间限额…')}</p>
                  )}
                  {invocationAllowed && spending && payer && (
                    <SpendingReview
                      payer={payer}
                      limits={spending}
                      duration={t(selectedTtlOption.en, selectedTtlOption.zh)}
                      protocols={invocationProtocols.map(protocol => protocolLabels[protocol]).join(' · ')}
                      models={modelScopeMode === 'all' ? null : selectedModels}
                    />
                  )}
                  <PolicyLinks />
                  <div className="flex items-start gap-3">
                    <Checkbox
                      id="agent-consent"
                      className="mt-0.5"
                      checked={consent}
                      disabled={pending || approvalBlocked}
                      onCheckedChange={value => setConfirmedReview(value === true ? review : '')}
                    />
                    <Label htmlFor="agent-consent" className="text-sm leading-snug">
                      {invocationAllowed
                        ? t('I recognize this request and approve the access and charges described above.', '我确认此请求由我发起，批准以上权限并同意承担所述费用。')
                        : t('I approve this access without model calls.', '我批准以上访问，不允许模型调用。')}
                    </Label>
                  </div>

                  <div className="flex flex-col-reverse gap-2.5 pt-1 sm:flex-row sm:items-center sm:justify-end">
                    <Button
                      variant="outline"
                      className="w-full sm:w-auto sm:min-w-[104px]"
                      disabled={!canApprove || pending || Boolean(error)}
                      onClick={() => void decide(false)}
                    >
                      {t('Decline', '拒绝')}
                    </Button>
                    <Button
                      className="w-full sm:w-auto sm:min-w-[152px]"
                      disabled={approvalBlocked || !consent || pending || Boolean(error)}
                      onClick={() => void decide(true)}
                    >
                      {pending ? t('Saving…', '正在保存…') : invocationAllowed
                        ? t('Authorize paid calls', '授权付费调用') : t('Authorize without calls', '授权但禁止调用')}
                    </Button>
                  </div>
                </footer>
              </div>
            )}
          </section>
        </div>
      </div>
    </main>
  );
}
