import { useEffect, useMemo, useState } from 'react';
import { Link, useLocation, useNavigate } from 'react-router';
import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import {
  IconChevronDown,
  IconDeviceDesktop,
  IconLanguage,
  IconMoon,
  IconSearch,
  IconSun,
} from '@tabler/icons-react';
import NiuBrand from '@/components/NiuBrand';
import ProviderLogo from '@/components/ProviderLogo';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Skeleton } from '@/components/ui/skeleton';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { generationCapability } from '@/features/models/generation-capabilities';
import { capabilityValues } from '@/features/models/model-capabilities';
import { loadPublicCatalogModels } from '@/features/models/public-catalog';
import '@/features/models/models.css';
import {
  currencySymbol,
  formatExactUnitAtoms,
  formatRateMoney,
  money,
} from '@/lib/money';
import {
  catalogTitleIncludesId,
  catalogTitles,
  modelIdentity,
  modelProviderName,
} from '@/lib/providers';
import { useBranding } from '@/shell/branding';
import {
  useDashboardContext,
  type CustomerPricing,
  type CustomerTokenRates,
  type CustomerUnitPricing,
  type Model,
} from '@/shell/dashboard-context';
import type { RouteHandle } from '@/shell/router-context';
import { readTheme, saveTheme, subscribeTheme, type Theme } from '@/shell/theme';
import { useLocale, useLocale as useUILocale, type Locale } from '@/shell/ui-locale';
import { workspacePathSegment } from '@/shell/workspace-route';
import './pricing.css';

export const handle: RouteHandle = {
  destination: 'Global',
  title: { en: 'Pricing', zh: '定价' },
};

type CategoryFilter = 'all' | 'chat' | 'tools' | 'reasoning' | 'vision' | 'embeddings' | 'video';
type SortKey = 'default' | 'input_asc' | 'input_desc' | 'context_desc';

function zeroTokenRates(rates: CustomerTokenRates): boolean {
  return (
    rates.prompt_rate === '0' &&
    rates.completion_rate === '0' &&
    (rates.cached_prompt_rate ?? '0') === '0' &&
    (rates.cache_write_prompt_rate ?? '0') === '0' &&
    (rates.reasoning_completion_rate ?? '0') === '0'
  );
}

function isFreeTariff(price: CustomerPricing | CustomerUnitPricing | null | undefined): boolean {
  if (!price || !zeroTokenRates(price) || !price.context_tiers?.every(zeroTokenRates)) {
    return false;
  }
  return 'unit_name' in price
    ? (price.request_fee_atoms ?? '0') === '0' && (price.minimum_charge_atoms ?? '0') === '0'
    : (price.request_fee_nanos ?? '0') === '0' && (price.minimum_charge_nanos ?? '0') === '0';
}

function isVideoModel(model: Model): boolean {
  const cap = generationCapability(model, 'video');
  return (
    cap === true ||
    (cap === null &&
      /(?:^|\/|-)(?:seedance|wan2|kling|veo|sora|vidu|hailuo|luma|runway)(?:$|\/|-|\.)/i.test(
        model.id,
      ))
  );
}

function isEmbeddingModel(model: Model): boolean {
  const outputs = capabilityValues(model, 'output');
  if (outputs.includes('embeddings')) return true;
  return /(?:^|\/|-)(?:embedding|embeddings|embed)(?:$|\/|-|\.)/i.test(model.id);
}

function isVisionModel(model: Model): boolean {
  return capabilityValues(model, 'input').includes('image');
}

function hasFeature(model: Model, feature: string): boolean {
  return capabilityValues(model, 'features').includes(feature);
}

function matchesCategory(model: Model, category: CategoryFilter): boolean {
  switch (category) {
    case 'all':
      return true;
    case 'chat':
      return generationCapability(model, 'chat') !== false && !isVideoModel(model) && !isEmbeddingModel(model);
    case 'tools':
      return hasFeature(model, 'tools');
    case 'reasoning':
      return hasFeature(model, 'reasoning');
    case 'vision':
      return isVisionModel(model);
    case 'embeddings':
      return isEmbeddingModel(model);
    case 'video':
      return isVideoModel(model);
  }
}

function activePricing(
  model: Model,
  billingMode: 'currency' | 'credits',
): CustomerPricing | CustomerUnitPricing | null {
  if (model.customer_unit_pricing && (billingMode === 'credits' || !model.customer_pricing)) {
    return model.customer_unit_pricing;
  }
  return model.customer_pricing ?? model.customer_unit_pricing ?? null;
}

function promptRateBigInt(model: Model, billingMode: 'currency' | 'credits'): bigint | null {
  const price = activePricing(model, billingMode);
  if (!price?.prompt_rate) return null;
  try {
    return BigInt(price.prompt_rate);
  } catch {
    return null;
  }
}

function formatTokenRate(
  raw: string | null | undefined,
  price: CustomerPricing | CustomerUnitPricing,
  freeLabel: string,
): { text: string; title?: string } {
  if (raw == null || raw === '') return { text: '—' };
  if ('unit_name' in price) {
    if (raw === '0' && isFreeTariff(price)) return { text: freeLabel };
    const formatted = formatExactUnitAtoms(raw, price.unit_name, price.display_precision);
    return { text: formatted, title: formatted };
  }
  if (raw === '0' && isFreeTariff(price)) return { text: freeLabel };
  return {
    text: formatRateMoney(raw, price.currency),
    title: money(raw, price.currency),
  };
}

function formatContextLength(length: number | null | undefined): string {
  if (length == null || !Number.isFinite(length) || length <= 0) return '—';
  return new Intl.NumberFormat('en-US', {
    notation: 'compact',
    maximumFractionDigits: 1,
  }).format(length);
}

function pricingCapabilities(model: Model, t: (en: string, zh: string) => string): string[] {
  const tags: string[] = [];
  if (isVideoModel(model)) {
    tags.push(t('Video', '视频'));
  } else if (isEmbeddingModel(model)) {
    tags.push(t('Embeddings', '向量嵌入'));
  } else {
    tags.push(t('Chat', '对话'));
  }
  if (hasFeature(model, 'tools')) tags.push(t('Tools', '工具'));
  if (hasFeature(model, 'reasoning')) tags.push(t('Reasoning', '推理'));
  if (isVisionModel(model)) tags.push(t('Vision', '视觉'));
  return tags.slice(0, 3);
}

function PricingTableSkeleton({ label }: { label: string }) {
  return (
    <div className="space-y-3 pt-2" role="status" aria-label={label}>
      {Array.from({ length: 8 }).map((_, index) => (
        <div key={index} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-3 border-b border-border/50 py-3 sm:grid-cols-[minmax(180px,2fr)_1fr_auto_auto] lg:grid-cols-[minmax(180px,2fr)_1fr_80px_100px_100px_100px] sm:gap-4">
          <div className="flex min-w-0 items-center gap-2.5">
            <Skeleton className="h-7 w-7 rounded-md shrink-0" />
            <div className="min-w-0 flex-1 space-y-1.5">
              <Skeleton className="h-3.5 w-32 max-w-full" />
              <Skeleton className="h-3 w-44 max-w-full" />
            </div>
          </div>
          <Skeleton className="hidden h-5 w-24 sm:block" />
          <Skeleton className="hidden h-4 w-12 ml-auto lg:block" />
          <Skeleton className="hidden h-4 w-16 ml-auto lg:block" />
          <Skeleton className="h-4 w-16 ml-auto" />
          <Skeleton className="hidden h-4 w-16 ml-auto sm:block" />
        </div>
      ))}
    </div>
  );
}

export default function PublicPricingRoute() {
  const navigate = useNavigate();
  const { t: uiT, format: uiF } = useUILocale();
  const { locale, setLocale, t } = useLocale();
  const { settings: branding, logo } = useBranding();
  const { token, workspaces } = useDashboardContext();
  const location = useLocation();

  const [theme, setTheme] = useState<Theme>(readTheme);
  const [models, setModels] = useState<Model[] | null>(null);
  const [billingMode, setBillingMode] = useState<'currency' | 'credits'>('currency');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [retryTick, setRetryTick] = useState(0);
  const [scrolled, setScrolled] = useState(false);

  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<CategoryFilter>('all');
  const [sort, setSort] = useState<SortKey>('default');

  useEffect(() => subscribeTheme(() => setTheme(readTheme())), []);

  useEffect(() => {
    document.title = `${t('Pricing', '定价')} · ${branding.display_name}`;
  }, [branding.display_name, t]);

  useEffect(() => {
    const syncScroll = () => setScrolled(window.scrollY > 8);
    syncScroll();
    window.addEventListener('scroll', syncScroll, { passive: true });
    return () => window.removeEventListener('scroll', syncScroll);
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    setError(null);
    void loadPublicCatalogModels({
      signal: controller.signal,
      force: retryTick > 0,
    })
      .then(result => {
        if (controller.signal.aborted) return;
        setModels(result.models);
        setBillingMode(result.billingMode);
        setLoading(false);
      })
      .catch(err => {
        if (controller.signal.aborted) return;
        setError(
          err instanceof Error && err.message
            ? err.message
            : 'Could not load model pricing.',
        );
        setLoading(false);
      });
    return () => controller.abort();
  }, [retryTick]);

  const workspaceSlug = useMemo(() => {
    if (!token || workspaces.length === 0) return null;
    return workspacePathSegment(workspaces[0], workspaces);
  }, [token, workspaces]);

  const dashboardHref = workspaceSlug
    ? `/workspaces/${encodeURIComponent(workspaceSlug)}/`
    : '/workspaces';
  const modelsNavHref = workspaceSlug
    ? `/workspaces/${encodeURIComponent(workspaceSlug)}/models`
    : '/models';
  const currentPath = `${location.pathname}${location.search}${location.hash}`;
  const signInHref = `/login?returnTo=${encodeURIComponent(currentPath)}`;

  const publishedCurrency = useMemo(() => {
    for (const model of models ?? []) {
      const code = model.customer_pricing?.currency;
      if (code) return code;
    }
    return null;
  }, [models]);

  const publishedUnitName = useMemo(() => {
    for (const model of models ?? []) {
      const name = model.customer_unit_pricing?.unit_name;
      if (name) return name;
    }
    return null;
  }, [models]);

  const billingLabel = useMemo(() => {
    if (billingMode === 'credits') {
      return publishedUnitName ?? t('Credits', '额度');
    }
    if (publishedCurrency) {
      const sym = currencySymbol(publishedCurrency);
      return sym && sym !== publishedCurrency ? `${publishedCurrency} (${sym})` : publishedCurrency;
    }
    return t('Platform currency', '平台计费币种');
  }, [billingMode, publishedCurrency, publishedUnitName, t]);

  const titles = useMemo(() => catalogTitles(models ?? []), [models]);
  const filteredModels = useMemo(() => {
    const source = models ?? [];
    const needle = query.trim().toLowerCase();
    const matched = source.filter(model => {
      if (!matchesCategory(model, category)) return false;
      if (!needle) return true;
      const title = (titles.get(model.id) ?? model.id).toLowerCase();
      const provider = (modelProviderName(model) ?? '').toLowerCase();
      return (
        model.id.toLowerCase().includes(needle) ||
        title.includes(needle) ||
        provider.includes(needle)
      );
    });

    const sorted = [...matched];
    if (sort === 'input_asc' || sort === 'input_desc') {
      sorted.sort((left, right) => {
        const leftRate = promptRateBigInt(left, billingMode);
        const rightRate = promptRateBigInt(right, billingMode);
        if (leftRate === null && rightRate === null) return left.id.localeCompare(right.id);
        if (leftRate === null) return 1;
        if (rightRate === null) return -1;
        if (leftRate === rightRate) return left.id.localeCompare(right.id);
        return sort === 'input_asc'
          ? leftRate < rightRate ? -1 : 1
          : leftRate > rightRate ? -1 : 1;
      });
    } else if (sort === 'context_desc') {
      sorted.sort((left, right) => {
        const leftCtx = left.catalog?.context_length ?? -1;
        const rightCtx = right.catalog?.context_length ?? -1;
        if (leftCtx === rightCtx) return left.id.localeCompare(right.id);
        return rightCtx - leftCtx;
      });
    }
    return sorted;
  }, [models, query, category, sort, billingMode, titles]);

  const themeLabel =
    theme === 'light'
      ? t('Light', '浅色')
      : theme === 'dark'
        ? t('Dark', '深色')
        : t('System', '跟随系统');

  const categoryLabels: Record<CategoryFilter, string> = {
    all: t('All models', '全部模型'),
    chat: t('Chat & text', '文本与对话'),
    tools: t('Tool calling', '工具调用'),
    reasoning: t('Reasoning', '推理'),
    vision: t('Vision input', '视觉输入'),
    embeddings: t('Embeddings', '向量嵌入'),
    video: t('Video', '视频'),
  };

  const sortLabels: Record<SortKey, string> = {
    default: t('Default order', '默认排序'),
    input_asc: t('Input rate: low to high', '输入价格：低到高'),
    input_desc: t('Input rate: high to low', '输入价格：高到低'),
    context_desc: t('Context window: largest', '上下文：从大到小'),
  };

  const brandNode =
    branding.display_name === 'Niu' && !branding.logo_data_url ? (
      <NiuBrand locale={locale} />
    ) : (
      <>
        <img src={logo} alt="" />
        <span>{branding.display_name}</span>
      </>
    );

  const hasActiveFilters = query.trim().length > 0 || category !== 'all';

  return (
    <div className="public-models-shell">
      <header className="public-models-topbar" data-scrolled={scrolled ? 'true' : undefined}>
        <div className="public-models-brand-group">
          <Link
            className="public-models-brand"
            to="/"
            aria-label={uiF('{0} home', [branding.display_name])}
          >
            {brandNode}
          </Link>
          <nav aria-label={t('Public resources', '公开导航')} className="public-models-nav">
            <Button asChild variant="ghost" size="sm">
              <Link to={modelsNavHref}>{t('Models', '模型')}</Link>
            </Button>
            <Button asChild variant="secondary" size="sm">
              <Link to="/pricing" aria-current="page">
                {t('Pricing', '定价')}
              </Link>
            </Button>
            <Button asChild variant="ghost" size="sm">
              <a href="/docs/">{t('Docs', '文档')}</a>
            </Button>
          </nav>
        </div>
        <div className="public-models-actions">
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button type="button" variant="ghost" size="sm" aria-label={uiT('Language')}>
                <IconLanguage size={16} aria-hidden="true" />
                <span className="public-models-control-label">
                  {locale === 'zh-CN' ? '简体中文' : 'English'}
                </span>
                <IconChevronDown size={14} aria-hidden="true" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuRadioGroup
                value={locale}
                onValueChange={value => setLocale(value as Locale)}
              >
                <DropdownMenuRadioItem value="en">English</DropdownMenuRadioItem>
                <DropdownMenuRadioItem value="zh-CN">简体中文</DropdownMenuRadioItem>
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button type="button" variant="ghost" size="sm" aria-label={uiT('Color mode')}>
                {theme === 'light' ? (
                  <IconSun size={16} aria-hidden="true" />
                ) : theme === 'dark' ? (
                  <IconMoon size={16} aria-hidden="true" />
                ) : (
                  <IconDeviceDesktop size={16} aria-hidden="true" />
                )}
                <span className="public-models-control-label">{themeLabel}</span>
                <IconChevronDown size={14} aria-hidden="true" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuRadioGroup
                value={theme}
                onValueChange={value => saveTheme(value as Theme)}
              >
                <DropdownMenuRadioItem value="system">
                  <IconDeviceDesktop size={16} aria-hidden="true" />
                  {t('System', '跟随系统')}
                </DropdownMenuRadioItem>
                <DropdownMenuRadioItem value="light">
                  <IconSun size={16} aria-hidden="true" />
                  {t('Light', '浅色')}
                </DropdownMenuRadioItem>
                <DropdownMenuRadioItem value="dark">
                  <IconMoon size={16} aria-hidden="true" />
                  {t('Dark', '深色')}
                </DropdownMenuRadioItem>
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>
          <Button asChild size="sm">
            <Link to={token ? dashboardHref : signInHref}>
              {token ? t('Dashboard', '控制台') : t('Sign in', '登录')}
            </Link>
          </Button>
        </div>
      </header>

      <main id="dashboard-content" tabIndex={-1} className="public-models-main">
        <div className="public-pricing-hero">
          <div className="public-pricing-hero-copy">
            <h1>{t('Pricing', '定价')}</h1>
            <p>
              {t(
                'Published pay-as-you-go rates from the live catalog. No platform subscription fee.',
                '来自实时目录的公开按量费率，无平台订阅月费。',
              )}
            </p>
          </div>
          <div className="public-pricing-hero-actions">
            <Button asChild variant="outline" size="sm">
              <a href="/docs/guides/api-quickstart/">{t('API quickstart', 'API 快速接入')}</a>
            </Button>
            <Button asChild size="sm">
              <Link to={token ? dashboardHref : signInHref}>
                {token ? t('Open workspace', '进入工作空间') : t('Get started', '开始使用')}
              </Link>
            </Button>
          </div>
        </div>

        <section className="public-pricing-facts" aria-label={t('Billing overview', '计费概览')}>
          <div className="public-pricing-fact">
            <h2 className="public-pricing-fact-title">{t('Pay-as-you-go', '按量透明计费')}</h2>
            <p className="public-pricing-fact-body">
              {t(
                'Zero monthly platform fee. Requests settle strictly on verified usage at the published retail schedule.',
                '零平台月费，仅按真实结算用量与当前公开零售价扣费。',
              )}
            </p>
          </div>
          <div className="public-pricing-fact">
            <h2 className="public-pricing-fact-title">
              {t('Billing currency', '计费币种与精度')} · {billingLabel}
            </h2>
            <p className="public-pricing-fact-body">
              {t(
                'Pay only for actual settled usage. Holds from failed non-executing requests release automatically.',
                '按实际结算用量扣费，未执行的失败请求自动释放预扣额度。',
              )}
            </p>
          </div>
          <div className="public-pricing-fact">
            <h2 className="public-pricing-fact-title">{t('One key, every surface', '一套密钥，全协议通用')}</h2>
            <p className="public-pricing-fact-body">
              {t(
                'Use one workspace API key across Chat, Responses, Messages, Embeddings, TypeScript SDK, and hosted MCP (/mcp).',
                '单个工作空间密钥即可调用 Chat、Responses、Messages、Embeddings、SDK 与免安装托管 MCP（/mcp）。',
              )}
            </p>
          </div>
        </section>

        <section aria-label={t('Model rates', '模型费率表')}>
          <div className="public-pricing-toolbar">
            <div className="models-search">
              <IconSearch size={16} aria-hidden="true" />
              <Input
                aria-label={t('Search models by name or ID', '按名称或模型 ID 搜索')}
                placeholder={t('Search models by name or ID…', '按名称或模型 ID 搜索…')}
                value={query}
                onChange={event => setQuery(event.target.value)}
              />
            </div>
            <div className="public-pricing-controls">
              <div className="public-pricing-filter-menu">
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button
                      type="button"
                      variant="outline"
                      className="w-full justify-between font-normal"
                      aria-label={t('Filter by capability', '按能力筛选')}
                    >
                      <span className="truncate">{categoryLabels[category]}</span>
                      <IconChevronDown size={15} className="shrink-0" aria-hidden="true" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end" className="w-[var(--radix-dropdown-menu-trigger-width)]">
                    <DropdownMenuRadioGroup
                      value={category}
                      onValueChange={value => setCategory(value as CategoryFilter)}
                    >
                      {(Object.keys(categoryLabels) as CategoryFilter[]).map(key => (
                        <DropdownMenuRadioItem key={key} value={key}>
                          {categoryLabels[key]}
                        </DropdownMenuRadioItem>
                      ))}
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
              <div className="public-pricing-sort-menu">
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button
                      type="button"
                      variant="outline"
                      className="w-full justify-between font-normal"
                      aria-label={t('Sort models', '排序方式')}
                    >
                      <span className="truncate">{sortLabels[sort]}</span>
                      <IconChevronDown size={15} className="shrink-0" aria-hidden="true" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end" className="w-[var(--radix-dropdown-menu-trigger-width)]">
                    <DropdownMenuRadioGroup
                      value={sort}
                      onValueChange={value => setSort(value as SortKey)}
                    >
                      {(Object.keys(sortLabels) as SortKey[]).map(key => (
                        <DropdownMenuRadioItem key={key} value={key}>
                          {sortLabels[key]}
                        </DropdownMenuRadioItem>
                      ))}
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
            </div>
          </div>

          <div className="public-pricing-meta-bar">
            <span aria-live="polite" className="tabular-nums">
              {loading
                ? t('Loading published rates…', '正在加载公开费率…')
                : `${filteredModels.length.toLocaleString(locale)} ${filteredModels.length === 1 ? uiT('model') : uiT('models')}`}
            </span>
            <div className="flex items-center gap-3">
              <span>{t('Token rates per 1M tokens', 'Token 费率单位：每百万 tokens')}</span>
              {hasActiveFilters && (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    setQuery('');
                    setCategory('all');
                  }}
                >
                  {t('Clear filters', '清除筛选')}
                </Button>
              )}
            </div>
          </div>

          {loading ? (
            <PricingTableSkeleton label={t('Loading pricing', '正在加载费率')} />
          ) : error ? (
            <Alert variant="destructive">
              <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
                <span>
                  {error === 'Invalid model catalog response.'
                    ? t('Invalid model catalog response.', '模型目录响应无效。')
                    : t('Could not load published model pricing.', '无法加载公开模型费率。')}
                </span>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => setRetryTick(value => value + 1)}
                >
                  {t('Retry', '重试')}
                </Button>
              </AlertDescription>
            </Alert>
          ) : filteredModels.length === 0 ? (
            <Empty className="public-pricing-empty">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <IconSearch aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle>
                  {hasActiveFilters
                    ? t('No matching models', '没有匹配的模型')
                    : t('No published model rates yet', '暂无已发布的模型费率')}
                </EmptyTitle>
                <EmptyDescription>
                  {hasActiveFilters
                    ? t(
                        'Try a different model name, provider, or capability filter.',
                        '请尝试其他模型名称、供应商或能力筛选条件。',
                      )
                    : t(
                        'Published retail rates appear here automatically once models are enabled on this installation.',
                        '当此实例启用并发布模型零售价后，费率将自动展示在此处。',
                      )}
                </EmptyDescription>
              </EmptyHeader>
              {hasActiveFilters && (
                <EmptyContent>
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => {
                      setQuery('');
                      setCategory('all');
                    }}
                  >
                    {t('Clear filters', '清除筛选')}
                  </Button>
                </EmptyContent>
              )}
            </Empty>
          ) : (
            <div className="public-pricing-table-wrap">
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>{t('Model', '模型')}</TableHead>
                    <TableHead className="hidden md:table-cell">{t('Capabilities', '能力')}</TableHead>
                    <TableHead className="public-pricing-num hidden sm:table-cell">{t('Context', '上下文')}</TableHead>
                    <TableHead className="public-pricing-num">{t('Input / 1M', '输入 / 1M')}</TableHead>
                    <TableHead className="public-pricing-num hidden lg:table-cell">{t('Cache read / 1M', '缓存读取 / 1M')}</TableHead>
                    <TableHead className="public-pricing-num">{t('Output / 1M', '输出 / 1M')}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {filteredModels.map(model => {
                    const displayTitle = titles.get(model.id) ?? model.id;
                    const price = activePricing(model, billingMode);
                    const freeLabel = t('Free', '免费');
                    const inputRate = price
                      ? formatTokenRate(price.prompt_rate, price, freeLabel)
                      : { text: '—' };
                    const cacheReadRate = price
                      ? formatTokenRate(price.cached_prompt_rate, price, freeLabel)
                      : { text: '—' };
                    const embeddingOnly = isEmbeddingModel(model) && price?.completion_rate === '0';
                    const outputRate =
                      price && !embeddingOnly
                        ? formatTokenRate(price.completion_rate, price, freeLabel)
                        : { text: '—' };
                    const mediaTariff =
                      price && 'media_tariffs' in price ? price.media_tariffs?.[0] : undefined;
                    const mediaLabel = mediaTariff
                      ? formatExactUnitAtoms(
                          mediaTariff.price.amount_atoms,
                          mediaTariff.unit_name,
                          mediaTariff.display_precision,
                        )
                      : null;
                    const encodedModelId = model.id.split('/').map(encodeURIComponent).join('/');
                    const detailHref = `${modelsNavHref}/${encodedModelId}`;
                    const caps = pricingCapabilities(model, t);

                    return (
                      <TableRow
                        key={model.id}
                        className="cursor-pointer"
                        onClick={event => {
                          if (shouldIgnoreRowNavigation(event)) return;
                          void navigate(detailHref);
                        }}
                      >
                        <TableCell>
                          <div className="public-pricing-model-cell">
                            <ProviderLogo provider={modelIdentity(model)} size="default" />
                            <div className="public-pricing-model-meta">
                              <div className="public-pricing-model-title">
                                <Link
                                  to={detailHref}
                                  className="public-pricing-model-link"
                                  title={displayTitle}
                                >
                                  {displayTitle}
                                </Link>
                                {model.callable === false && (
                                  <Badge variant="outline" className="public-pricing-cap-badge shrink-0">
                                    {t('Not published', '未发布')}
                                  </Badge>
                                )}
                              </div>
                              {!catalogTitleIncludesId(displayTitle, model.id) && (
                                <span className="public-pricing-model-id" title={model.id}>
                                  {model.id}
                                </span>
                              )}
                            </div>
                          </div>
                        </TableCell>
                        <TableCell className="hidden md:table-cell">
                          <div className="public-pricing-caps">
                            {caps.map(label => (
                              <Badge
                                key={label}
                                variant="secondary"
                                className="public-pricing-cap-badge font-normal"
                              >
                                {label}
                              </Badge>
                            ))}
                          </div>
                        </TableCell>
                        <TableCell className="public-pricing-num hidden sm:table-cell text-muted-foreground">
                          {formatContextLength(model.catalog?.context_length)}
                        </TableCell>
                        <TableCell className="public-pricing-num" title={inputRate.title}>
                          {mediaLabel && isVideoModel(model) ? '—' : inputRate.text}
                        </TableCell>
                        <TableCell
                          className="public-pricing-num hidden lg:table-cell text-muted-foreground"
                          title={cacheReadRate.title}
                        >
                          {mediaLabel && isVideoModel(model) ? '—' : cacheReadRate.text}
                        </TableCell>
                        <TableCell
                          className="public-pricing-num"
                          title={mediaLabel ?? outputRate.title}
                        >
                          {mediaLabel && isVideoModel(model) ? mediaLabel : outputRate.text}
                        </TableCell>
                      </TableRow>
                    );
                  })}
                </TableBody>
              </Table>
            </div>
          )}

          <p className="public-pricing-footnote">
            {t(
              'Rates reflect live published pricing. Select any model to inspect context tiers, supported parameters, and request examples.',
              '以上为当前实时公开费率。点击任意模型可查看上下文阶梯费率、支持参数与调用示例。',
            )}
          </p>
        </section>
      </main>
    </div>
  );
}
