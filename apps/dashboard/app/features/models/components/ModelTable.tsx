import { readLocale as readUILocale } from '@/shell/ui-locale';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { categories, tokenBand } from '@/features/retail-pricing/text-terms';
import { generationCapability, modelProtocolSupport } from '../generation-capabilities';
import '../models.css';
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { IconCpu as Boxes } from "@tabler/icons-react";
import { IconArrowLeft as ArrowLeft } from "@tabler/icons-react";
import { IconChevronDown as ChevronDown } from "@tabler/icons-react";
import { IconCopy as Clipboard } from "@tabler/icons-react";
import { IconKey as KeyRound } from "@tabler/icons-react";
import { IconX as X } from "@tabler/icons-react";
import { IconAdjustmentsHorizontal as SlidersHorizontal, IconSearch as Search } from "@tabler/icons-react";
import { Link, useLocation, useNavigate, useParams, useSearchParams } from 'react-router';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { SidebarProvider, Sidebar, SidebarHeader, SidebarContent, SidebarGroup, SidebarGroupContent, useSidebar } from '@/components/ui/sidebar';
import ProviderLogo from '@/components/ProviderLogo';
import { catalogSnapshot, catalogTitleIncludesId, catalogTitles, modelIdentity, modelProviderName } from '@/lib/providers';
import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Collapsible, CollapsibleTrigger, CollapsibleContent } from '@/components/ui/collapsible';
import { Checkbox } from '@/components/ui/checkbox';
import { Badge } from '@/components/ui/badge';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { capabilityGroups, capabilityValues, emptyCapabilities, matchesCapabilities, modelCapabilityTags, type CapabilityGroup } from '../model-capabilities';
import { Label } from '@/components/ui/label';
import { Empty, EmptyHeader, EmptyMedia, EmptyTitle, EmptyDescription, EmptyContent } from '@/components/ui/empty';
import { QuickKeyDialog, useQuickKeyProvisioner } from '@/features/generations/QuickKeyDialog';
import ConnectQuickStart, {
  type QuickStartCurlProtocol,
  type QuickStartTargetId,
} from '@/features/keys/components/ConnectQuickStart';
import type { CustomerPricing, CustomerUnitPricing, CustomerTokenRates, Model } from '@/shell/dashboard-context';

function ModelFilterButton({ activeCount = 0 }: { activeCount?: number }) {
  const { t: uiT } = useUILocale();
  const { isMobile, openMobile, open, toggleSidebar } = useSidebar();
  return (
    <Button
      type="button"
      variant="outline"
      className="shrink-0"
      aria-controls="model-filters"
      aria-expanded={isMobile ? openMobile : open}
      onClick={toggleSidebar}
    >
      <SlidersHorizontal size={15} aria-hidden="true" />
      <span>{uiT("Filters")}</span>
      {activeCount > 0 && <Badge variant="secondary" className="ml-0.5 px-1.5 py-0 text-xs">{activeCount}</Badge>}
    </Button>
  );
}

function ModelFilterCloseButton() {
  const { t: uiT } = useUILocale();
  const { isMobile, toggleSidebar } = useSidebar();
  if (isMobile) return null;
  return (
    <Button type="button" variant="ghost" size="icon-sm" aria-label={uiT("Close filters")} onClick={() => {
      toggleSidebar();
      document.querySelector<HTMLButtonElement>('button[aria-controls="model-filters"]')?.focus({ preventScroll: true });
    }}>
      <X size={15} aria-hidden="true" />
    </Button>
  );
}

const MODALITY_LABELS_ZH: Record<string, string> = {
  text: '文本',
  image: '图像',
  file: '文件',
  audio: '音频',
  video: '视频',
  embeddings: '向量嵌入',
};

function formatModalityList(values: string[], isZh: boolean): string {
  return values.map(value => (isZh ? MODALITY_LABELS_ZH[value.toLowerCase()] ?? value : value)).join(isZh ? '、' : ', ');
}
import { useDashboardContext } from '@/shell/dashboard-context';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useModelPopularity } from '@/shell/useModelPopularity';
import { requestCharges } from '@/lib/customer-tariff';
import type { ModelMediaTariff } from '@/shell/dashboard-context';
import { mediaQuantityInput } from '@/lib/media-price';
import { formatExactUnitAtoms, money } from '@/lib/money';
import { workspacePathSegment } from '@/shell/workspace-route';



function apiBaseUrl() {
  const base = import.meta.env.BASE_URL.replace(/\/+$/, '');
  return `${window.location.origin}${base}/v1`;
}

function hasChatOutput(model: Model) {
  return generationCapability(model,'chat') === true;
}
function canTryUnverifiedChat(model: Model) {
  return generationCapability(model, 'chat') === null && !isVideoModel(model);
}
function hasGenerationOutput(model: Model) {
  return hasChatOutput(model) || isVideoModel(model);
}
function isVideoModel(model: Model) {
  const cap = generationCapability(model, 'video');
  return cap === true || (cap === null && /(?:^|\/|-)(?:seedance|wan2|kling|veo|sora|vidu|hailuo|luma|runway)(?:$|\/|-|\.)/i.test(model.id));
}
function modelTrialLabels(model: Model, uiT: (en: string, zh?: string) => string) {
  const dual = (hasChatOutput(model) || canTryUnverifiedChat(model)) && isVideoModel(model);
  return {
    chat: dual ? uiT("Try chat") : uiT("Try"),
    video: dual ? uiT("Try video") : uiT("Try"),
  };
}

type ModelQuickStartConfig =
  | { kind: 'video'; title: string }
  | {
      kind: 'chat';
      targets?: QuickStartTargetId[];
      curlProtocol: QuickStartCurlProtocol;
      title: string;
    };

function quickStartForModel(
  model: Model,
  uiT: (en: string, zh?: string) => string,
): ModelQuickStartConfig | null {
  if (isVideoModel(model)) {
    return { kind: 'video', title: uiT("Generate a video with this model") };
  }
  const protocols = modelProtocolSupport(model);
  if (!protocols.explicit) {
    return hasChatOutput(model)
      ? {
          kind: 'chat',
          curlProtocol: 'chat',
          title: uiT("Run a chat completion with this model"),
        }
      : null;
  }
  const targets: QuickStartTargetId[] = [];
  let curlProtocol: QuickStartCurlProtocol = 'chat';
  if (protocols.chat) {
    curlProtocol = 'chat';
    targets.push('curl', 'openai', 'openai-python');
  } else if (protocols.generateContent) {
    curlProtocol = 'gemini';
    targets.push('curl');
  } else if (protocols.messages) {
    curlProtocol = 'messages';
    targets.push('curl');
  } else if (protocols.responses) {
    curlProtocol = 'responses';
    targets.push('curl');
  }
  if (protocols.messages) targets.push('anthropic');
  if (protocols.generateContent) targets.push('gemini');
  if (protocols.messages) targets.push('claude');
  if (protocols.responses) targets.push('codex');
  if (protocols.chat) targets.push('cursor');

  if (targets.length === 0) return null;

  const title =
    curlProtocol === 'gemini'
      ? uiT("Generate content with this model", "使用此模型生成内容")
      : curlProtocol === 'messages'
        ? uiT("Send a message with this model", "使用此模型发送消息")
        : curlProtocol === 'responses'
          ? uiT("Create a response with this model", "使用此模型生成响应")
          : uiT("Run a chat completion with this model");

  return { kind: 'chat', targets, curlProtocol, title };
}

export function requestExample(baseUrl: string, model: Model) {
  const safeBase = baseUrl.replace(/\/$/, '');
  const origin = safeBase.replace(/\/v1(?:beta)?$/, '');
  if (isVideoModel(model)) {
    const body = { model: model.id, content: [{ type: 'text', text: 'A calm mountain lake at sunrise' }] };
    return [
      `curl "${safeBase}/video/jobs"`,
      '  -H "Authorization: Bearer $NIU_API_KEY"',
      '  -H "Content-Type: application/json"',
      `  -d '${JSON.stringify(body)}'`,
    ].join(` ${String.fromCharCode(92)}\n`);
  }
  const protocols = modelProtocolSupport(model);
  if (protocols.explicit && !protocols.chat) {
    if (protocols.generateContent) {
      const encodedModel = model.id.split('/').map(encodeURIComponent).join('/');
      const body = {
        contents: [{ role: 'user', parts: [{ text: 'Hello' }] }],
        generationConfig: { maxOutputTokens: 64 },
      };
      return [
        `curl "${origin}/v1beta/models/${encodedModel}:generateContent"`,
        '  -H "x-goog-api-key: $NIU_API_KEY"',
        '  -H "Content-Type: application/json"',
        `  -d '${JSON.stringify(body)}'`,
      ].join(` ${String.fromCharCode(92)}\n`);
    }
    if (protocols.messages) {
      const body = { model: model.id, max_tokens: 64, messages: [{ role: 'user', content: 'Hello' }] };
      return [
        `curl "${origin}/v1/messages"`,
        '  -H "x-api-key: $NIU_API_KEY"',
        '  -H "anthropic-version: 2023-06-01"',
        '  -H "Content-Type: application/json"',
        `  -d '${JSON.stringify(body)}'`,
      ].join(` ${String.fromCharCode(92)}\n`);
    }
    if (protocols.responses) {
      const body = { model: model.id, input: 'Hello', max_output_tokens: 64 };
      return [
        `curl "${safeBase}/responses"`,
        '  -H "Authorization: Bearer $NIU_API_KEY"',
        '  -H "Content-Type: application/json"',
        `  -d '${JSON.stringify(body)}'`,
      ].join(` ${String.fromCharCode(92)}\n`);
    }
  }
  const body = { model: model.id, messages: [{ role: 'user', content: 'Hello' }], max_tokens: 64 };
  return [
    `curl "${safeBase}/chat/completions"`,
    '  -H "Authorization: Bearer $NIU_API_KEY"',
    '  -H "Content-Type: application/json"',
    `  -d '${JSON.stringify(body)}'`,
  ].join(` ${String.fromCharCode(92)}\n`);
}

function MediaUnitRate({ tariff }: { tariff: ModelMediaTariff }) {
  const { t } = useUILocale();
  return <>{formatExactUnitAtoms(tariff.price.amount_atoms, tariff.unit_name, tariff.display_precision)} / {mediaQuantityInput(tariff.price.per_quantity)} {t(tariff.price.meter === 'video_tokens' ? 'video tokens' : tariff.price.meter)}</>;
}

function zeroTokenRates(rates: CustomerTokenRates) {
  return rates.prompt_rate === '0' && rates.completion_rate === '0' &&
    [rates.cached_prompt_rate, rates.cache_write_prompt_rate, rates.reasoning_completion_rate]
      .every(rate => rate == null || rate === '0');
}

function isFreeTariff(price?: CustomerPricing | CustomerUnitPricing | null) {
  if (!price || !zeroTokenRates(price) || !price.context_tiers?.every(zeroTokenRates)) return false;
  return 'unit_name' in price
    ? price.request_fee_atoms === '0' && price.minimum_charge_atoms === '0'
    : price.request_fee_nanos === '0' && price.minimum_charge_nanos === '0';
}

function formatTokenRate(price: CustomerPricing | CustomerUnitPricing, rate: string) {
  return 'unit_name' in price
    ? formatExactUnitAtoms(rate, price.unit_name, price.display_precision)
    : money(rate, price.currency);
}

function ContextTariff({ price }: { price: CustomerPricing | CustomerUnitPricing }) {
  const { t } = useUILocale();
  const bands = [{ ...price, minimum_input_tokens: '0' }, ...(price.context_tiers ?? [])];
  return <section className="space-y-2" aria-label={t('Context tiers')}>
    <h3 className="font-medium">{t('Context tiers')}</h3>
    {bands.map((band, index) => <div key={band.minimum_input_tokens} className="border-t py-2">
      <h4 className="text-sm font-medium">{t('Input tokens')} · {tokenBand(band.minimum_input_tokens, bands[index + 1]?.minimum_input_tokens)}</h4>
      <dl className="mt-1 flex flex-wrap gap-x-6 gap-y-1 text-sm">{categories.map(([key, label]) => {
        const value = band[key];
        if (value == null) return null;
        const amount = formatTokenRate(price, value);
        return <div key={key}><dt className="text-muted-foreground">{t(label)}</dt><dd>{amount}</dd></div>;
      })}</dl>
    </div>)}
  </section>;
}

export default function ModelTable(props: { models: Model[]; header?: ReactNode; publicMode?: boolean }) {
  return <SidebarProvider defaultOpen={false} className="min-h-0 min-w-0 w-full"><ModelTableContent {...props} /></SidebarProvider>;
}

function isUncallable(model: Model): boolean {
  return model.callable === false;
}

function readinessIssues(model: Model): string[] {
  return Array.isArray(model.readiness_issues) ? model.readiness_issues : [];
}

function readinessBadgeText(model: Model, uiT: (en: string, zh?: string) => string, isPlatformAdmin = false): string {
  const issues = readinessIssues(model);
  if (issues.includes('live_verification_required')) return isPlatformAdmin ? uiT("Awaiting live verification", "等待实际调用验证") : uiT("Temporarily unavailable", "暂不可用");
  if (issues.includes('upstream_unavailable')) return isPlatformAdmin ? uiT("Upstream unavailable", "上游不可用") : uiT("Temporarily unavailable", "暂不可用");
  if (issues.includes('pricing_currency_mismatch')) return isPlatformAdmin ? uiT("Currency mismatch", "币种不一致") : uiT("Temporarily unavailable", "暂不可用");
  if (issues.includes('credential_cooling_down')) return isPlatformAdmin ? uiT("Credential cooling down", "凭证冷却中") : uiT("Temporarily unavailable", "暂不可用");
  if (issues.includes('upstream_rate_limited')) return isPlatformAdmin ? uiT("Rate limited (429)", "上游限流 (429)") : uiT("Temporarily rate limited", "暂时限流");
  if (issues.includes('upstream_region_unavailable')) return isPlatformAdmin ? uiT("Region unavailable (403/451)", "上游区域受限") : uiT("Unavailable in region", "当前区域不可用");
  if (issues.includes('upstream_model_not_found')) return isPlatformAdmin ? uiT("Upstream not found (404)", "上游模型不存在") : uiT("Temporarily unavailable", "暂不可用");
  if (issues.includes('upstream_refused')) return isPlatformAdmin ? uiT("Upstream refused (403)", "上游拒绝调用") : uiT("Temporarily unavailable", "暂不可用");
  if (issues.includes('zero_price_on_paid_route')) return isPlatformAdmin ? uiT("Selling price is $0 on paid route", "付费路由售价为 0") : uiT("Pricing under review", "定价审核中");
  if (!isPlatformAdmin) return uiT("Temporarily unavailable", "暂不可用");
  const missingProcurement = issues.includes('procurement_pricing_missing');
  const missingSelling = issues.includes('selling_price_missing');
  if (missingProcurement && missingSelling) return uiT("Purchase rate & selling price missing");
  if (missingSelling) return uiT("Selling price not published");
  if (missingProcurement) return uiT("Purchase rate missing");
  return uiT("Not callable");
}

function readinessDetailText(model: Model, isPlatformAdmin: boolean, uiT: (en: string, zh?: string) => string): string {
  const issues = readinessIssues(model);
  if (issues.includes('live_verification_required') || issues.includes('upstream_unavailable')) {
    return isPlatformAdmin
      ? uiT("Check the route and credential, then send a live request using this model ID. A successful response restores discovery.", "检查路由和凭证后，用此模型 ID 发起实际请求。调用成功后，模型将重新出现在可用列表中。")
      : uiT("This route is awaiting a successful live request.", "此路由尚待实际调用成功。");
  }
  if (issues.includes('pricing_currency_mismatch')) {
    return isPlatformAdmin
      ? uiT("Match the route currency to the platform currency.", "请将路由币种与平台币种保持一致。")
      : uiT("Pricing is under review.", "价格审核中。");
  }
  if (issues.includes('credential_cooling_down')) {
    return isPlatformAdmin
      ? uiT("All upstream API keys for this model are currently isolated after repeated failures and require fresh execution evidence to recover. Inspect health and run a bounded verification probe in Providers.", "该模型的所有上游 API 密钥在连续失败后已隔离，需新的有效执行证据才能恢复。请在供应商页面查看健康状态或发起带预算验证。")
      : uiT("This model is temporarily unavailable while its upstream provider recovers. Try again shortly.", "该模型上游供应商正在恢复中，请稍后重试。");
  }
  if (issues.includes('upstream_rate_limited')) {
    return isPlatformAdmin
      ? uiT("The upstream provider returned HTTP 429 rate limiting for this model. Wait for the Retry-After window to elapse, then verify recovery in Providers.", "上游供应商对此模型返回了 429 限流。请等待上游 Retry-After 窗口结束后在供应商页面验证恢复。")
      : uiT("This model is temporarily rate limited by its upstream provider. Try again shortly.", "该模型当前正受上游供应商限流，请稍后重试。");
  }
  if (issues.includes('upstream_region_unavailable') || issues.includes('upstream_refused') || issues.includes('upstream_model_not_found')) {
    return isPlatformAdmin
      ? uiT("Check the upstream model ID, region and credential, then run a bounded verification probe in Providers to restore discovery.", "检查上游模型 ID、区域和凭证后，请在供应商页面发起带预算的实时验证以恢复可用。")
      : uiT("This model is currently unavailable from its upstream provider.", "该模型当前上游不可用。");
  }
  if (issues.includes('zero_price_on_paid_route')) {
    return isPlatformAdmin
      ? uiT("This model has a $0 customer selling price on a paid Provider route and is blocked from dispatch. Update its selling price in Pricing.", "该付费模型当前客户售价为 0，已被系统拦截放行。请前往定价页更新售价。")
      : uiT("This model's pricing is currently under review. Contact your platform administrator.", "该模型定价正在审核配置中，请联系平台管理员。");
  }
  const missingProcurement = issues.includes('procurement_pricing_missing');
  const missingSelling = issues.includes('selling_price_missing');
  if (missingProcurement && missingSelling) {
    return isPlatformAdmin
      ? uiT("This commercial model cannot be invoked yet. Configure the Provider purchase rate and publish a customer selling price before customers can send requests.")
      : uiT("This model is not currently available for API calls.", "该模型当前暂不可调用。");
  }
  if (missingSelling) {
    return isPlatformAdmin
      ? uiT("This commercial model cannot be invoked yet. Publish a customer selling price in Pricing before customers can send requests.")
      : uiT("This model is not currently available for API calls.", "该模型当前暂不可调用。");
  }
  if (missingProcurement) {
    return isPlatformAdmin
      ? uiT("This commercial model cannot be invoked yet. Configure an active Provider purchase rate before customers can send requests.")
      : uiT("This model is not currently available for API calls.", "该模型当前暂不可调用。");
  }
  return isPlatformAdmin
    ? uiT("This commercial model cannot be invoked yet. Complete its Provider and customer pricing setup before sending requests.")
    : uiT("This commercial model cannot be invoked yet. Contact your platform administrator to complete its pricing setup.");
}

function pricingSetupHref(model: Model): string {
  const publish = isVideoModel(model) && !hasChatOutput(model) ? 'media' : 'text';
  return `/admin/pricing?model=${encodeURIComponent(model.id)}&publish=${publish}`;
}

function catalogTier(model: Model): number {
  if (isUncallable(model)) return 4;
  const documented =
    model.public_catalog !== false ||
    model.customer_pricing != null ||
    model.customer_unit_pricing != null ||
    model.catalog != null;
  return documented ? 0 : 1;
}

function repeatsModelName(text: string, title: string, model: Model) {
  const normalize = (value: string) => value.trim().replace(/[.。]$/, '').replace(/[-_\s]+/g, ' ').toLowerCase();
  const description = normalize(text);
  const names = [title, model.catalog?.name, model.id, model.id.split('/').at(-1)];
  return names.some(name => name && normalize(name) === description);
}

function ModelTableContent({ models, header, publicMode = false }: { models: Model[]; header?: ReactNode; publicMode?: boolean }) {
  const { t: uiT, format: uiF, isZh } = useUILocale();
  const { token, workspace, workspaces, session, rememberChatKey, reloadWorkspaces } = useDashboardContext();
  const isPlatformAdmin = Boolean(session?.permissions?.platform_admin || (session?.kind === 'installation' && session?.permissions?.manage_operators !== false));
  const canWrite = session?.permissions?.write !== false;
  const needsApiKey = !publicMode && workspace?.active_key_count === 0;
  const navigate = useNavigate();
  const quickKey = useQuickKeyProvisioner();
  const [pendingTry, setPendingTry] = useState<{ model: Model; kind: 'chat' | 'video' } | null>(null);
  const pendingTryTriggerRef = useRef<HTMLElement | null>(null);
  const { billingMode } = usePlatformCurrency();
  const showUnitPricing = (model: Model) => model.customer_unit_pricing != null && (billingMode === 'credits' || model.customer_pricing == null);
  const params = useParams();
  const location = useLocation();
  const [searchParams, setSearchParams] = useSearchParams();
  const workspaceSegment = workspace
    ? workspacePathSegment(workspace, workspaces ?? [workspace])
    : params.workspace;
  const workspacePath = workspaceSegment ? `/workspaces/${encodeURIComponent(workspaceSegment)}` : '/workspaces/default';
  const ranked = useModelPopularity(models, publicMode ? '' : token, workspace?.organization_id, workspace?.id);
  const popularModels = ranked.models;
  const [pendingQuery, setPendingQuery] = useState<{ key: string; value: string } | null>(null);
  const query = pendingQuery?.key === location.key ? pendingQuery.value : searchParams.get('q') ?? '';
  useEffect(() => { setPendingQuery(null); }, [location.key]);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const providersSelected = useMemo(() => searchParams.getAll('provider').filter(Boolean), [searchParams]);
  const capabilities = useMemo<Record<CapabilityGroup, string[]>>(() => ({
    input: searchParams.getAll('input').filter(Boolean),
    output: searchParams.getAll('output').filter(Boolean),
    features: searchParams.getAll('cap').filter(Boolean),
  }), [searchParams]);
  const hasCapabilities = Object.values(capabilities).some(values => values.length > 0);
  const activeFilterCount =
    providersSelected.length +
    Object.values(capabilities).reduce((sum, list) => sum + list.length, 0);
  const sortParam = searchParams.get('sort');
  const sort = sortParam === 'name' || sortParam === 'context' ? sortParam : 'recommended';
  function syncCatalogUrl(overrides: {
    query?: string;
    sort?: string;
    providers?: string[];
    capabilities?: Record<CapabilityGroup, string[]>;
  } = {}) {
    const nextQuery = overrides.query ?? query;
    const nextSort = overrides.sort ?? sort;
    const nextProviders = overrides.providers ?? providersSelected;
    const nextCapabilities = overrides.capabilities ?? capabilities;
    const next = new URLSearchParams(location.search);
    next.delete('workspace');
    if (nextQuery.trim()) next.set('q', nextQuery);
    else next.delete('q');
    if (nextSort && nextSort !== 'recommended') next.set('sort', nextSort);
    else next.delete('sort');
    next.delete('input');
    for (const item of nextCapabilities.input) next.append('input', item);
    next.delete('output');
    for (const item of nextCapabilities.output) next.append('output', item);
    next.delete('cap');
    for (const item of nextCapabilities.features) next.append('cap', item);
    next.delete('dev');
    next.delete('provider');
    for (const item of nextProviders) next.append('provider', item);
    next.delete('source');
    if (next.toString() !== new URLSearchParams(location.search).toString()) {
      setSearchParams(next, { replace: true, preventScrollReset: true });
    }
  }
  function toggleCapability(group: CapabilityGroup, value: string) {
    const values = capabilities[group];
    syncCatalogUrl({ capabilities: {
      ...capabilities,
      [group]: values.includes(value) ? values.filter(item => item !== value) : [...values, value],
    } });
    setLimit(20);
  }
  function clearAllFilters() {
    const cleared = emptyCapabilities();
    setPendingQuery(null);
    setLimit(20);
    syncCatalogUrl({ query: '', providers: [], capabilities: cleared });
    searchInputRef.current?.focus();
  }
  const availableCapabilities = capabilityGroups.map(group => ({ ...group, options: group.options.filter(([value]) => models.some(model => capabilityValues(model, group.id).includes(value))) }));
  const providers = [...new Set(models.map(modelProviderName).filter((provider): provider is string => Boolean(provider)))].sort();
  const [limit, setLimit] = useState(20);
  const requestedId = params['*'] || null;
  const selectedId = requestedId && !models.some(model => model.id === requestedId)
    ? requestedId.replace(/\/+$/, '') || requestedId : requestedId;
  const catalogPath = publicMode
    ? '/models'
    : workspaceSegment
      ? `/workspaces/${encodeURIComponent(workspaceSegment)}/models`
      : '/models';
  const catalogSearch = useMemo(() => {
    const sp = new URLSearchParams();
    if (query.trim()) sp.set('q', query);
    if (sort !== 'recommended') sp.set('sort', sort);
    for (const item of capabilities.input) sp.append('input', item);
    for (const item of capabilities.output) sp.append('output', item);
    for (const item of capabilities.features) sp.append('cap', item);
    for (const item of providersSelected) sp.append('provider', item);
    const serialized = sp.toString();
    return serialized ? `?${serialized}` : '';
  }, [query, sort, capabilities, providersSelected]);
  function generationHref(model: Model, kind: 'chat' | 'video', keyRef?: string) {
    const query = new URLSearchParams({new: kind === 'video' ? 'video' : '1', model: model.id});
    if (!publicMode && workspace) query.set('workspace', workspacePathSegment(workspace, workspaces ?? [workspace]));
    if (keyRef) query.set('key', keyRef);
    const target = `/generations?${query}`;
    return publicMode ? `/login?returnTo=${encodeURIComponent(target)}` : target;
  }
  async function handleQuickCreateAndTry() {
    if (!pendingTry || !token || !workspace) return;
    const created = await quickKey.run({
      token,
      organizationId: workspace.organization_id,
      workspaceId: workspace.id,
      trialModels: [pendingTry.model.id],
      rememberChatKey,
      reloadWorkspaces,
    });
    if (!created) return;
    const target = generationHref(pendingTry.model, pendingTry.kind, created.slug || created.id);
    setPendingTry(null);
    navigate(target);
  }
  const [modelIdFeedback, setModelIdFeedback] = useState<{model:string; copied:boolean} | null>(null);
  const modelIdCopyRevision = useRef(0);
  const modelIdCopyTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    modelIdCopyRevision.current += 1;
    setModelIdFeedback(null);
    return () => {modelIdCopyRevision.current += 1;if (modelIdCopyTimer.current) clearTimeout(modelIdCopyTimer.current);};
  }, [selectedId]);

  const titles = useMemo(() => catalogTitles(models), [models]);
  const filtered = useMemo(() => {
    const title = (model: Model) => titles.get(model.id) ?? model.id;
    const compareTitles = (a: Model, b: Model) =>
      title(a).localeCompare(title(b), 'en', { numeric: true, sensitivity: 'base' }) || a.id.localeCompare(b.id);
    const value = query.trim().toLowerCase();
    const matches = popularModels.filter(
      model =>
        matchesCapabilities(model, capabilities) &&
        (!providersSelected.length || providersSelected.includes(modelProviderName(model) ?? '')) &&
        (!value ||
          `${model.id} ${title(model)} ${model.catalog?.name ?? ''} ${model.catalog?.description ?? ''} ${modelProviderName(model) ?? ''} ${model.upstream_model ?? ''}`
            .toLowerCase()
            .includes(value)),
    );
    const searchMatchRank = (model: Model): number => {
      if (!value) return 0;
      const id = model.id.toLowerCase();
      const upstream = (model.upstream_model ?? '').toLowerCase();
      const name = title(model).toLowerCase();
      if (id === value || upstream === value || name === value) return 0;
      if (id.startsWith(value) || upstream.startsWith(value) || name.startsWith(value)) return 1;
      if (id.includes(value) || upstream.includes(value) || name.includes(value)) return 2;
      return 3;
    };
    if (sort === 'name') {
      return [...matches].sort((a, b) => searchMatchRank(a) - searchMatchRank(b) || compareTitles(a, b));
    }
    if (sort === 'context') {
      return [...matches].sort((a, b) => searchMatchRank(a) - searchMatchRank(b) || (b.catalog?.context_length ?? -1) - (a.catalog?.context_length ?? -1) || compareTitles(a, b));
    }
    return [...matches].sort((a, b) => searchMatchRank(a) - searchMatchRank(b) || catalogTier(a) - catalogTier(b));
  }, [popularModels, query, providersSelected, capabilities, sort, titles]);
  const visible = filtered.slice(0, limit);
  const DetailHeading = publicMode ? 'h1' : 'h2';
  const selected = models.find(model => model.id === selectedId) ?? null;
  const selectedTitle = selected ? titles.get(selected.id) ?? selected.id : '';
  const selectedPrice = selected && (showUnitPricing(selected) ? selected.customer_unit_pricing : selected.customer_pricing);
  const selectedMedia = selected && showUnitPricing(selected) ? selected.customer_unit_pricing?.media_tariffs : undefined;
  const tieredPrice = selectedPrice?.context_tiers?.length ? selectedPrice : null;
  const showOriginalDescription = Boolean(selected?.catalog?.description) && (!publicMode || (isZh ? !/\p{Script=Han}/u.test(selected?.catalog?.description ?? '') : /\p{Script=Han}/u.test(selected?.catalog?.description ?? '')));
  const descriptionRef = useRef<HTMLDivElement>(null);
  const descriptionTriggerRef = useRef<HTMLButtonElement>(null);
  const previousDescription = useRef<{model:string|null; open:boolean}>({model:null,open:false});
  const [expandedDescription, setExpandedDescription] = useState<string | null>(null);
  const [descriptionOverflow, setDescriptionOverflow] = useState<{model:string; value:boolean} | null>(null);
  const descriptionOpen = expandedDescription === selectedId;
  useLayoutEffect(() => {
    if (previousDescription.current.model === selectedId && previousDescription.current.open && !descriptionOpen) {
      descriptionTriggerRef.current?.scrollIntoView?.({block:'nearest'});
    }
    previousDescription.current = {model:selectedId,open:descriptionOpen};
  }, [descriptionOpen, selectedId]);
  useEffect(() => {
    const element = descriptionRef.current;
    if (!element || !selectedId) return;
    const measure = () => {
      const lineHeight = Number.parseFloat(getComputedStyle(element).lineHeight);
      setDescriptionOverflow({model:selectedId, value:Number.isFinite(lineHeight) && element.scrollHeight > lineHeight * 2 + 1});
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [selectedId, selected?.catalog?.description, showOriginalDescription]);
  const baseUrl = apiBaseUrl();

  async function copyModelId() {
    if (!selected) return;
    const revision = ++modelIdCopyRevision.current;
    if (modelIdCopyTimer.current) clearTimeout(modelIdCopyTimer.current);
    setModelIdFeedback(null);
    try {
      await navigator.clipboard.writeText(selected.id);
      if (modelIdCopyRevision.current !== revision) return;
      setModelIdFeedback({model:selected.id,copied:true});
      modelIdCopyTimer.current = window.setTimeout(() => {
        if (modelIdCopyRevision.current === revision) setModelIdFeedback(null);
      }, 1600);
    } catch {
      if (modelIdCopyRevision.current !== revision) return;
      setModelIdFeedback({model:selected.id,copied:false});
    }
  }

  if (models.length === 0) {
    if (publicMode) {
      return (
        <>
          {header}
          <Empty className="models-empty">
            <EmptyHeader>
              <EmptyMedia variant="icon"><Boxes size={20} /></EmptyMedia>
              <EmptyTitle>{uiT("No published models yet", "暂无公开模型")}</EmptyTitle>
              <EmptyDescription>
                {uiT(
                  "Published models will appear here once configured. Sign in to view your workspace models.",
                  "模型发布后将在此展示，您也可以登录查看所属工作空间的模型。",
                )}
              </EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Button asChild>
                <Link to="/login?returnTo=%2Fmodels">{uiT("Sign in", "登录")}</Link>
              </Button>
            </EmptyContent>
          </Empty>
        </>
      );
    }
    return <>{header}<Empty className="models-empty"><EmptyHeader><EmptyMedia variant="icon"><Boxes size={20} /></EmptyMedia><EmptyTitle>{uiT("No model routes yet")}</EmptyTitle><EmptyDescription>{Boolean(session?.permissions?.platform_admin || (session?.kind === 'installation' && session?.permissions?.manage_operators !== false)) ? uiT("Connect a Provider with your API key to import its models.") : workspace ? uiT("No models are enabled for this workspace yet. Ask an administrator to connect a Provider or grant model access to this workspace.") : uiT("Ask a platform administrator to connect a Provider and import its models.")}</EmptyDescription></EmptyHeader>{Boolean(session?.permissions?.platform_admin || (session?.kind === 'installation' && session?.permissions?.manage_operators !== false)) && <EmptyContent><Button asChild><Link to="/admin/providers">{uiT("Connect a provider")}</Link></Button></EmptyContent>}</Empty></>;
  }

  return <div className="models-catalog w-full">
    {selectedId ? null : <div className="models-browse">
      <Sidebar side="right" id="model-filters" className="models-sidebar" mobileClassName="models-sidebar-mobile" mobileContentProps={{ onCloseAutoFocus: event => {
        const toggle = document.querySelector<HTMLButtonElement>('button[aria-controls="model-filters"]');
        if (!toggle) return;
        const focused = document.activeElement;
        if (focused instanceof Element && focused !== document.body && !focused.closest('[data-sidebar="sidebar"]')) return;
        event.preventDefault();
        toggle.focus();
      }, onInteractOutside: event => { const target = event.detail.originalEvent.target; if (target instanceof Element && target.closest('.app-rail, .account-menu, [data-slot="dropdown-menu-sub-content"]')) event.preventDefault(); } }} mobileStyle={{ right: 0, top: 0, bottom: 0, height: '100dvh', width: 'min(288px, 90vw)' }}>
    <SidebarHeader className="sidebar-heading"><div className="sidebar-heading-row"><h2>{uiT("Filters")}</h2><ModelFilterCloseButton /></div></SidebarHeader>
        <SidebarContent><SidebarGroup><SidebarGroupContent>
          <p className="px-3 pt-1 pb-2 text-xs text-muted-foreground">{publicMode ? uiT("Counts reflect models in this public catalog with published metadata.", "计数反映公开目录中带有已发布元数据的模型。") : uiT("Counts reflect all models in this workspace with published metadata.")}</p>
          {availableCapabilities.filter(group => group.options.length > 0).map(group => <Collapsible key={group.id} className="models-filter-group" defaultOpen>
            <CollapsibleTrigger asChild><Button variant="ghost" className="models-filter-trigger">{uiT(group.label)}<ChevronDown size={15} aria-hidden="true" /></Button></CollapsibleTrigger>
            <CollapsibleContent className="models-filter-content" role="region" aria-label={uiF("{0} filters", [uiT(group.label)])}>
              {group.id === 'features' && <p className="text-xs text-muted-foreground mt-2">{uiT("Match all selected capabilities")}</p>}
              <div className="models-filter-options">{group.options.map(([value, label]) => <Label key={value}>
                <Checkbox aria-label={uiT(label)} checked={capabilities[group.id].includes(value)} onCheckedChange={() => toggleCapability(group.id, value)} />
                {uiT(label)}<span>{models.filter(model => capabilityValues(model, group.id).includes(value)).length}</span>
              </Label>)}</div>
            </CollapsibleContent>
          </Collapsible>)}
          {providers.length > 0 && <Collapsible className="models-filter-group" defaultOpen><CollapsibleTrigger asChild><Button variant="ghost" className="models-filter-trigger">{uiT("Providers")}<ChevronDown size={15} aria-hidden="true" /></Button></CollapsibleTrigger><CollapsibleContent className="models-filter-content" role="region" aria-label={uiT("Provider filters")}><div className="models-filter-options">
            {providers.map(provider => <Label key={provider}><Checkbox aria-label={provider} checked={providersSelected.includes(provider)} onCheckedChange={() => { syncCatalogUrl({ providers: providersSelected.includes(provider) ? providersSelected.filter(id => id !== provider) : [...providersSelected, provider] }); setLimit(20); }} />{provider}<span>{models.filter(model => modelProviderName(model) === provider).length}</span></Label>)}
          </div></CollapsibleContent></Collapsible>}
        </SidebarGroupContent></SidebarGroup></SidebarContent>
      </Sidebar>
      <section className="models-results" aria-label={uiT("Model catalog")}>
        {header}
        <div className="models-toolbar">
          <div className="models-search">
            <Search size={16} aria-hidden="true" />
            <Input
              aria-label={uiT("Search models by name or ID")}
              ref={searchInputRef}
              value={query}
              onChange={event => {
                const nextQuery = event.target.value;
                setPendingQuery({ key: location.key, value: nextQuery });
                setLimit(20);
                syncCatalogUrl({ query: nextQuery });
              }}
              placeholder={uiT("Search models by name or ID…")}
            />
          </div>
          <div className="models-toolbar-controls">
            <ModelFilterButton activeCount={activeFilterCount} />
            <div className="models-sort-menu"><DropdownMenu><DropdownMenuTrigger asChild><Button aria-label={uiT("Sort models")} type="button" variant="outline" className="w-full justify-between font-normal">{sort === 'name' ? uiT("Name: A–Z") : sort === 'context' ? uiT("Context length") : uiT("Default order")}<ChevronDown size={16} aria-hidden="true" /></Button></DropdownMenuTrigger>
              <DropdownMenuContent align="end" className="w-[var(--radix-dropdown-menu-trigger-width)]"><DropdownMenuRadioGroup value={sort} onValueChange={nextSort => { const validSort = nextSort === 'name' || nextSort === 'context' ? nextSort : 'recommended'; syncCatalogUrl({ sort: validSort }); }}>
                <DropdownMenuRadioItem value="recommended">{uiT("Default order")}</DropdownMenuRadioItem><DropdownMenuRadioItem value="name">{uiT("Name: A–Z")}</DropdownMenuRadioItem><DropdownMenuRadioItem value="context">{uiT("Context length")}</DropdownMenuRadioItem>
              </DropdownMenuRadioGroup></DropdownMenuContent>
            </DropdownMenu></div>
          </div>
        </div>

        {(providersSelected.length > 0 || hasCapabilities) && <div className="flex flex-wrap gap-2 pt-3" aria-label={uiT("Active model filters")}>
          {capabilityGroups.flatMap(group => group.options.filter(([value]) => capabilities[group.id].includes(value)).map(([value, label]) => <Button key={`${group.id}-${value}`} variant="secondary" size="sm" aria-label={isZh ? uiF("Remove {0} {1} filter", [uiT(label), group.id === 'input' ? '输入' : group.id === 'output' ? '输出' : '能力']) : uiF("Remove {0} {1} filter", [label, group.id])} onClick={() => toggleCapability(group.id, value)}>{group.id === 'features' ? uiT(label) : `${uiT(group.id === 'input' ? 'Input' : 'Output')}: ${uiT(label)}`}<X size={12} aria-hidden="true" /></Button>))}
          {providersSelected.map(provider => <Button key={provider} variant="secondary" size="sm" aria-label={uiF("Remove {0} provider filter", [provider])} onClick={() => { syncCatalogUrl({ providers: providersSelected.filter(value => value !== provider) }); setLimit(20); }}>{uiT("Provider:")}{" "}{provider}<X size={12} aria-hidden="true" /></Button>)}
        </div>}
        <div className="models-results-heading"><span aria-live="polite">{filtered.length.toLocaleString(readUILocale())} {filtered.length === 1 ? uiT("model") : uiT("models")}</span>{filtered.length > 0 && (providersSelected.length > 0 || hasCapabilities || query) && <Button variant="ghost" size="sm" onClick={clearAllFilters}>{uiT("Clear filters")}</Button>}</div>
        {filtered.length === 0 ? <Empty className="models-empty"><EmptyHeader><EmptyMedia variant="icon"><Search aria-hidden="true"/></EmptyMedia><EmptyTitle>{uiT("No matching models")}</EmptyTitle><EmptyDescription>{uiT("Try another search or remove a filter.")}</EmptyDescription></EmptyHeader>{(providersSelected.length > 0 || hasCapabilities || query) && <EmptyContent><Button variant="outline" onClick={clearAllFilters}>{uiT("Clear filters")}</Button></EmptyContent>}</Empty> : <div className="models-cards">
          {visible.map(model => {
            const cardTitle = titles.get(model.id) ?? model.id;
            const snapshot = catalogSnapshot(cardTitle);
            const rawDesc = model.catalog?.description?.trim();
            const hasHanDesc = /\p{Script=Han}/u.test(rawDesc ?? '');
            const showDesc = publicMode && rawDesc && (isZh ? hasHanDesc : !hasHanDesc) && !repeatsModelName(rawDesc, cardTitle, model);
            const price = showUnitPricing(model) ? model.customer_unit_pricing : model.customer_pricing;
            const media = showUnitPricing(model) ? model.customer_unit_pricing?.media_tariffs : undefined;
            const free = !media?.length && !isVideoModel(model) && isFreeTariff(price);
            const contextText = model.catalog?.context_length != null
              ? `${new Intl.NumberFormat('en-US', { notation: 'compact', maximumFractionDigits: 2 }).format(model.catalog.context_length)} ${uiT("context")}`
              : null;
            const maxOutputText = model.catalog?.max_completion_tokens != null
              ? `${new Intl.NumberFormat('en-US', { notation: 'compact', maximumFractionDigits: 2 }).format(model.catalog.max_completion_tokens)} ${uiT("max output", "最大输出")}`
              : null;
            const modalities = (group: 'input' | 'output') =>
              modelCapabilityTags(model, group).map(label => uiT(label)).join(isZh ? '、' : ', ');
            const input = modalities('input');
            const output = modalities('output');
            const tags = modelCapabilityTags(model, 'features');
            const uncallable = isUncallable(model);
            const issues = readinessIssues(model);
            const missingProcurement = issues.includes('procurement_pricing_missing');
            const missingSelling = issues.includes('selling_price_missing');
            const detailHref = `${catalogPath}/${model.id.split('/').map(encodeURIComponent).join('/')}${catalogSearch}`;
            return <article key={model.id}>
              <Card className="models-card gap-0 shadow-none" onClick={event => { if (shouldIgnoreRowNavigation(event)) return; void navigate(detailHref); }}>
                <div className="models-card-header">
                  <ProviderLogo provider={modelIdentity(model)} />
                  <div className="models-card-identity">
                    <h2>
                      <Link className="models-card-title text-foreground" to={detailHref}>
                        {snapshot ? <>{cardTitle.slice(0, -snapshot.length)}<span className="models-card-version">{snapshot}</span></> : cardTitle}
                      </Link>
                    </h2>
                    {!catalogTitleIncludesId(cardTitle, model.id) && <code className="models-card-id">{model.id}</code>}
                  </div>
                </div>
                {(input || output) && <dl className="models-card-modalities">
                  {input && <div><dt>{uiT("Input")}</dt><dd>{input}</dd></div>}
                  {output && <div><dt>{uiT("Output")}</dt><dd>{output}</dd></div>}
                </dl>}
                {tags.length > 0 && (
                  <div className="models-card-tags" aria-label={uiT("Model capabilities")}>
                    {tags.map(tag => <Badge key={tag} variant="secondary" className="models-card-tag font-normal">{uiT(tag)}</Badge>)}
                  </div>
                )}
                {showDesc && <p className="models-description">{rawDesc}</p>}
                <div className="models-card-footer">
                  <div className="models-card-rates">
                    {uncallable ? (
                      <span>{readinessBadgeText(model, uiT, isPlatformAdmin)}</span>
                    ) : model.billing_source === 'own_api_key' ? (
                      <span>{uiT("No Niu charge")}</span>
                    ) : price?.context_tiers?.length && !free ? (
                      <span>{uiT('Context tiers')}</span>
                    ) : free ? (
                      <span>{uiT("Free")}</span>
                    ) : price?.prompt_rate != null && price.completion_rate != null ? (
                      <>
                        <span><strong>{formatTokenRate(price, price.prompt_rate)}</strong>{uiT("/M input tokens")}</span>
                        <span><strong>{formatTokenRate(price, price.completion_rate)}</strong>{uiT("/M output tokens")}</span>
                      </>
                    ) : null}
                    {!uncallable && model.billing_source !== 'own_api_key' && !!media?.length && <span>{media.length === 1 ? <MediaUnitRate tariff={media[0]} /> : uiT("Media rates")}</span>}
                    {!uncallable && model.billing_source !== 'own_api_key' && requestCharges(price).map(charge => <span key={charge.label}>{uiT(charge.label)} · {charge.amount}</span>)}
                  </div>
                  <div className="models-card-meta">
                    {(contextText || maxOutputText) && <div className="models-card-limits">
                      {contextText && <span>{contextText}</span>}
                      {maxOutputText && <span>{maxOutputText}</span>}
                    </div>}
                    {uncallable ? <>
                      {(missingSelling || missingProcurement) && <span className="models-card-status">{uiT("Not published")}</span>}
                      <div className="models-card-actions">
                        {isPlatformAdmin && missingProcurement && <Link className="text-foreground underline underline-offset-2" to="/admin/providers">{uiT("Complete Provider rate")}</Link>}
                        {isPlatformAdmin && (missingSelling || issues.includes('zero_price_on_paid_route')) && <Link className="text-foreground underline underline-offset-2" to={pricingSetupHref(model)}>{uiT("Publish selling price")}</Link>}
                      </div>
                    </> : <>
                      {!hasGenerationOutput(model) && !canTryUnverifiedChat(model) &&
                        <span className="models-card-status">{uiT("Preview not supported")}</span>}
                      <div className="models-card-actions">
                        {(() => {
                          const trial = modelTrialLabels(model, uiT);
                          return <>
                            {(hasChatOutput(model) || canTryUnverifiedChat(model)) && (needsApiKey
                              ? <Button type="button" variant="outline" size="sm" className="models-card-try" onClick={event => { pendingTryTriggerRef.current = event.currentTarget; quickKey.setError(''); setPendingTry({ model, kind: 'chat' }); }}>{trial.chat}</Button>
                              : <Button asChild variant="outline" size="sm" className="models-card-try"><Link to={generationHref(model, 'chat')}>{trial.chat}</Link></Button>)}
                            {isVideoModel(model) && (needsApiKey
                              ? <Button type="button" variant="outline" size="sm" className="models-card-try" onClick={event => { pendingTryTriggerRef.current = event.currentTarget; quickKey.setError(''); setPendingTry({ model, kind: 'video' }); }}>{trial.video}</Button>
                              : <Button asChild variant="outline" size="sm" className="models-card-try"><Link to={generationHref(model, 'video')}>{trial.video}</Link></Button>)}
                          </>;
                        })()}
                      </div>
                    </>}
                  </div>
                </div>
              </Card>
            </article>;
          })}
        </div>}
        {visible.length < filtered.length && <div className="models-load-more"><Button variant="outline" onClick={() => setLimit(value => value + 20)}>{uiT("Show more models")}</Button><span>{isZh ? `已显示 ${visible.length} / 共 ${filtered.length} 个` : `${visible.length} ${uiT("of")} ${filtered.length}`}</span></div>}
      </section>
    </div>}
    {selected ? <aside className="model-route-detail" aria-label={uiF("{0} route details", [selected.id])}>
      <Button asChild variant="ghost" size="sm" className="w-fit px-0"><Link to={catalogPath + catalogSearch}><ArrowLeft size={15} />{uiT("All models")}</Link></Button>
      <div className="model-route-detail-heading"><ProviderLogo provider={modelIdentity(selected)} size="small" /><DetailHeading className="min-w-0 break-words text-lg font-semibold">{selectedTitle}</DetailHeading></div>
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        {!catalogTitleIncludesId(selectedTitle, selected.id) && <code className="min-w-0 break-all text-sm text-muted-foreground">{selected.id}</code>}
        <Button type="button" variant="ghost" size="sm" aria-label={uiT("Copy model ID", "复制模型 ID")} onClick={() => void copyModelId()}><Clipboard size={14} aria-hidden="true" />{modelIdFeedback?.model === selected.id && modelIdFeedback.copied ? uiT("Copied") : uiT("Copy")}</Button></div>
      {modelIdFeedback?.model === selected.id && !modelIdFeedback.copied && <p role="alert" className="error-text">{uiT("Clipboard access is unavailable. Select and copy the model ID instead.", "无法访问剪贴板，请选择并复制模型 ID。")}</p>}
      {selected.catalog?.description && !repeatsModelName(selected.catalog.description, selectedTitle, selected) && (showOriginalDescription ? <Collapsible open={descriptionOpen} onOpenChange={open => setExpandedDescription(open ? selectedId : null)} className="space-y-2">
        <CollapsibleTrigger asChild aria-controls="model-description"><Button ref={descriptionTriggerRef} variant="ghost" size="sm" className="px-0 scroll-mt-24">{descriptionOpen ? uiT('Hide original description', '收起原始说明') : uiT('Upstream model description', '上游模型说明')}<ChevronDown className={descriptionOpen ? 'rotate-180' : ''} size={14} aria-hidden="true" /></Button></CollapsibleTrigger>
        <CollapsibleContent id="model-description" className="break-words leading-6 [&_p+p]:mt-3 [&_a]:underline [&_a]:underline-offset-2"><ReactMarkdown remarkPlugins={[remarkGfm]} components={{a:({children,href}) => <a href={href} target="_blank" rel="noopener noreferrer">{children}</a>}}>{selected.catalog.description}</ReactMarkdown></CollapsibleContent>
      </Collapsible> : <Collapsible open={descriptionOpen} onOpenChange={open => setExpandedDescription(open ? selectedId : null)} className="space-y-2">
        <div ref={descriptionRef} id="model-description" className={`break-words leading-6 [&_p+p]:mt-3 [&_a]:underline [&_a]:underline-offset-2${descriptionOpen ? '' : ' line-clamp-2'}`}><ReactMarkdown remarkPlugins={[remarkGfm]} components={{a:({children,href}) => <a href={href} tabIndex={descriptionOpen ? undefined : -1} target="_blank" rel="noopener noreferrer">{children}</a>}}>{selected.catalog.description}</ReactMarkdown></div>
        {descriptionOverflow?.model === selectedId && descriptionOverflow.value && <CollapsibleTrigger asChild aria-controls="model-description"><Button ref={descriptionTriggerRef} variant="ghost" size="sm" className="px-0 scroll-mt-24">{descriptionOpen ? uiT("Show less") : uiT("Show more")}<ChevronDown className={descriptionOpen ? 'rotate-180' : ''} size={14} aria-hidden="true" /></Button></CollapsibleTrigger>}
      </Collapsible>)}
      {isUncallable(selected) ? (
        <Alert role="status">
          <AlertDescription className="space-y-1">
            <p className="font-medium text-foreground">{readinessBadgeText(selected, uiT)}</p>
            <p>{readinessDetailText(selected, isPlatformAdmin, uiT)}</p>
          </AlertDescription>
        </Alert>
      ) : selected.billing_source === 'own_api_key' ? (
        <p className="text-sm text-muted-foreground">{uiT("No Niu charge")}</p>
      ) : !selected.billing_source ? (
        <p className="text-sm text-muted-foreground">{uiT("Billing information is unavailable. Refresh the catalog or ask your administrator to confirm how usage is billed before sending a request.")}</p>
      ) : isVideoModel(selected) && !hasChatOutput(selected) && !selectedMedia?.length ? (
        <p className="text-sm text-muted-foreground">{uiT("Video cost is estimated before generation.", "生成前可查看视频费用估算。")}</p>
      ) : null}
      <dl className="model-route-facts">
        {!tieredPrice && (!selectedMedia?.length || selectedPrice?.prompt_rate != null) && selected.billing_source !== 'own_api_key' && (!isVideoModel(selected) || hasChatOutput(selected)) && <><div><dt>{uiT("Input price")}</dt><dd>{showUnitPricing(selected) ? uiF("{0} /M tokens", [formatExactUnitAtoms(selected.customer_unit_pricing!.prompt_rate, selected.customer_unit_pricing!.unit_name, selected.customer_unit_pricing!.display_precision)]) : selected.customer_pricing != null ? uiF("{0} /M tokens", [money(selected.customer_pricing.prompt_rate, selected.customer_pricing.currency)]) : uiT("Not published")}</dd></div>
        {showUnitPricing(selected) && selected.customer_unit_pricing?.cached_prompt_rate != null ? <div><dt>{uiT("Cache read price")}</dt><dd>{formatExactUnitAtoms(selected.customer_unit_pricing.cached_prompt_rate, selected.customer_unit_pricing.unit_name, selected.customer_unit_pricing.display_precision)}{" "}{uiT("/M tokens")}</dd></div> : selected.customer_pricing?.cached_prompt_rate != null ? <div><dt>{uiT("Cache read price")}</dt><dd>{money(selected.customer_pricing.cached_prompt_rate, selected.customer_pricing.currency)}{" "}{uiT("/M tokens")}</dd></div> : null}
        <div><dt>{uiT("Output price")}</dt><dd>{showUnitPricing(selected) ? uiF("{0} /M tokens", [formatExactUnitAtoms(selected.customer_unit_pricing!.completion_rate, selected.customer_unit_pricing!.unit_name, selected.customer_unit_pricing!.display_precision)]) : selected.customer_pricing != null ? uiF("{0} /M tokens", [money(selected.customer_pricing.completion_rate, selected.customer_pricing.currency)]) : uiT("Not published")}</dd></div></>}
        {selected.billing_source !== 'own_api_key' && selectedMedia?.map(tariff => <div key={JSON.stringify([tariff.channel, tariff.resolution, tariff.reference_video])}>
          <dt>{tariff.channel} · {tariff.resolution} · {uiT(tariff.reference_video ? 'With reference video' : 'No reference video')}</dt>
          <dd><MediaUnitRate tariff={tariff} /></dd>
        </div>)}
        {selected.billing_source !== 'own_api_key' && requestCharges(showUnitPricing(selected) ? selected.customer_unit_pricing : selected.customer_pricing).map(charge =>
          <div key={charge.label}><dt>{uiT(charge.label)}</dt><dd>{charge.amount}</dd></div>)}
        {selected.catalog?.context_length != null && <div><dt>{uiT("Context length")}</dt><dd>{selected.catalog.context_length.toLocaleString(readUILocale())}{" "}{uiT("tokens")}</dd></div>}
        {selected.catalog?.max_completion_tokens != null && <div><dt>{uiT("Maximum output")}</dt><dd>{selected.catalog.max_completion_tokens.toLocaleString(readUILocale())}{" "}{uiT("tokens")}</dd></div>}
        {!!capabilityValues(selected,'input').length && <div><dt>{uiT("Input modalities")}</dt><dd>{formatModalityList(capabilityValues(selected,'input'), isZh)}</dd></div>}
        {!!capabilityValues(selected,'output').length && <div><dt>{uiT("Output modalities")}</dt><dd>{formatModalityList(capabilityValues(selected,'output'), isZh)}</dd></div>}

        {modelProviderName(selected) && <div><dt>{uiT("Provider")}</dt><dd>{modelProviderName(selected)}</dd></div>}
        {selected.upstream_model && selected.upstream_model !== selected.id && <div><dt>{uiT("Upstream model")}</dt><dd>{selected.upstream_model}</dd></div>}
      </dl>
      {tieredPrice && selected.billing_source !== 'own_api_key' && <ContextTariff price={tieredPrice} />}
      {isUncallable(selected) ? (
        isPlatformAdmin ? (() => {
          const issues = readinessIssues(selected);
          const coolingDown = issues.includes('credential_cooling_down');
          const missingProcurement = issues.includes('procurement_pricing_missing');
          const zeroPrice = issues.includes('zero_price_on_paid_route');
          const needsSellingPrice =
            issues.includes('selling_price_missing') ||
            zeroPrice;
          return <div className="model-route-cta">
            {coolingDown && <Button asChild variant={needsSellingPrice ? 'outline' : 'default'}><Link to="/admin/providers">{uiT("Inspect Provider cooldown", "查看供应商冷却状态")}</Link></Button>}
            {missingProcurement && !coolingDown && <Button asChild variant={needsSellingPrice ? 'outline' : 'default'}><Link to="/admin/providers">{uiT("Complete Provider rate")}</Link></Button>}
            {needsSellingPrice && <Button asChild><Link to={pricingSetupHref(selected)}>{zeroPrice ? uiT("Update selling price", "更新售价") : uiT("Publish selling price")}</Link></Button>}
          </div>;
        })() : null
      ) : <>
        {canTryUnverifiedChat(selected) ? <p className="text-sm text-muted-foreground">{uiT("Support unverified")}</p>
          : !hasGenerationOutput(selected) && <p className="text-sm text-muted-foreground">{uiT("This model is not configured for a supported generation preview.")}</p>}
        {needsApiKey && (
          <p className="text-sm text-muted-foreground" role="status">
            {canWrite
              ? uiT("No active API key in this workspace yet. Trying a model lets you auto-create a default Playground key in one click.", "当前工作空间暂无可用 API 密钥，点击试用时可一键自动创建默认「Playground」密钥。")
              : uiT("No active API key in this workspace yet. Ask a workspace administrator to create one before trying models.", "当前工作空间暂无可用 API 密钥，请联系工作空间管理员创建后再试用模型。")}
          </p>
        )}
        <div className="model-route-cta">
          {(() => {
            const trial = modelTrialLabels(selected, uiT);
            return <>
              {(hasChatOutput(selected) || canTryUnverifiedChat(selected)) && (needsApiKey
                ? <Button type="button" onClick={event => { pendingTryTriggerRef.current = event.currentTarget; quickKey.setError(''); setPendingTry({ model: selected, kind: 'chat' }); }}>{trial.chat}</Button>
                : <Button asChild><Link to={generationHref(selected, 'chat')}>{trial.chat}</Link></Button>)}
              {!hasGenerationOutput(selected) && <Button asChild variant={canTryUnverifiedChat(selected) ? 'outline' : 'default'}><a href={`${import.meta.env.BASE_URL}docs/api/explorer/`}>{uiT("View API reference")}</a></Button>}
              {isVideoModel(selected) && (needsApiKey
                ? <Button type="button" variant={hasChatOutput(selected) ? 'outline' : 'default'} onClick={event => { pendingTryTriggerRef.current = event.currentTarget; quickKey.setError(''); setPendingTry({ model: selected, kind: 'video' }); }}>{trial.video}</Button>
                : <Button asChild variant={hasChatOutput(selected) ? 'outline' : 'default'}><Link to={generationHref(selected, 'video')}>{trial.video}</Link></Button>)}
            </>;
          })()}
          {publicMode ? (
            <Button asChild variant="outline"><Link to="/login?returnTo=%2Fworkspaces%2Fdefault%2Fkeys%2Fnew">{uiT("Sign in to get an API key", "登录获取 API 密钥")}<KeyRound size={15} /></Link></Button>
          ) : (
            <Button asChild variant="outline"><Link to={`${workspacePath}/keys/new`}>{uiT("Create an API key")}<KeyRound size={15} /></Link></Button>
          )}
        </div>
        {(() => {
          const quickStart = quickStartForModel(selected, uiT);
          if (!quickStart) return null;
          return (
            <>
              <ConnectQuickStart
                key={selected.id}
                baseUrl={baseUrl}
                model={selected.id}
                kind={quickStart.kind}
                targets={quickStart.kind === 'chat' ? quickStart.targets : undefined}
                curlProtocol={quickStart.kind === 'chat' ? quickStart.curlProtocol : undefined}
                defaultTab="curl"
                preferExactModel
                title={quickStart.title}
              />
              <p className="model-route-example-note">{uiT("Set")}{" "}<code>NIU_API_KEY</code>{" "}{uiT("and run this request. The selected model ID is already filled in; a successful call generates output and may incur charges.")}</p>
            </>
          );
        })()}
      </>}
      {!publicMode && <Link className="model-activity-link" to={`${workspacePath}/executions?modelAlias=${encodeURIComponent(selected.id)}`}>{uiT("View requests for this model")}</Link>}
    </aside> : selectedId ? <Empty className="models-empty"><EmptyHeader><EmptyMedia variant="icon"><Boxes aria-hidden="true"/></EmptyMedia><EmptyTitle><DetailHeading>{uiT("Model unavailable")}</DetailHeading></EmptyTitle><EmptyDescription>{uiT("This model is no longer in the catalog.")}</EmptyDescription></EmptyHeader><EmptyContent><Button asChild variant="outline"><Link to={catalogPath + catalogSearch}>{uiT("Browse models")}</Link></Button></EmptyContent></Empty> : null}
    <QuickKeyDialog
      open={Boolean(pendingTry)}
      onOpenChange={open => { if (!open) setPendingTry(null); }}
      mode="try"
      trialModels={pendingTry ? [pendingTry.model.id] : undefined}
      workspaceName={workspace?.name}
      canWrite={canWrite}
      workspaceRoot={workspacePath}
      returnTo={pendingTry ? generationHref(pendingTry.model, pendingTry.kind) : undefined}
      busy={quickKey.busy}
      error={quickKey.error}
      onQuickCreate={() => void handleQuickCreateAndTry()}
      triggerRef={pendingTryTriggerRef}
    />
  </div>;
}
