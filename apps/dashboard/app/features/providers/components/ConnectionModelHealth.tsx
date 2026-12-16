import { useProbeBudget } from '@/features/providers/use-probe-budget';
import { useCallback, useEffect, useState } from 'react';
import { IconHeartbeat, IconRefresh } from '@tabler/icons-react';
import type {
  ProbeVendorModelHealthInput,
  ProbeVendorModelHealthResult,
  VendorModelHealthEntry,
} from '@niu-io/sdk/admin';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { readLocale as readUILocale, useLocale as useUILocale } from '@/shell/ui-locale';
import { request } from '../api';

export type { VendorModelHealthEntry };


function formatDurationCompact(totalSeconds: number, isZh: boolean): string {
  const secs = Math.max(1, Math.ceil(totalSeconds));
  const hours = Math.floor(secs / 3600);
  const minutes = Math.floor((secs % 3600) / 60);
  const remSeconds = secs % 60;
  if (hours > 0) {
    if (minutes > 0) {
      return isZh ? `${hours} 小时 ${minutes} 分钟` : `${hours}h ${minutes}m`;
    }
    return isZh ? `${hours} 小时` : `${hours}h`;
  }
  if (minutes > 0) {
    if (remSeconds > 0) {
      return isZh ? `${minutes} 分 ${remSeconds} 秒` : `${minutes}m ${remSeconds}s`;
    }
    return isZh ? `${minutes} 分钟` : `${minutes}m`;
  }
  return isZh ? `${secs} 秒` : `${secs}s`;
}

function formatDateTime(value: string | null | undefined): string {
  if (!value || !Number.isFinite(Date.parse(value))) return '—';
  return new Intl.DateTimeFormat(readUILocale(), {
    dateStyle: 'short',
    timeStyle: 'short',
  }).format(new Date(value));
}

function formatProbeSpendUsd(nanos: number): string {
  const usd = nanos / 1_000_000_000;
  if (usd === 0) return '$0';
  if (usd < 0.0001) return `$${usd.toFixed(6)}`;
  return `$${usd.toFixed(4)}`;
}

function generateIdempotencyKey(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  // RFC 4122 v4 fallback for environments without crypto.randomUUID
  const bytes = new Uint8Array(16);
  if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < 16; i += 1) bytes[i] = Math.floor(Math.random() * 256);
  }
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

function healthBadge(
  entry: VendorModelHealthEntry,
  uiT: (en: string, zh?: string) => string,
) {
  if (!entry.active_unhealthy && entry.status === 'healthy') {
    return (
      <Badge variant="secondary" className="font-normal">
        {uiT('Healthy', '可用')}
      </Badge>
    );
  }
  if (entry.awaiting_verification) {
    if (entry.status === 'rate_limited') {
      return (
        <Badge variant="outline" className="font-normal text-amber-700 dark:text-amber-400">
          {uiT('Rate limited · awaiting verification', '限流已过 · 待验证恢复')}
        </Badge>
      );
    }
    if (entry.status === 'region_unavailable') {
      return (
        <Badge variant="destructive" className="font-normal">
          {uiT('Region blocked · awaiting verification', '区域受限 · 待验证恢复')}
        </Badge>
      );
    }
    if (entry.status === 'not_found') {
      return (
        <Badge variant="destructive" className="font-normal">
          {uiT('Not found (404) · awaiting verification', '上游不存在 · 待验证恢复')}
        </Badge>
      );
    }
    return (
      <Badge variant="destructive" className="font-normal">
        {uiT('Refused (403) · awaiting verification', '上游拒绝 · 待验证恢复')}
      </Badge>
    );
  }
  if (entry.status === 'rate_limited') {
    return (
      <Badge variant="destructive" className="font-normal">
        {uiT('Rate limited (429)', '上游限流 (429)')}
      </Badge>
    );
  }
  if (entry.status === 'region_unavailable') {
    return (
      <Badge variant="destructive" className="font-normal">
        {uiT('Region blocked (403/451)', '区域受限 (403/451)')}
      </Badge>
    );
  }
  if (entry.status === 'not_found') {
    return (
      <Badge variant="destructive" className="font-normal">
        {uiT('Not found (404)', '上游不存在 (404)')}
      </Badge>
    );
  }
  return (
    <Badge variant="destructive" className="font-normal">
      {uiT('Refused (403)', '上游拒绝 (403)')}
    </Badge>
  );
}

function entryDetailLine(
  entry: VendorModelHealthEntry,
  uiT: (en: string, zh?: string) => string,
  uiF: (pattern: string, values: readonly unknown[]) => string,
  isZh: boolean,
): string | null {
  if (!entry.active_unhealthy) return null;
  if (entry.retry_after_remaining_seconds && entry.retry_after_remaining_seconds > 0) {
    const duration = formatDurationCompact(entry.retry_after_remaining_seconds, isZh);
    const until = entry.retry_after_until ? formatDateTime(entry.retry_after_until) : null;
    return until
      ? uiF('Upstream Retry-After active ({0} left, until {1})', [duration, until])
      : uiF('Upstream Retry-After active ({0} left)', [duration]);
  }
  if (entry.cooling_down && entry.unhealthy_until) {
    const until = formatDateTime(entry.unhealthy_until);
    return uiF('Backoff until {0}', [until]);
  }
  if (entry.awaiting_verification) {
    if (entry.auto_recheck_state === 'budget_required') {
      return uiT(
        'Wait elapsed · paid verification requires explicit one-time authorization',
        '等待已过 · 付费验证需人工确认本次预算',
      );
    }
    if (entry.auto_recheck_state === 'uncertain_stopped') {
      return uiT(
        'Wait elapsed · previous probe uncertain; inspect before retrying',
        '等待已过 · 上次探测结果待核对，已停止自动重试',
      );
    }
    return uiT(
      'Wait elapsed · isolated until new valid execution evidence succeeds',
      '等待已过 · 需新的有效执行证据后方可恢复',
    );
  }
  return null;
}

export default function ConnectionModelHealth({
  apiBase,
  token,
  vendorId,
  expectedRevision,
  onChanged,
}: {
  token: string;
  vendorId: string;
  apiBase?: string;
  expectedRevision?: number;
  onChanged?: () => void;
}) {
  const { t: uiT, format: uiF, locale } = useUILocale();
  const { probeCurrency, capLabel, capNanos, resetBudget, budgetFields } = useProbeBudget(apiBase);
  const isZh = locale === 'zh-CN';
  const endpoint = `/api/v1/admin/providers/connections/${encodeURIComponent(vendorId)}/health`;
  const [entries, setEntries] = useState<VendorModelHealthEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [confirmingProbe, setConfirmingProbe] = useState(false);
  const [probing, setProbing] = useState(false);
  const [summary, setSummary] = useState<ProbeVendorModelHealthResult | null>(null);
  const [error, setError] = useState('');

  const loadHealth = useCallback(
    async (signal?: AbortSignal) => {
      setLoading(true);
      setError('');
      try {
        const { data } = await request<{ data: VendorModelHealthEntry[] }>(
          token,
          endpoint,
          'GET',
          undefined,
          signal,
        );
        if (!signal?.aborted) {
          setEntries(Array.isArray(data) ? data : []);
        }
      } catch (cause) {
        if (!signal?.aborted) {
          setError(cause instanceof Error ? cause.message : 'Could not load model health.');
        }
      } finally {
        if (!signal?.aborted) setLoading(false);
      }
    },
    [token, endpoint],
  );

  useEffect(() => {
    const controller = new AbortController();
    void loadHealth(controller.signal);
    return () => controller.abort();
  }, [loadHealth]);

  const isolatedEntries = entries.filter(entry => entry.active_unhealthy);
  const retryAfterBlockedEntries = isolatedEntries.filter(
    entry => (entry.retry_after_remaining_seconds ?? 0) > 0,
  );
  const allIsolatedBlockedByRetryAfter =
    isolatedEntries.length > 0 && retryAfterBlockedEntries.length === isolatedEntries.length;
  const minRetryAfterRemaining = retryAfterBlockedEntries.reduce<number | null>(
    (min, entry) => {
      const rem = entry.retry_after_remaining_seconds ?? 0;
      if (rem <= 0) return min;
      return min === null ? rem : Math.min(min, rem);
    },
    null,
  );
  const awaitingVerificationCount = isolatedEntries.filter(entry => entry.awaiting_verification).length;

  async function runAuthorizedProbe() {
    if (probing) return;
    setProbing(true);
    setError('');
    setSummary(null);
    try {
      const payload: ProbeVendorModelHealthInput = {
        probe_budget_authorized: true,
        probe_budget_currency: probeCurrency,
        probe_budget_cap_nanos: capNanos,
        idempotency_key: generateIdempotencyKey(),
        ...(typeof expectedRevision === 'number' ? { expected_revision: expectedRevision } : {}),
      };
      const { data } = await request<{ data: ProbeVendorModelHealthResult }>(
        token,
        endpoint,
        'POST',
        payload,
      );
      setSummary(data);
      setConfirmingProbe(false);
      await loadHealth();
      onChanged?.();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not verify model health.');
    } finally {
      setProbing(false);
    }
  }

  return (
    <div className="mt-3 rounded-xl bg-muted/55 p-3.5" data-testid="connection-model-health">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h3 className="flex items-center gap-1.5 text-sm font-medium">
            <IconHeartbeat size={15} aria-hidden="true" className="text-muted-foreground" />
            <span>{uiT('Per-model upstream health', '模型级上游健康状态')}</span>
          </h3>
          <p className="mt-1 text-sm text-muted-foreground">
            {loading
              ? uiT('Loading…')
              : isolatedEntries.length > 0
                ? allIsolatedBlockedByRetryAfter && minRetryAfterRemaining !== null
                  ? uiF(
                      '{0} model(s) are in an upstream Retry-After wait window ({1} remaining); verification probes are blocked until it elapses.',
                      [isolatedEntries.length, formatDurationCompact(minRetryAfterRemaining, isZh)],
                    )
                  : awaitingVerificationCount > 0
                    ? uiF(
                        '{0} model(s) remain isolated from routing until new valid execution evidence succeeds.',
                        [isolatedEntries.length],
                      )
                    : uiF(
                        '{0} model(s) currently isolated due to upstream 403/404/429/451 responses.',
                        [isolatedEntries.length],
                      )
                : entries.length > 0
                  ? uiF('{0} model(s) checked · all currently healthy.', [entries.length])
                  : uiT(
                      'No per-model failures recorded. Run a budgeted verification probe to confirm live upstream access.',
                      '暂无单模型异常记录。如需确认实时上游可用性，可发起带预算的单次验证。',
                    )}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={loading || probing || allIsolatedBlockedByRetryAfter}
            onClick={() => {
              setError('');
              resetBudget(); setConfirmingProbe(prev => !prev);
            }}
          >
            <IconRefresh size={14} className={probing ? 'animate-spin' : undefined} aria-hidden="true" />
            <span>
              {probing
                ? uiT('Verifying…', '验证中…')
                : uiT('Verify with budget', '带预算验证')}
            </span>
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={loading || probing}
            onClick={() => void loadHealth()}
          >
            {uiT('Refresh')}
          </Button>
        </div>
      </div>

      {confirmingProbe && !allIsolatedBlockedByRetryAfter && (
        <div
          className="mt-3 rounded-lg border border-border/70 bg-background/85 p-3 text-xs space-y-2"
          data-testid="health-probe-confirm"
        >
          {budgetFields(probing,'protocol')}
          <p className="text-foreground">
            {uiT(
              `Platform pays for this single verification run (up to ${capLabel} for this credential version only). Models still inside an upstream Retry-After window are skipped automatically. Manual clearing without execution evidence is not allowed.`,
              `由平台支付本次单次验证费用（本次上限 ${capLabel}，仅限当前密钥版本，不授予后续自动付费探测）。仍在上游 Retry-After 等待期内的模型会自动跳过；禁止无执行证据手动解除隔离。`,
            )}
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <Button
              type="button"
              size="xs"
              disabled={probing}
              onClick={() => void runAuthorizedProbe()}
            >
              {probing
                ? uiT('Verifying…', '验证中…')
                : uiT(`Confirm verification (max ${capLabel})`, `确认验证（本次上限 ${capLabel}）`)}
            </Button>
            <Button
              type="button"
              size="xs"
              variant="ghost"
              disabled={probing}
              onClick={() => setConfirmingProbe(false)}
            >
              {uiT('Cancel')}
            </Button>
          </div>
        </div>
      )}

      {summary && (
        <p role="status" className="mt-2 text-xs text-muted-foreground">
          {summary.replayed
            ? uiF(
                'Verified {0} model(s): {1} healthy, {2} unhealthy, {3} skipped · spend {4} (replayed).',
                [
                  summary.probed,
                  summary.healthy,
                  summary.unhealthy,
                  summary.skipped,
                  formatProbeSpendUsd(summary.probe_spent_nanos),
                ],
              )
            : uiF(
                'Verified {0} model(s): {1} healthy, {2} unhealthy, {3} skipped · spend {4}.',
                [
                  summary.probed,
                  summary.healthy,
                  summary.unhealthy,
                  summary.skipped,
                  formatProbeSpendUsd(summary.probe_spent_nanos),
                ],
              )}
        </p>
      )}
      {error && (
        <p role="alert" className="mt-2 text-sm text-destructive">
          {uiT(error)}
        </p>
      )}

      {!loading && entries.length > 0 && (
        <div className="mt-3 max-h-56 overflow-y-auto rounded-md border bg-background/70">
          <Table aria-label={uiT('Per-model health status', '单模型健康状态')}>
            <TableHeader>
              <TableRow>
                <TableHead>{uiT('Model')}</TableHead>
                <TableHead>{uiT('Status')}</TableHead>
                <TableHead className="text-right">{uiT('Checked', '检测时间')}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {entries.map(entry => {
                const detail = entryDetailLine(entry, uiT, uiF, isZh);
                return (
                  <TableRow key={entry.model_alias}>
                    <TableCell className="whitespace-normal">
                      <div className="font-mono text-xs break-all">{entry.model_alias}</div>
                      {detail && (
                        <div className="mt-0.5 text-[11px] text-muted-foreground">{detail}</div>
                      )}
                    </TableCell>
                    <TableCell className="whitespace-nowrap align-top">
                      {healthBadge(entry, uiT)}
                    </TableCell>
                    <TableCell className="text-right text-xs text-muted-foreground tabular-nums whitespace-nowrap align-top">
                      {formatDateTime(entry.last_checked_at)}
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        </div>
      )}
    </div>
  );
}
