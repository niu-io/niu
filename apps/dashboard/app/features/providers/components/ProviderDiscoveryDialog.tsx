import { Link } from 'react-router';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import type { ProviderConnection, ProviderCredentialJobSummary } from '../api';
import { formatKeyIdentity, isKeyVerifying } from './key-display';
import { isScheduledTimeDue } from '../useScheduledDueRefresh';

export type ProviderDiscoveredModelDetail = {
  canonical_model_id: string;
  upstream_model: string;
  display_name?: string | null;
  stage: string;
  pricing_status: string;
  pricing_checked_at?: string | null;
  pricing_next_check_at?: string | null;
  pricing_attempt_count?: number;
  probe_attempt_count?: number;
  last_probe_at?: string | null;
  error_code?: string | null;
};

export type ProviderDiscoveryReceipt = {
  vendor_id: string;
  key_ordinal?: number | null;
  credential_hint?: string | null;
  credential_version?: number;
  enabled: boolean;
  verification_status: string;
  last_verified_at?: string | null;
  ready_models?: number;
  awaiting_pricing_models?: number;
  awaiting_official_reference_models?: number;
  status: string;
  discovered_count: number | null;
  error_code: string | null;
  http_status: number | null;
  last_attempt_at: string | null;
  last_completed_at: string | null;
  next_check_at: string | null;
};

export type ProviderDiscoverySummary = {
  status:
    | 'ready'
    | 'partial'
    | 'preparing'
    | 'empty'
    | 'paused'
    | 'timeout'
    | 'rate_limited'
    | 'region_restricted'
    | 'auth_failed'
    | 'unsupported'
    | 'incomplete'
    | 'error'
    | 'unknown';
  ready_models: number;
  preparing_models: number;
  awaiting_pricing_models?: number;
  awaiting_official_reference_models?: number;
  pricing_required_models?: number;
  checking_pricing_models: number;
  verifying_models: number;
  unavailable_models: number;
  discovered_models: number | null;
  discovered_models_detail?: ProviderDiscoveredModelDetail[];
  has_confirmed_receipt: boolean;
  credential_status:
    | 'verified'
    | 'saved'
    | 'paused'
    | 'invalid'
    | 'lookup_auth_failed'
    | 'mixed'
    | 'none';
  active_keys?: number;
  affected_keys?: number;
  rejected_keys?: number;
  timeout_keys?: number;
  rate_limited_keys?: number;
  region_restricted_keys?: number;
  empty_keys?: number;
  confirmed_keys?: number;
  last_attempt_at: string | null;
  last_completed_at: string | null;
  next_check_at: string | null;
  next_upcoming_check_at?: string | null;
  error_code: string | null;
  http_status: number | null;
  receipts?: ProviderDiscoveryReceipt[];
};

export type ProviderDiscoveryPresentation = {
  subtitle: string;
  actionKind: 'models' | 'result' | 'progress' | 'add_terms' | 'review_proposal';
  actionLabel: string;
  modelsHref: string;
};

type TranslateFn = (en: string, zh?: string) => string;
type FormatFn = (en: string, values: ReadonlyArray<string | number>) => string;

export function adminModelsHrefForProvider(providerSlugOrId: string): string {
  return `/admin/models?provider=${encodeURIComponent(providerSlugOrId)}`;
}

/**
 * Format an ISO-8601 timestamp cleanly using local calendar dates, correctly
 * handling crossings over local midnight (Today / Yesterday / Tomorrow / date).
 */
export function formatDiscoveryTimestamp(
  iso: string | null | undefined,
  locale: 'en' | 'zh-CN',
  t: TranslateFn,
): string | null {
  if (!iso) return null;
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  const now = new Date();
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startOfTarget = new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  const dayDiff = Math.round((startOfTarget - startOfToday) / 86_400_000);
  const hhmm = new Intl.DateTimeFormat(locale === 'zh-CN' ? 'zh-CN' : 'en-US', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(date);
  if (dayDiff === 0) {
    return `${t('Today', '今天')} ${hhmm}`;
  }
  if (dayDiff === -1) {
    return `${t('Yesterday', '昨天')} ${hhmm}`;
  }
  if (dayDiff === 1) {
    return `${t('Tomorrow', '明天')} ${hhmm}`;
  }
  return new Intl.DateTimeFormat(locale === 'zh-CN' ? 'zh-CN' : 'en-US', {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(date);
}

export function formatShortDiscoveryTime(
  iso: string | null | undefined,
  locale: 'en' | 'zh-CN',
): string | null {
  if (!iso) return null;
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  const now = new Date();
  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate();
  if (sameDay) {
    return new Intl.DateTimeFormat(locale === 'zh-CN' ? 'zh-CN' : 'en-US', {
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    }).format(date);
  }
  return new Intl.DateTimeFormat(locale === 'zh-CN' ? 'zh-CN' : 'en-US', {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(date);
}

export function resolveProviderDiscoveryPresentation({
  providerSlugOrId,
  discovery,
  authorizedWorkspaceName,
  readyModelsFallback,
  recoveringModelsFallback,
  configuredKeysFallback,
  keys,
  pendingJobs,
  t,
  format,
}: {
  providerSlugOrId: string;
  discovery?: ProviderDiscoverySummary | null;
  authorizedWorkspaceName?: string | null;
  readyModelsFallback?: number;
  recoveringModelsFallback?: number;
  configuredKeysFallback?: number;
  keys: ProviderConnection[];
  pendingJobs?: ProviderCredentialJobSummary[];
  t: TranslateFn;
  format: FormatFn;
}): ProviderDiscoveryPresentation {
  const modelsHref = adminModelsHrefForProvider(providerSlugOrId);
  const verifyingKey =
    (pendingJobs?.length ?? 0) > 0 || keys.some(k => isKeyVerifying(k));
  const readyCount = discovery?.ready_models ?? readyModelsFallback ?? 0;
  const preparingCount = discovery?.preparing_models ?? 0;
  const awaitingPricingCount = discovery?.awaiting_pricing_models ?? 0;
  const awaitingOfficialRefCount = discovery?.awaiting_official_reference_models ?? 0;
  const pricingRequiredCount = discovery?.pricing_required_models ?? 0;
  const checkingPricingCount = discovery?.checking_pricing_models ?? 0;
  const verifyingCount = discovery?.verifying_models ?? 0;
  const unavailableCount = discovery?.unavailable_models ?? 0;
  const recoveringCount = recoveringModelsFallback ?? 0;
  const receiptCount = discovery?.receipts?.length ?? 0;
  const activeKeyCount =
    discovery?.active_keys ??
    discovery?.receipts?.filter(r => r.enabled).length ??
    keys.filter(k => k.enabled).length;
  const keyCount = Math.max(
    keys.length,
    receiptCount,
    activeKeyCount,
    configuredKeysFallback ?? 0,
  );
  const allPaused =
    (keys.length > 0 && keys.every(k => !k.enabled && k.has_credential)) ||
    (receiptCount > 0 && (discovery?.receipts ?? []).every(r => !r.enabled)) ||
    (keyCount > 0 && discovery?.credential_status === 'paused');

  // 1. Available service stays prominent even during partial single-key issues (J1 126–127, L1 138–139).
  if (readyCount > 0) {
    const parts: string[] = [];
    if (preparingCount > 0 || recoveringCount > 0) {
      parts.push(
        readyCount === 1
          ? t('1 ready', '1 个可用')
          : format('{0} ready', [readyCount]),
      );
      if (checkingPricingCount > 0) {
        parts.push(format('{0} checking pricing', [checkingPricingCount]));
      } else if (verifyingCount > 0) {
        parts.push(format('{0} verifying', [verifyingCount]));
      } else if (preparingCount > 0) {
        parts.push(format('{0} preparing', [preparingCount]));
      }
      if (recoveringCount > 0) {
        parts.push(format('{0} recovering', [recoveringCount]));
      }
    } else {
      parts.push(
        readyCount === 1
          ? t('1 model ready', '1 个模型可用')
          : format('{0} models ready', [readyCount]),
      );
    }
    return {
      subtitle: parts.join(' · '),
      actionKind: 'models',
      actionLabel: t('View models', '查看模型'),
      modelsHref,
    };
  }

  // 2. All saved keys paused.
  if (allPaused) {
    return {
      subtitle: t('Paused · not receiving new requests', '已暂停 · 不再接收新请求'),
      actionKind: 'result',
      actionLabel: t('View result', '查看结果'),
      modelsHref,
    };
  }

  // 3. Genuinely no keys configured anywhere (never infer unconfigured from unknown/empty keys prop).
  if (
    keyCount === 0 &&
    !verifyingKey &&
    (!discovery || discovery.credential_status === 'none')
  ) {
    return {
      subtitle: t('API key not configured', 'API 密钥未配置'),
      actionKind: 'result',
      actionLabel: t('View result', '查看结果'),
      modelsHref,
    };
  }

  // 4. Models exist in preparing stages (W1 211: show authorized workspace + verifying).
  if (preparingCount > 0) {
    const subtitle = authorizedWorkspaceName
      ? format('Authorized {0} · Verifying models', [authorizedWorkspaceName])
      : checkingPricingCount > 0
        ? format('{0} checking pricing', [checkingPricingCount])
        : verifyingCount > 0
          ? format('{0} verifying', [verifyingCount])
          : format('{0} preparing', [preparingCount]);
    return {
      subtitle,
      actionKind: 'progress',
      actionLabel: t('View progress', '查看进度'),
      modelsHref,
    };
  }

  // 5. Known models needing purchase agreement or selling authorization (W1 207 / 212 / .77).
  //    Never present missing procurement terms as "Awaiting pricing" ("等待报价") or "Preparing"!
  if (pricingRequiredCount > 0 && awaitingPricingCount === 0) {
    return {
      subtitle: t('Purchase price saved · Authorization needed', '采购价已保存 · 待授权使用'),
      actionKind: 'review_proposal',
      actionLabel: t('Review proposal', '查看方案'),
      modelsHref,
    };
  }
  if (awaitingPricingCount > 0) {
    return {
      subtitle: t('Models discovered · Purchase price needed', '已查到模型 · 缺少采购价'),
      actionKind: 'add_terms',
      actionLabel: t('Add purchase price', '补充采购价'),
      modelsHref,
    };
  }
  if (awaitingOfficialRefCount > 0) {
    return {
      subtitle: t('Agreement saved · Awaiting official list price', '已保存约定 · 等待官方报价'),
      actionKind: 'result',
      actionLabel: t('View result', '查看结果'),
      modelsHref,
    };
  }
  if (unavailableCount > 0) {
    return {
      subtitle: format('{0} unavailable', [unavailableCount]),
      actionKind: 'models',
      actionLabel: t('View models', '查看模型'),
      modelsHref,
    };
  }

  // 6. Multi-key affected counts (L1 134–137): count each affected key once, never splice timestamps.
  const rejectedKeys = discovery?.rejected_keys ?? 0;
  const timeoutKeys = discovery?.timeout_keys ?? 0;
  const rateLimitedKeys = discovery?.rate_limited_keys ?? 0;
  const regionRestrictedKeys = discovery?.region_restricted_keys ?? 0;
  const affectedKeys = discovery?.affected_keys ?? 0;

  if (activeKeyCount > 1 && affectedKeys > 0) {
    if (rejectedKeys > 0 && rejectedKeys === affectedKeys) {
      return {
        subtitle:
          rejectedKeys === 1
            ? t('1 key failed auth during lookup', '1 把密钥查询时认证失败')
            : format('{0} keys failed auth during lookup', [rejectedKeys]),
        actionKind: 'result',
        actionLabel: t('View result', '查看结果'),
        modelsHref,
      };
    }
    if (timeoutKeys > 0 && timeoutKeys === affectedKeys) {
      return {
        subtitle:
          timeoutKeys === 1
            ? t('1 key timed out during lookup', '1 把密钥查询超时')
            : format('{0} keys timed out during lookup', [timeoutKeys]),
        actionKind: 'result',
        actionLabel: t('View result', '查看结果'),
        modelsHref,
      };
    }
    if (regionRestrictedKeys > 0 && regionRestrictedKeys === affectedKeys) {
      return {
        subtitle:
          regionRestrictedKeys === 1
            ? t('1 key restricted in current region', '1 把密钥在当前区域受限')
            : format('{0} keys restricted in current region', [regionRestrictedKeys]),
        actionKind: 'result',
        actionLabel: t('View result', '查看结果'),
        modelsHref,
      };
    }
    if (rateLimitedKeys > 0 && rateLimitedKeys === affectedKeys) {
      return {
        subtitle:
          rateLimitedKeys === 1
            ? t('1 key rate limited during lookup', '1 把密钥查询限流')
            : format('{0} keys rate limited during lookup', [rateLimitedKeys]),
        actionKind: 'result',
        actionLabel: t('View result', '查看结果'),
        modelsHref,
      };
    }
    return {
      subtitle:
        affectedKeys === 1
          ? t('1 key had a lookup issue', '1 把密钥查询未完成')
          : format('{0} keys had lookup issues', [affectedKeys]),
      actionKind: 'result',
      actionLabel: t('View result', '查看结果'),
      modelsHref,
    };
  }

  // 7. Single-key or uniform receipt states (J1 122–125).
  const status = discovery?.status ?? (verifyingKey ? 'preparing' : 'unknown');
  if (status === 'auth_failed') {
    return {
      subtitle: t('Auth failed during model lookup', '查询时认证失败'),
      actionKind: 'result',
      actionLabel: t('View result', '查看结果'),
      modelsHref,
    };
  }
  if (status === 'timeout') {
    return {
      subtitle: discovery?.next_check_at
        ? t('Lookup timed out · retrying automatically', '查询超时 · 将自动重试')
        : t('Lookup timed out', '查询超时'),
      actionKind: 'progress',
      actionLabel: t('View progress', '查看进度'),
      modelsHref,
    };
  }
  if (status === 'rate_limited') {
    return {
      subtitle: discovery?.next_check_at
        ? t('Rate limited · retrying automatically', '查询限流 · 将自动重试')
        : t('Rate limited', '查询限流'),
      actionKind: 'progress',
      actionLabel: t('View progress', '查看进度'),
      modelsHref,
    };
  }
  if (status === 'region_restricted') {
    return {
      subtitle: t('Unavailable in current region', '当前区域暂不可访问'),
      actionKind: 'progress',
      actionLabel: t('View progress', '查看进度'),
      modelsHref,
    };
  }
  if (status === 'empty' && discovery?.has_confirmed_receipt && discovery.discovered_models === 0) {
    return {
      subtitle: t('No models discovered yet', '暂未发现模型'),
      actionKind: 'result',
      actionLabel: t('View result', '查看结果'),
      modelsHref,
    };
  }
  if (status === 'unsupported') {
    return {
      subtitle: t('Endpoint does not list models automatically', '接口不支持自动列举模型'),
      actionKind: 'result',
      actionLabel: t('View result', '查看结果'),
      modelsHref,
    };
  }
  if (status === 'incomplete' || status === 'error') {
    return {
      subtitle: discovery?.next_check_at
        ? t('Could not confirm catalog · retrying automatically', '暂未确认目录 · 将自动重试')
        : t('Could not confirm model catalog yet', '暂未确认模型目录'),
      actionKind: 'progress',
      actionLabel: t('View progress', '查看进度'),
      modelsHref,
    };
  }
  if (status === 'preparing' || verifyingKey) {
    return {
      subtitle: t('Checking models', '正在查询模型'),
      actionKind: 'progress',
      actionLabel: t('View progress', '查看进度'),
      modelsHref,
    };
  }
  return {
    subtitle: t('No confirmed model result yet', '尚无确认的发现结果'),
    actionKind: 'progress',
    actionLabel: t('View progress', '查看进度'),
    modelsHref,
  };
}

function credentialStatusLabel(
  status: ProviderDiscoverySummary['credential_status'] | undefined,
  t: TranslateFn,
): string {
  switch (status) {
    case 'verified':
      return t('Verified', '已验证');
    case 'paused':
      return t('Paused', '已暂停');
    case 'lookup_auth_failed':
      return t('Auth failed during lookup', '查询时认证失败');
    case 'mixed':
      return t('Varies by key', '各密钥状态不同');
    case 'invalid':
      return t('Needs attention', '需要处理');
    case 'saved':
      return t('Saved', '已保存');
    default:
      return t('Not configured', '未配置');
  }
}

function receiptOutcomeLabel(
  receipt: ProviderDiscoveryReceipt,
  t: TranslateFn,
  format: FormatFn,
): string {
  if ((receipt.ready_models ?? 0) > 0 && receipt.status === 'succeeded_nonempty' && receipt.enabled) {
    const ready = receipt.ready_models ?? 0;
    return ready === 1
      ? t('1 model ready', '1 个模型可用')
      : format('{0} models ready', [ready]);
  }
  switch (receipt.status) {
    case 'succeeded_empty':
      return t('No models returned', '未返回模型');
    case 'succeeded_nonempty': {
      const count = receipt.discovered_count ?? 0;
      return count > 0
        ? format('{0} models discovered', [count])
        : t('Models discovered', '已发现模型');
    }
    case 'credential_rejected':
      return t('Auth failed', '认证失败');
    case 'timeout':
      return t('Lookup timed out', '查询超时');
    case 'rate_limited':
      return t('Rate limited', '查询限流');
    case 'region_restricted':
      return t('Region restricted', '区域受限');
    case 'unsupported':
      return t('Listing unsupported', '不支持列举');
    case 'incomplete':
      return t('Catalog incomplete', '目录不完整');
    case 'transient_error':
      return t('Lookup error', '查询异常');
    case 'running':
      return receipt.enabled ? t('Checking now', '正在查询') : t('Paused', '已暂停');
    default:
      return receipt.enabled ? t('Not completed yet', '尚未完成') : t('Paused', '已暂停');
  }
}

function discoveryAttemptOutcomeSuffix(
  discovery: ProviderDiscoverySummary | null | undefined,
  t: TranslateFn,
): string | null {
  if (!discovery) return null;
  switch (discovery.status) {
    case 'auth_failed':
      return t('Auth failed', '认证失败');
    case 'timeout':
      return t('Timed out', '超时');
    case 'rate_limited':
      return t('Rate limited', '限流');
    case 'region_restricted':
      return t('Region restricted', '区域受限');
    case 'unsupported':
      return t('Listing unsupported', '不支持列举');
    case 'incomplete':
      return t('Catalog incomplete', '目录不完整');
    case 'error':
      return t('Lookup error', '查询异常');
    default:
      return null;
  }
}

export default function ProviderDiscoveryDialog({
  open,
  providerName,
  providerSlugOrId,
  discovery,
  nowMs,
  onClose,
  onCloseAutoFocus,
}: {
  open: boolean;
  providerName: string;
  providerSlugOrId: string;
  discovery: ProviderDiscoverySummary | null | undefined;
  nowMs?: number;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const effectiveNow = nowMs ?? Date.now();
  const receipts = discovery?.receipts ?? [];
  const multiKey = receipts.length > 1;
  const singleReceipt = receipts.length === 1 ? receipts[0] : null;
  const showPreparingRow = (discovery?.preparing_models ?? 0) > 0;
  const awaitingPricingCount = discovery?.awaiting_pricing_models ?? 0;
  const pricingRequiredCount = discovery?.pricing_required_models ?? 0;
  const isAwaitingProcurement = awaitingPricingCount > 0;
  const isAwaitingSelling = pricingRequiredCount > 0 && awaitingPricingCount === 0;
  const discoveredDetail = discovery?.discovered_models_detail ?? [];
  const modelsHref = adminModelsHrefForProvider(providerSlugOrId);
  const usageTermsHref = `/admin/providers/${encodeURIComponent(providerSlugOrId)}/usage?open=${isAwaitingProcurement ? 'terms' : 'selling'}`;

  // Single-key authoritative event values (strictly from that single key's receipt).
  // Paused keys NEVER promise an upcoming automatic check (.57 / M1 140–141).
  // Past scheduled timestamps retire future tense immediately (O1 152–157).
  const singlePaused = singleReceipt ? !singleReceipt.enabled : discovery?.credential_status === 'paused';
  const singleLatestIso = singleReceipt?.last_attempt_at ?? discovery?.last_attempt_at ?? null;
  const singleCompletedIso =
    singleReceipt?.last_completed_at ?? discovery?.last_completed_at ?? null;
  const singleNextIso = singlePaused
    ? null
    : (singleReceipt?.next_check_at ?? discovery?.next_check_at ?? null);
  const singleNextIsDue = isScheduledTimeDue(singleNextIso, effectiveNow);
  const latestAt = formatDiscoveryTimestamp(singleLatestIso, locale, uiT);
  const lastCompletedAt = formatDiscoveryTimestamp(singleCompletedIso, locale, uiT);
  const nextCheckAt = singleNextIsDue
    ? null
    : formatDiscoveryTimestamp(singleNextIso, locale, uiT);
  const pricingCheckedIso =
    discoveredDetail.find(m => m.pricing_checked_at)?.pricing_checked_at ?? null;
  const pricingNextIso =
    discoveredDetail.find(m => m.pricing_next_check_at)?.pricing_next_check_at ?? null;
  const pricingCheckedAt = formatDiscoveryTimestamp(pricingCheckedIso, locale, uiT);
  const pricingNextIsDue = isScheduledTimeDue(pricingNextIso, effectiveNow);
  const pricingNextAt = pricingNextIsDue
    ? null
    : formatDiscoveryTimestamp(pricingNextIso, locale, uiT);
  const outcomeSuffix = discoveryAttemptOutcomeSuffix(discovery, uiT);
  const latestValue = latestAt
    ? outcomeSuffix
      ? `${latestAt} · ${outcomeSuffix}`
      : latestAt
    : uiT('Not completed yet', '尚未完成');
  const showConfirmedCount =
    !multiKey &&
    Boolean(discovery?.has_confirmed_receipt) &&
    typeof discovery?.discovered_models === 'number';
  const singleKeyHistoricalVerifiedAt =
    singleReceipt?.status === 'credential_rejected'
      ? formatDiscoveryTimestamp(singleReceipt.last_verified_at, locale, uiT)
      : null;

  return (
    <Dialog
      open={open}
      onOpenChange={next => {
        if (!next) onClose();
      }}
    >
      <DialogContent
        className="flex max-h-[85dvh] flex-col overflow-hidden sm:max-w-md"
        onCloseAutoFocus={onCloseAutoFocus}
      >
        <DialogHeader className="shrink-0">
          <DialogTitle>
            {multiKey ? uiT('Model lookup results', '模型查询结果') : providerName}
          </DialogTitle>
          <DialogDescription className={multiKey ? 'text-xs text-muted-foreground' : 'sr-only'}>
            {multiKey
              ? providerName
              : uiT('Latest automatic model discovery result and schedule.', '最新自动模型发现结果与计划。')}
          </DialogDescription>
        </DialogHeader>

        <div className="min-h-0 flex-1 overflow-y-auto pr-1">
          {multiKey ? (
            <div className="space-y-5 py-1">
              {receipts.map((receipt, index) => {
                const keyTitle = formatKeyIdentity(
                  {
                    has_credential: true,
                    key_ordinal: receipt.key_ordinal,
                    credential_hint: receipt.credential_hint,
                  },
                  locale,
                  index + 1,
                );
                const attemptAt = formatDiscoveryTimestamp(receipt.last_attempt_at, locale, uiT);
                const shortAttemptAt = formatShortDiscoveryTime(receipt.last_attempt_at, locale);
                const completedAt = formatDiscoveryTimestamp(
                  receipt.last_completed_at,
                  locale,
                  uiT,
                );
                // Paused keys NEVER show a promised upcoming automatic check (.57 / M1 141).
                // Past due timestamps retire future tense immediately (O1 152–157).
                const receiptDue =
                  receipt.enabled && isScheduledTimeDue(receipt.next_check_at, effectiveNow);
                const nextAt =
                  receipt.enabled && !receiptDue
                    ? formatDiscoveryTimestamp(receipt.next_check_at, locale, uiT)
                    : null;
                const historicalVerifiedAt =
                  receipt.status === 'credential_rejected'
                    ? formatDiscoveryTimestamp(receipt.last_verified_at, locale, uiT)
                    : null;
                const outcome = receiptOutcomeLabel(receipt, uiT, uiF);

                return (
                  <section key={receipt.vendor_id} className="space-y-1">
                    <div className="flex flex-wrap items-baseline gap-2">
                      <h3 className="text-sm font-semibold text-foreground">{keyTitle}</h3>
                      {!receipt.enabled && (
                        <span className="text-xs font-medium text-muted-foreground">
                          {uiT('Paused', '已暂停')}
                        </span>
                      )}
                    </div>
                    <dl className="divide-y divide-border text-sm">
                      <div className="flex items-baseline justify-between gap-4 py-2.5">
                        <dt className="text-muted-foreground">
                          {!receipt.enabled && shortAttemptAt
                            ? uiF('Last lookup {0}', [shortAttemptAt])
                            : attemptAt ?? uiT('Latest lookup', '最近查询')}
                        </dt>
                        <dd className="text-right font-medium text-foreground">{outcome}</dd>
                      </div>

                      {completedAt && completedAt !== attemptAt && (
                        <div className="flex items-baseline justify-between gap-4 py-2.5">
                          <dt className="text-muted-foreground">
                            {uiT('Last successful lookup', '上次成功查询')}
                          </dt>
                          <dd className="text-right font-medium text-foreground">{completedAt}</dd>
                        </div>
                      )}

                      {historicalVerifiedAt && (
                        <div className="flex items-baseline justify-between gap-4 py-2.5">
                          <dt className="text-muted-foreground">
                            {uiT('Last key verification', '上次密钥验证')}
                          </dt>
                          <dd className="text-right font-medium text-foreground">
                            {historicalVerifiedAt}
                          </dd>
                        </div>
                      )}

                      {(nextAt || receiptDue) && (
                        <div className="flex items-baseline justify-between gap-4 py-2.5">
                          <dt className="text-muted-foreground">
                            {uiT('Next automatic check', '下次自动查询')}
                          </dt>
                          <dd className="text-right font-medium text-foreground">
                            {receiptDue ? uiT('Checking for update', '等待更新') : nextAt}
                          </dd>
                        </div>
                      )}
                    </dl>
                  </section>
                );
              })}
            </div>
          ) : (
            <>
              <dl className="divide-y divide-border text-sm">
                <div className="flex items-baseline justify-between gap-4 py-3">
                  <dt className="text-muted-foreground">{uiT('Key', '密钥')}</dt>
                  <dd className="text-right font-medium text-foreground">
                    {credentialStatusLabel(discovery?.credential_status, uiT)}
                  </dd>
                </div>

                <div className="flex items-baseline justify-between gap-4 py-3">
                  <dt className="text-muted-foreground">{uiT('Latest lookup', '最近查询')}</dt>
                  <dd className="text-right font-medium text-foreground">{latestValue}</dd>
                </div>

                {showConfirmedCount && (
                  <div className="flex items-baseline justify-between gap-4 py-3">
                    <dt className="text-muted-foreground">{uiT('Returned models', '返回模型')}</dt>
                    <dd className="text-right font-medium tabular-nums text-foreground">
                      {locale === 'zh-CN'
                        ? uiF('{0} models', [discovery?.discovered_models ?? 0])
                        : String(discovery?.discovered_models ?? 0)}
                    </dd>
                  </div>
                )}

                {(isAwaitingProcurement || isAwaitingSelling) && (
                  <>
                    <div className="flex items-baseline justify-between gap-4 py-3">
                      <dt className="text-muted-foreground">
                        {uiT('Discovered models', '已查到模型')}
                      </dt>
                      <dd className="text-right font-medium text-foreground">
                        {discoveredDetail.length === 1
                          ? discoveredDetail[0].canonical_model_id
                          : discoveredDetail.length > 1
                            ? uiF('{0} models', [discoveredDetail.length])
                            : String(awaitingPricingCount + pricingRequiredCount)}
                      </dd>
                    </div>
                    <div className="flex items-baseline justify-between gap-4 py-3">
                      <dt className="text-muted-foreground">
                        {isAwaitingProcurement
                          ? uiT('Purchase price', '采购价')
                          : uiT('Selling authorization', '售价授权')}
                      </dt>
                      <dd className="text-right font-medium text-foreground">
                        {isAwaitingProcurement
                          ? uiT('Not provided by provider', '供应商未提供')
                          : uiT('Authorization required', '待确认授权')}
                      </dd>
                    </div>
                    {pricingCheckedAt && (
                      <div className="flex items-baseline justify-between gap-4 py-3">
                        <dt className="text-muted-foreground">
                          {uiT('Last price check', '上次询价')}
                        </dt>
                        <dd className="text-right font-medium text-foreground">
                          {pricingCheckedAt}
                        </dd>
                      </div>
                    )}
                    {(pricingNextAt || pricingNextIsDue) && (
                      <div className="flex items-baseline justify-between gap-4 py-3">
                        <dt className="text-muted-foreground">
                          {uiT('Next price check', '下次询价')}
                        </dt>
                        <dd className="text-right font-medium text-foreground">
                          {pricingNextIsDue
                            ? uiT('Checking for update', '等待更新')
                            : pricingNextAt}
                        </dd>
                      </div>
                    )}
                  </>
                )}

                {showPreparingRow && (
                  <div className="flex items-baseline justify-between gap-4 py-3">
                    <dt className="text-muted-foreground">
                      {uiT('Model preparation', '模型准备进度')}
                    </dt>
                    <dd className="text-right font-medium text-foreground">
                      {(discovery?.checking_pricing_models ?? 0) > 0
                        ? uiF('{0} checking pricing', [discovery?.checking_pricing_models ?? 0])
                        : (discovery?.verifying_models ?? 0) > 0
                          ? uiF('{0} verifying', [discovery?.verifying_models ?? 0])
                          : uiF('{0} preparing', [discovery?.preparing_models ?? 0])}
                    </dd>
                  </div>
                )}

                {lastCompletedAt && lastCompletedAt !== latestAt && (
                  <div className="flex items-baseline justify-between gap-4 py-3">
                    <dt className="text-muted-foreground">
                      {uiT('Last successful lookup', '上次成功查询')}
                    </dt>
                    <dd className="text-right font-medium text-foreground">{lastCompletedAt}</dd>
                  </div>
                )}

                {singleKeyHistoricalVerifiedAt && (
                  <div className="flex items-baseline justify-between gap-4 py-3">
                    <dt className="text-muted-foreground">
                      {uiT('Last key verification', '上次密钥验证')}
                    </dt>
                    <dd className="text-right font-medium text-foreground">
                      {singleKeyHistoricalVerifiedAt}
                    </dd>
                  </div>
                )}

                {!isAwaitingProcurement && !isAwaitingSelling && (nextCheckAt || singleNextIsDue) && (
                  <div className="flex items-baseline justify-between gap-4 py-3">
                    <dt className="text-muted-foreground">
                      {uiT('Next automatic check', '下次自动查询')}
                    </dt>
                    <dd className="text-right font-medium text-foreground">
                      {singleNextIsDue ? uiT('Checking for update', '等待更新') : nextCheckAt}
                    </dd>
                  </div>
                )}
              </dl>

              {discovery?.status === 'unknown' && !latestAt && (
                <p className="pt-2 text-xs text-muted-foreground leading-relaxed">
                  {uiT(
                    'Automatic model discovery is queued in the background. You do not need to reconnect or import manually.',
                    '系统正在后台自动发起模型发现，无需重新连接或手动导入。',
                  )}
                </p>
              )}

              {discovery?.status === 'region_restricted' && (
                <p className="pt-2 text-xs text-muted-foreground leading-relaxed">
                  {uiT(
                    'The upstream catalog endpoint returned a regional restriction. Your saved key has not been marked invalid, and Niu will recheck automatically.',
                    '上游模型目录接口返回区域限制，已保存的密钥不会被误判为无效，系统将在后续自动复查。',
                  )}
                </p>
              )}
            </>
          )}
        </div>

        <DialogFooter className="shrink-0 gap-2 pt-2 sm:justify-end">
          {(isAwaitingProcurement || isAwaitingSelling) && (
            <Button asChild variant="outline" onClick={onClose}>
              <Link to={usageTermsHref}>
                {isAwaitingProcurement
                  ? uiT('Add purchase price', '补充采购价')
                  : uiT('Review proposal', '查看方案')}
              </Link>
            </Button>
          )}
          {showPreparingRow && (
            <Button asChild variant="outline" onClick={onClose}>
              <Link to={modelsHref}>{uiT('View models', '查看模型')}</Link>
            </Button>
          )}
          <Button type="button" onClick={onClose}>
            {uiT('Close', '关闭')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
