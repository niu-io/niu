import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { money } from '@/lib/money';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import type { ProviderConnection } from '../api';
import {
  formatDiscoveryTimestamp,
  formatShortDiscoveryTime,
  type ProviderDiscoveryReceipt,
  type ProviderDiscoverySummary,
} from './ProviderDiscoveryDialog';
import type { SettledBillingEventSummary } from './LatestBillingEventDialog';

const REFRESH_FAILURE_STATUSES = new Set([
  'timeout',
  'rate_limited',
  'error',
  'region_restricted',
  'incomplete',
  'unsupported',
]);

/**
 * Remove protocol scheme, credentials/userinfo, query parameters, and fragments
 * so only the safe authorized destination host + path is displayed (BJ1 413/417).
 */
export function sanitizeAuthorizedDestination(raw: string | null | undefined): string {
  const trimmed = raw?.trim();
  if (!trimmed) return '';
  try {
    const parsed = new URL(/^https?:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`);
    const pathname = parsed.pathname.replace(/\/+$/, '');
    return pathname && pathname !== '/' ? `${parsed.host}${pathname}` : parsed.host;
  } catch {
    return trimmed
      .replace(/^https?:\/\//i, '')
      .replace(/^[^/@]+@/, '')
      .replace(/[?#].*$/, '')
      .replace(/\/+$/, '');
  }
}

export function findActiveRefreshFailureReceipt(
  discovery: ProviderDiscoverySummary | null | undefined,
): ProviderDiscoveryReceipt | null {
  const receipts = discovery?.receipts ?? [];
  const failed = receipts.filter(
    r => r.enabled && REFRESH_FAILURE_STATUSES.has(r.status),
  );
  if (failed.length === 0) return null;
  // Prefer the most recently attempted failed refresh receipt
  return [...failed].sort((a, b) =>
    (b.last_attempt_at ?? '').localeCompare(a.last_attempt_at ?? ''),
  )[0];
}

function describeRefreshFailureReason(
  receipt: ProviderDiscoveryReceipt,
  t: (en: string, zh?: string) => string,
): string {
  switch (receipt.status) {
    case 'timeout':
      return t('timed out while refreshing the model list', '更新模型列表时连接超时');
    case 'rate_limited':
      return t('was rate-limited while refreshing the model list', '更新模型列表时触发频率限制');
    case 'region_restricted':
      return t('was restricted by region while refreshing the model list', '更新模型列表时受地区限制');
    case 'incomplete':
      return t('returned an incomplete model list', '更新模型列表返回不完整');
    default:
      return t('could not refresh the model list', '更新模型列表失败');
  }
}

/**
 * BJ1 (.147/.148, 413 / 417 / 419): Single-level on-demand connection status dialog.
 * Displays ONLY verified outcomes from already-loaded state (zero billing, zero network
 * probe, zero mutation on open): sanitized destination, verified service availability,
 * latest confirmed customer debit (distinct from provider cost), and any real refresh
 * failure note with its actual backend-scheduled retry time.
 */
export default function ProviderConnectionDetailsDialog({
  open,
  providerName,
  keys,
  discovery,
  readyModelsFallback = 0,
  latestBillingEvent,
  onClose,
  onCloseAutoFocus,
  onInspectBillingEvent,
}: {
  open: boolean;
  providerName: string;
  keys: ProviderConnection[];
  discovery?: ProviderDiscoverySummary | null;
  readyModelsFallback?: number;
  latestBillingEvent?: SettledBillingEventSummary | null;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onInspectBillingEvent?: () => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();

  const primaryConnection =
    keys.find(k => k.enabled && k.api_base) ?? keys.find(k => k.api_base) ?? null;
  const destination = sanitizeAuthorizedDestination(primaryConnection?.api_base);

  const readyModelsDetail = (discovery?.discovered_models_detail ?? []).filter(
    m => m.stage === 'ready',
  );
  const readyCount = discovery?.ready_models ?? readyModelsFallback;
  const refreshFailure = findActiveRefreshFailureReceipt(discovery);
  const hasExistingServiceWithRefreshFailure = Boolean(refreshFailure && readyCount > 0);

  const modelHeadline =
    readyModelsDetail.length === 1
      ? readyModelsDetail[0].display_name || readyModelsDetail[0].canonical_model_id
      : readyModelsDetail.length > 1
        ? readyModelsDetail.length > 3
          ? uiF('{0} ({1} models)', [
              readyModelsDetail
                .slice(0, 3)
                .map(m => m.display_name || m.canonical_model_id)
                .join(locale === 'zh-CN' ? '、' : ', '),
              readyModelsDetail.length,
            ])
          : readyModelsDetail
              .map(m => m.display_name || m.canonical_model_id)
              .join(locale === 'zh-CN' ? '、' : ', ')
        : readyCount > 0
          ? readyCount === 1
            ? uiT('1 model available', '1 个模型可用')
            : uiF('{0} models available', [readyCount])
          : uiT('No models serving yet', '暂无可用模型');

  const availabilityLabel =
    readyCount > 0
      ? hasExistingServiceWithRefreshFailure
        ? uiT('Existing connection available', '原有连接可用')
        : uiT('Serving normally')
      : (discovery?.preparing_models ?? 0) > 0
        ? uiT('Verifying models', '正在验证模型')
        : uiT('Not serving yet', '暂未提供服务');

  const billingKeyOrdinal =
    latestBillingEvent?.key_ordinal ??
    (latestBillingEvent?.vendor_id
      ? keys.find(k => k.id === latestBillingEvent.vendor_id)?.key_ordinal ?? null
      : null);
  const billingTimeLabel = latestBillingEvent
    ? formatDiscoveryTimestamp(latestBillingEvent.occurred_at, locale, uiT)
    : null;
  const billingKeyLabel =
    billingKeyOrdinal != null ? uiF('Key {0}', [billingKeyOrdinal]) : null;
  const billingSubline = [billingTimeLabel, billingKeyLabel].filter(Boolean).join(' · ');

  const failureAttemptLabel = refreshFailure
    ? formatDiscoveryTimestamp(refreshFailure.last_attempt_at, locale, uiT)
    : null;
  const failureRetryClock = refreshFailure
    ? formatShortDiscoveryTime(refreshFailure.next_check_at, locale)
    : null;
  const failureReason = refreshFailure
    ? describeRefreshFailureReason(refreshFailure, uiT)
    : '';

  const refreshFailureNotice = (() => {
    if (!refreshFailure) return '';
    if (failureAttemptLabel && failureRetryClock) {
      return uiF('{0}: {1}. Automatic retry at {2}.', [
        failureAttemptLabel,
        failureReason,
        failureRetryClock,
      ]);
    }
    if (failureAttemptLabel) {
      return uiF('{0}: {1}. Will retry automatically.', [
        failureAttemptLabel,
        failureReason,
      ]);
    }
    if (failureRetryClock) {
      return uiF('{0}. Automatic retry at {1}.', [failureReason, failureRetryClock]);
    }
    return uiF('{0}. Will retry automatically.', [failureReason]);
  })();

  return (
    <Dialog open={open} onOpenChange={next => { if (!next) onClose(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={onCloseAutoFocus}>
        <DialogHeader>
          <DialogTitle>{uiT('Connection details', '接入详情')}</DialogTitle>
          <DialogDescription className="sr-only">
            {providerName}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4 text-sm">
          <div className="space-y-0.5">
            <p className="font-semibold text-foreground break-words">{providerName}</p>
            {destination && (
              <p className="text-xs text-muted-foreground break-all">{destination}</p>
            )}
          </div>

          <div className="divide-y divide-border overflow-hidden rounded-xl border border-border bg-card">
            <div className="px-4 py-3.5 space-y-0.5">
              <p className="font-medium text-foreground break-words">{modelHeadline}</p>
              <p className="text-xs text-muted-foreground">{availabilityLabel}</p>
            </div>

            <div className="flex items-start justify-between gap-4 px-4 py-3.5">
              <div className="min-w-0 space-y-0.5">
                <p className="font-medium text-foreground">
                  {uiT('Latest customer charge', '最近一次客户扣款')}
                </p>
                {latestBillingEvent ? (
                  billingSubline && (
                    <p className="text-xs text-muted-foreground tabular-nums">{billingSubline}</p>
                  )
                ) : (
                  <p className="text-xs text-muted-foreground">
                    {uiT('No customer calls recorded yet', '暂无客户调用记录')}
                  </p>
                )}
              </div>
              {latestBillingEvent && (
                <div className="shrink-0 text-right space-y-0.5">
                  <p className="font-semibold tabular-nums text-foreground">
                    {latestBillingEvent.waived
                      ? uiT('Waived', '免扣款')
                      : money(latestBillingEvent.amount_nanos, latestBillingEvent.currency)}
                  </p>
                  {onInspectBillingEvent && (
                    <Button
                      type="button"
                      variant="link"
                      size="sm"
                      className="h-auto p-0 text-xs text-muted-foreground hover:text-foreground"
                      onClick={onInspectBillingEvent}
                    >
                      {uiT('View receipt', '查看明细')}
                    </Button>
                  )}
                </div>
              )}
            </div>
          </div>

          {refreshFailureNotice && (
            <p className="text-xs leading-relaxed text-muted-foreground">
              {refreshFailureNotice}
            </p>
          )}
        </div>

        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            {uiT('Close', '关闭')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
