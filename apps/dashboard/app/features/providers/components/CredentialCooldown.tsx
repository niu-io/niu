import { readLocale as readUILocale, useLocale as useUILocale } from '@/shell/ui-locale';
import { useEffect, useState } from 'react';
import { IconLoader2 } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { request } from '../api';
import type { VendorCooldown } from '@niu-io/sdk/admin';

function readable(value: VendorCooldown) {
  const validPolicy =
    value.policy_revision === 'openrouter-auth-cooldown-v1' ||
    value.policy_revision === 'gateway-safe-cooldown-v2' ||
    value.policy_revision === 'gateway-safe-cooldown-v3';
  const validCooldownUntil =
    value.cooldown_until === null
      ? !value.active || Boolean(value.awaiting_verification || value.recovery_required)
      : typeof value.cooldown_until === 'string' && Number.isFinite(Date.parse(value.cooldown_until));
  return (
    validPolicy &&
    value.failure_threshold === 3 &&
    value.window_seconds === 60 &&
    value.cooldown_seconds === 60 &&
    typeof value.active === 'boolean' &&
    Number.isSafeInteger(value.qualifying_failures) &&
    value.qualifying_failures >= 0 &&
    validCooldownUntil
  );
}

function formatWaitRemaining(seconds: number, isZh: boolean): string {
  const secs = Math.max(1, Math.ceil(seconds));
  const hours = Math.floor(secs / 3600);
  const minutes = Math.floor((secs % 3600) / 60);
  const remSeconds = secs % 60;
  if (hours > 0) {
    return minutes > 0
      ? isZh ? `${hours} 小时 ${minutes} 分钟` : `${hours}h ${minutes}m`
      : isZh ? `${hours} 小时` : `${hours}h`;
  }
  if (minutes > 0) {
    return remSeconds > 0
      ? isZh ? `${minutes} 分 ${remSeconds} 秒` : `${minutes}m ${remSeconds}s`
      : isZh ? `${minutes} 分钟` : `${minutes}m`;
  }
  return isZh ? `${secs} 秒` : `${secs}s`;
}

export default function CredentialCooldown({
  token,
  vendorId,
}: {
  token: string;
  vendorId: string;
  onChanged?: () => void;
}) {
  const { t: uiT, format: uiF, locale } = useUILocale();
  const isZh = locale === 'zh-CN';
  const [state, setState] = useState<VendorCooldown | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [refresh, setRefresh] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    setState(null);
    setLoading(true);
    setError('');
    void request<{ data: VendorCooldown }>(
      token,
      `/api/v1/admin/providers/connections/${encodeURIComponent(vendorId)}/cooldown`,
      'GET',
      undefined,
      controller.signal,
    )
      .then(({ data }) => {
        if (!controller.signal.aborted) {
          if (!readable(data)) throw new Error('The cooldown status could not be read.');
          setState(data);
        }
      })
      .catch(cause => {
        if (!controller.signal.aborted) {
          setError(cause instanceof Error ? cause.message : 'Could not load cooldown status.');
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [token, vendorId, refresh]);

  const hasUpstreamRetryAfter =
    Boolean(state?.active) && (state?.retry_after_remaining_seconds ?? 0) > 0;
  const isAwaitingVerification =
    Boolean(state?.active) && Boolean(state?.awaiting_verification) && !hasUpstreamRetryAfter;

  const statusSummary = error || !state
      ? uiT('Unavailable')
      : !state.active
        ? uiT('No active cooldown')
        : hasUpstreamRetryAfter
          ? uiT(
              'Isolated while upstream Retry-After wait is active',
              '上游 Retry-After 等待生效中，新请求跳过此密钥',
            )
          : isAwaitingVerification
            ? uiT(
                'Cooldown elapsed — awaiting verification to recover',
                '冷却已结束，待验证后恢复',
              )
            : uiT(
                'New requests temporarily paused by circuit breaker',
                '新请求因熔断冷却暂时跳过此密钥',
              );

  return (
    <div className="border-t border-border/60 pt-4" data-testid="credential-cooldown">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h3 className="text-sm font-medium">{uiT('Temporary cooldown')}</h3>
          {loading ? (
            <div className="mt-1 flex items-center gap-1.5 text-xs text-muted-foreground" role="status">
              <IconLoader2 size={13} className="animate-spin" aria-hidden="true" />
              <span>{uiT('Checking cooldown…', '正在检查冷却状态…')}</span>
            </div>
          ) : (
            <p className="mt-1 text-sm text-muted-foreground">{statusSummary}</p>
          )}
        </div>
        <div className="shrink-0">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={loading}
            aria-label={error ? uiT('Retry cooldown status') : uiT('Refresh cooldown status')}
            onClick={() => setRefresh(value => value + 1)}
          >
            {error ? uiT('Retry') : uiT('Refresh')}
          </Button>
        </div>
      </div>
      {state && !loading && !error && (state.active || state.qualifying_failures > 0) && (
        <div className="mt-2 space-y-1 text-sm text-muted-foreground">
          {hasUpstreamRetryAfter && state.retry_after_remaining_seconds && (
            <p>
              {state.retry_after_until
                ? uiF(
                    'Upstream Retry-After remaining: {0} (until {1}). Verification probes remain blocked until it elapses.',
                    [
                      formatWaitRemaining(state.retry_after_remaining_seconds, isZh),
                      new Intl.DateTimeFormat(readUILocale(), {
                        dateStyle: 'medium',
                        timeStyle: 'medium',
                      }).format(new Date(state.retry_after_until)),
                    ],
                  )
                : uiF(
                    'Upstream Retry-After remaining: {0}. Verification probes remain blocked until it elapses.',
                    [formatWaitRemaining(state.retry_after_remaining_seconds, isZh)],
                  )}
            </p>
          )}
          {state.active && !hasUpstreamRetryAfter && state.cooling_down !== false && state.cooldown_until && !isAwaitingVerification && (
            <p>
              {uiT('Cooldown until')}{' '}
              {new Intl.DateTimeFormat(readUILocale(), { dateStyle: 'medium', timeStyle: 'medium' }).format(new Date(state.cooldown_until))}.
            </p>
          )}
          {isAwaitingVerification && (
            <p>
              {state.auto_recheck_state === 'budget_required'
                ? uiT(
                    'Cooldown expiry does not restore routing automatically. Paid verification requires explicit one-time budget authorization below.',
                    '冷却期结束不会自动恢复路由；付费模型需在下方明确授权本次预算后再验证恢复。',
                  )
                : state.auto_recheck_state === 'uncertain_stopped'
                  ? uiT(
                      'Previous verification outcome was uncertain; automatic retries are paused until inspected.',
                      '上次探测结果待核对，已停止自动重试，请人工核查后再验证。',
                    )
                  : uiT(
                      'Cooldown expiry only allows bounded verification. New valid execution evidence is required before traffic resumes.',
                      '冷却到期仅允许受控复核，必须获得新的有效执行证据后才会恢复路由。',
                    )}
            </p>
          )}
          <p className="text-xs">
            {state.qualifying_failures.toLocaleString(readUILocale())}{' '}
            {uiT(
              'recent errors in the last 60s (401/502/503/529 or connection).',
              '次近 60 秒前置错误（401/502/503/529 或连接失败）。',
            )}
          </p>
          {state.active && (
            <p>{uiT('Previously dispatched requests and saved video recovery remain available.')}</p>
          )}
        </div>
      )}
      {error && (
        <p role="alert" className="mt-2 text-sm text-destructive">
          {uiT(error)}
        </p>
      )}
    </div>
  );
}
