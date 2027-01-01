import { formatUserFacingError } from '@/lib/user-facing-error';
import { formatExactNanos, useProbeBudget } from '@/features/providers/use-probe-budget';
import { useCallback, useEffect, useRef, useState } from 'react';
import { IconHeartbeat, IconLoader2, IconRefresh } from '@tabler/icons-react';
import type {
  ProviderRateRecovery,
  ProviderRateRecoveryInput,
  ProbeVendorModelHealthInput,
  ProbeVendorModelHealthResult,
  VendorModelHealthEntry,
} from '@niu-io/sdk/admin';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { ListRowsSkeleton } from '@/components/PageSkeletons';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { readLocale as readUILocale, useLocale as useUILocale } from '@/shell/ui-locale';
import { request, type ProviderModel } from '../api';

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

type Translate = (en: string, zh: string) => string;

function nextStep(entry: VendorModelHealthEntry, t: Translate) {
  if (!entry.active_unhealthy) return t('Access verified.', '已验证可访问。');
  switch (entry.status) {
    case 'refused': return t('Check that this key can access the model in the provider console, then verify again.', '请在供应商控制台核对这把密钥是否有权调用此模型，调整后再验证。');
    case 'not_found': return t('Check the model ID and availability. Edit the model if the ID changed.', '请核对上游模型 ID 和在售状态。若 ID 已变化，请返回编辑模型。');
    case 'region_unavailable': return t('Check availability in your deployment region or choose another provider.', '请核对部署地区是否在服务范围内，或改用其他渠道。');
    case 'rate_limited': return t('Check quota and request limits before retrying.', '请核对上游额度与请求频率限制，再重新验证。');
    default: return t('Check access before retrying.', '请核对访问权限后再验证。');
  }
}

function resultMessage(status: string | undefined, t: Translate) {
  switch (status) {
    case 'healthy': return t('Verification succeeded.', '验证通过。');
    case 'skipped_unpriced': return t('No request sent. Confirm the purchase price first.', '未发起调用，请先确认采购价。');
    case 'skipped_changed': return t('No request sent. Review the updated model or connection.', '模型或连接已更改，请重新核对。未发起调用。');
    case 'skipped_budget_exhausted': return t('No request sent. Estimated cost exceeds the limit.', '未发起调用，预计费用超过本次上限。');
    case 'skipped_unbounded': return t('No request sent. Check the price currency and billing items.', '未发起调用，请核对采购币种和计费项，当前无法确定费用上限。');
    case 'skipped_retry_after_active': return t('No request sent. Wait for the provider limit to expire.', '未发起调用，请等上游限流结束。');
    case 'credentials_rejected': return t('Check or replace this API key.', '密钥未通过认证，请检查或更换密钥。');
    case 'capability_unconfirmed':
    case 'uncertain': return t('Result uncertain. Check usage before retrying.', '结果未确认，请先核对用量再决定是否重试。');
    case undefined: return t('Model unavailable. Refresh the model list.', '找不到该模型，请刷新模型列表。');
    default: return t('Verification failed. Check provider access.', '验证未通过，请核对上游访问权限。');
  }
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
          {uiT('Rate limited · recheck', '限流已过 · 待验证')}
        </Badge>
      );
    }
    if (entry.status === 'region_unavailable') {
      return (
        <Badge variant="outline" className="font-normal text-amber-700 dark:text-amber-400">
          {uiT('Region blocked · recheck', '区域受限 · 待验证')}
        </Badge>
      );
    }
    if (entry.status === 'not_found') {
      return (
        <Badge variant="outline" className="font-normal text-amber-700 dark:text-amber-400">
          {uiT('Not found · recheck', '模型不存在 · 待验证')}
        </Badge>
      );
    }
    return (
      <Badge variant="outline" className="font-normal text-amber-700 dark:text-amber-400">
        {uiT('Access denied · recheck', '拒绝访问 · 待验证')}
      </Badge>
    );
  }
  if (entry.status === 'rate_limited') {
    return (
      <Badge variant="destructive" className="font-normal">
        {uiT('Rate limited', '上游限流')}
      </Badge>
    );
  }
  if (entry.status === 'region_unavailable') {
    return (
      <Badge variant="destructive" className="font-normal">
        {uiT('Region blocked', '区域受限')}
      </Badge>
    );
  }
  if (entry.status === 'not_found') {
    return (
      <Badge variant="destructive" className="font-normal">
        {uiT('Not found', '模型不存在')}
      </Badge>
    );
  }
  return (
    <Badge variant="destructive" className="font-normal">
      {uiT('Access denied', '拒绝访问')}
    </Badge>
  );
}

function entryDetailLine(
  entry: VendorModelHealthEntry,
  uiT: (en: string, zh?: string) => string,
  isZh: boolean,
): string | null {
  if (!entry.active_unhealthy) return null;
  if (entry.retry_after_remaining_seconds && entry.retry_after_remaining_seconds > 0) {
    const duration = formatDurationCompact(entry.retry_after_remaining_seconds, isZh);
    const until = entry.retry_after_until ? formatDateTime(entry.retry_after_until) : null;
    return until
      ? uiT(`Provider asked to wait (${duration} left, until ${until})`, `上游要求等待（剩余 ${duration}，至 ${until}）`)
      : uiT(`Provider asked to wait (${duration} left)`, `上游要求等待（剩余 ${duration}）`);
  }
  if (entry.cooling_down && entry.unhealthy_until) {
    const until = formatDateTime(entry.unhealthy_until);
    return uiT(`Paused until ${until}`, `已暂停至 ${until}`);
  }
  if (entry.awaiting_verification) {
    if (entry.auto_recheck_state === 'budget_required') {
      return uiT(
        'Ready to recheck (approval needed)',
        '等待已过 · 需确认预算后再验证',
      );
    }
    if (entry.auto_recheck_state === 'uncertain_stopped') {
      return uiT(
        'Last check unclear — check usage first',
        '上次探测结果待核对，已停止自动重试',
      );
    }
    return uiT(
      'Waiting for a passing check to resume',
      '需验证通过后方可恢复',
    );
  }
  return null;
}

function RateRecovery({
  token, vendorId, revision, apiBase, recovery, refresh, busy,
}: {
  token: string;
  vendorId: string;
  revision: number;
  apiBase?: string;
  recovery: ProviderRateRecovery;
  refresh: () => Promise<void>;
  busy: boolean;
}) {
  const { t } = useUILocale();
  const [editing, setEditing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const { budgetFields, capNanos, probeCurrency, capLabel, resetBudget } = useProbeBudget(apiBase);
  const remaining = recovery.cap_nanos - recovery.allocated_nanos;
  const active = recovery.active && Date.parse(recovery.expires_at ?? '') > Date.now();
  async function save(allow: boolean) {
    if (busy || saving || (allow && !editing)) return;
    setSaving(true);
    setFailed(false);
    const input: ProviderRateRecoveryInput = {
      expected_revision: revision,
      expected_version: recovery.version,
      authorize_rate_recovery: allow,
      currency: allow ? probeCurrency : recovery.currency ?? probeCurrency,
      cap_nanos: allow ? capNanos : 0,
    };
    try {
      await request(token, `/api/v1/admin/providers/connections/${encodeURIComponent(vendorId)}/recovery`, 'PUT', input);
      setEditing(false);
      await refresh();
    } catch {
      setFailed(true);
      setEditing(false);
      await refresh();
    } finally {
      setSaving(false);
    }
  }
  if (!active && !editing && !failed) {
    return (
      <details className="mt-3 border-t pt-3 text-sm">
        <summary className="cursor-pointer select-none text-xs text-muted-foreground hover:text-foreground">
          {t('Automatic checks after rate limits (Off)', '限流后自动验证（已关闭）')}
        </summary>
        <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2">
          <p className="text-xs text-muted-foreground">{t('Single checks never enable auto-spend.', '单次验证不会开启自动扣费。')}</p>
          <Button type="button" size="sm" variant="outline" disabled={busy || saving} onClick={() => {
            resetBudget();
            setEditing(true);
            setFailed(false);
          }}>
            {t('Set 24h limit', '设置 24 小时额度')}
          </Button>
        </div>
      </details>
    );
  }
  return (
    <section className="mt-3 space-y-2 border-t pt-3 text-sm">
      <h4 className="font-medium">{t('Automatic checks after rate limits', '限流后自动验证')}</h4>
      {active ? (
        <>
          <p role="status" className="text-xs text-muted-foreground tabular-nums">
            {t('Remaining', '剩余')} {recovery.currency} {formatExactNanos(remaining)} / {formatExactNanos(recovery.cap_nanos)}
            {' · '}{t('Expires', '到期')} {formatDateTime(recovery.expires_at)}
          </p>
          <Button type="button" size="sm" variant="outline" disabled={busy || saving} onClick={() => void save(false)}>
            {t('Revoke authorization', '撤销授权')}
          </Button>
        </>
      ) : editing ? (
        <>
          <p className="text-xs text-muted-foreground">{t(
            'Allows paid checks after a 429 wait for 24 hours (no auto-renewal).',
            '429 等待结束后自动验证，24 小时或换钥后失效，不自动续期。',
          )}</p>
          {budgetFields(busy || saving, 'recovery')}
          <div className="flex flex-wrap gap-2">
            <Button type="button" size="sm" disabled={busy || saving} onClick={() => void save(true)}>
              {t(`Authorize ${capLabel}`, `授权 ${capLabel}`)}
            </Button>
            <Button type="button" size="sm" variant="outline" disabled={saving} onClick={() => setEditing(false)}>
              {t('Cancel', '取消')}
            </Button>
          </div>
        </>
      ) : (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="text-xs text-muted-foreground">{t('Off. Single checks never enable auto-spend.', '已关闭。')}</p>
          <Button type="button" size="sm" variant="outline" disabled={busy || saving} onClick={() => {
            resetBudget();
            setEditing(true);
            setFailed(false);
          }}>
            {t('Set 24h limit', '设置 24 小时额度')}
          </Button>
        </div>
      )}
      {failed && <p role="alert">{t('Could not confirm the change. Refresh and check the current authorization.', '未能确认变更，请刷新核对当前授权。')}</p>}
    </section>
  );
}

export default function ConnectionModelHealth({
  apiBase,
  token,
  vendorId,
  expectedRevision,
  expectedModelRevision,
  modelAlias,
  savedRoute,
  quoteCurrency,
  onChanged,
}: {
  token: string;
  vendorId: string;
  apiBase?: string;
  expectedRevision?: number;
  expectedModelRevision?: number;
  modelAlias?: string;
  savedRoute?: Pick<ProviderModel, 'revision' | 'upstream_model'>;
  quoteCurrency?: string;
  onChanged?: () => void;
}) {
  const { t: uiT, locale } = useUILocale();
  const { probeCurrency, capLabel, capNanos, resetBudget, budgetFields, reviewFirst, reviewNotice } = useProbeBudget(apiBase);
  const isZh = locale === 'zh-CN';
  const connection = `/api/v1/admin/providers/connections/${encodeURIComponent(vendorId)}`;
  const endpoint = `${connection}/health`;
  const preflight = useRef<AbortController | null>(null);
  useEffect(() => () => preflight.current?.abort(), [connection, token, expectedRevision, modelAlias, savedRoute]);
  const [showRecovery, setShowRecovery] = useState(modelAlias === undefined);
  const [recovery, setRecovery] = useState<ProviderRateRecovery | null>(null);
  const [entries, setEntries] = useState<VendorModelHealthEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [confirmingProbe, setConfirmingProbe] = useState(false);
  const [probing, setProbing] = useState(false);
  const [summary, setSummary] = useState<(ProbeVendorModelHealthResult & { currency: string }) | null>(null);
  const [error, setError] = useState('');

  const loadHealth = useCallback(
    async (signal?: AbortSignal, passive = false) => {
      if (!passive) setLoading(true);
      setError('');
      try {
        const { data, recovery: decision } = await request<{ data: VendorModelHealthEntry[]; recovery?: ProviderRateRecovery | null }>(
          token,
          endpoint,
          'GET',
          undefined,
          signal,
        );
        if (!signal?.aborted) {
          setRecovery(decision ?? null);
          const rows = Array.isArray(data) ? data : [];
          const visible = modelAlias === undefined ? rows : rows.filter((row) => row.model_alias === modelAlias);
          if (visible.some(row => row.status === 'rate_limited')) setShowRecovery(true);
          setEntries(visible);
        }
      } catch (cause) {
        if (!signal?.aborted) {
          setError(formatUserFacingError(cause, 'Could not load model health.'));
        }
      } finally {
        if (!signal?.aborted) setLoading(false);
      }
    },
    [token, endpoint, modelAlias],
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

  const scoped = modelAlias !== undefined;
  const entry = scoped ? entries[0] : undefined;
  const pending = entries.filter(row => row.status === 'rate_limited' && row.active_unhealthy &&
    (row.auto_recheck_state === 'scheduled' || row.auto_recheck_state === 'in_progress'));
  const automatic = !!recovery?.active && pending.length > 0;
  const needsAccessCheck = !!savedRoute && !entry;
  const reviewedRevision = savedRoute?.revision ?? expectedModelRevision;
  const reviewChanged = scoped && summary?.results?.[0]?.status === 'skipped_changed';
  const canVerify = !loading && !error && !probing && !allIsolatedBlockedByRetryAfter && !automatic &&
    (!scoped || (!!modelAlias && (entry?.active_unhealthy || needsAccessCheck) &&
      expectedRevision != null && reviewedRevision != null && !reviewChanged));
  const refreshCount = useRef(0);
  const wasRecovering = useRef(false);
  const retryDelay = entry?.retry_after_remaining_seconds;
  useEffect(() => {
    if (!automatic) {
      refreshCount.current = 0;
      if (wasRecovering.current && !entries.some(row => row.active_unhealthy && row.status === 'rate_limited')) {
        wasRecovering.current = false;
        onChanged?.();
      }
    } else {
      wasRecovering.current = true;
    }
  }, [automatic, entries, onChanged]);

  // Read just this key's health, never the full inventory while awaiting recovery.
  useEffect(() => {
    if (loading || error || probing || confirmingProbe || (!automatic && !retryDelay)) return;
    if (refreshCount.current >= 18) return;
    const controller = new AbortController();
    const delay = retryDelay ? Math.min((retryDelay + 1) * 1000, 86400000) : 5000;
    const timer = window.setTimeout(() => {
      refreshCount.current += 1;
      void loadHealth(controller.signal, true);
    }, delay);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [entries, automatic, retryDelay, loadHealth, loading, probing, confirmingProbe, error]);

  async function runAuthorizedProbe() {
    if (!canVerify || !confirmingProbe || preflight.current || (savedRoute && (!modelAlias || reviewFirst))) return;
    setProbing(true);
    setError('');
    setSummary(null);
    try {
      if (savedRoute) {
        // The probe API checks the key revision. Re-read the saved model, too.
        const controller = new AbortController();
        preflight.current = controller;
        const { data } = await request<{ data: ProviderModel[] }>(
          token, `${connection}/models`, 'GET', undefined, controller.signal,
        );
        if (controller.signal.aborted) return;
        const current = data.find(row => row.vendor_id === vendorId && row.alias === modelAlias);
        if (!current || current.revision !== savedRoute.revision || current.upstream_model !== savedRoute.upstream_model ||
            !(current.configured_enabled ?? current.enabled)) {
          setError(uiT('The model changed. Reopen it to review access. No check was sent.', '模型已更改，请重新打开并核对。未发起验证。'));
          setConfirmingProbe(false);
          return;
        }
      }
      const payload: ProbeVendorModelHealthInput = {
        ...(scoped ? { expected_model_revision: reviewedRevision } : {}),
        ...(modelAlias !== undefined ? { aliases: [modelAlias], limit: 1 } : {}),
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
      setSummary({ ...data, currency: probeCurrency });
      setConfirmingProbe(false);
      await loadHealth();
      if (!scoped || data.results?.[0]?.status !== 'skipped_changed') onChanged?.();
    } catch (cause) {
      if (!preflight.current?.signal.aborted) {
        setError(formatUserFacingError(cause, 'Could not verify model health.'));
        setConfirmingProbe(false);
      }
    } finally {
      preflight.current = null;
      setProbing(false);
    }
  }

  return (
    <div className="border-t border-border/60 pt-4" data-testid="connection-model-health">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          {scoped ? (
            loading ? <ListRowsSkeleton rows={1} label={uiT('Checking model health…', '正在检查模型健康…')} /> : entry ? (
              <div className="space-y-2 text-sm">
                <div className="flex flex-wrap items-center gap-2">
                  {healthBadge(entry, uiT)}
                  <span className="text-xs text-muted-foreground">{formatDateTime(entry.last_checked_at)}</span>
                </div>
                <p>{automatic
                  ? uiT('Auto-verification scheduled.', '已安排自动验证，无需手动重试。')
                  : entry.status === 'rate_limited' && recovery?.active && entry.auto_recheck_state === 'budget_required'
                    ? uiT('Auto-check stopped. Check currency and limit.', '自动验证已停止，请核对币种和剩余额度。')
                    : nextStep(entry, uiT)}</p>
                {allIsolatedBlockedByRetryAfter && (
                  <p>{uiT('Upstream wait', '上游等待')} · {formatDurationCompact(entry.retry_after_remaining_seconds ?? 0, isZh)}</p>
                )}
              </div>
            ) : !error && <p className="text-sm text-muted-foreground">{savedRoute
              ? uiT('New protocols saved. Verify access before this route can take requests. You can review the cost limit first.', '新协议已保存。此渠道需重新验证才能接收请求。可先核对费用上限。')
              : uiT('Refresh models to check access.', '请刷新模型列表核对状态。')}</p>
          ) : (<>
          <h3 className="flex items-center gap-1.5 text-sm font-medium">
            <IconHeartbeat size={15} aria-hidden="true" className="text-muted-foreground" />
            <span>{uiT('Model health', '模型健康')}</span>
          </h3>
          {loading ? (
            <div className="mt-1 flex items-center gap-1.5 text-xs text-muted-foreground" role="status">
              <IconLoader2 size={13} className="animate-spin" aria-hidden="true" />
              <span>{uiT('Checking health…', '正在检查健康状态…')}</span>
            </div>
          ) : (
            <p className="mt-1 text-sm text-muted-foreground">
              {isolatedEntries.length > 0
                ? allIsolatedBlockedByRetryAfter && minRetryAfterRemaining !== null
                  ? uiT(
                      `${isolatedEntries.length} model(s) waiting for upstream Retry-After (${formatDurationCompact(minRetryAfterRemaining, isZh)} left).`,
                      `${isolatedEntries.length} 个模型等待上游限流结束（剩余 ${formatDurationCompact(minRetryAfterRemaining, isZh)}）。`,
                    )
                  : awaitingVerificationCount > 0
                    ? uiT(
                        `${isolatedEntries.length} model(s) awaiting verification before routing resumes.`,
                        `${isolatedEntries.length} 个模型待验证通过后恢复路由。`,
                      )
                    : uiT(
                        `${isolatedEntries.length} model(s) isolated by upstream errors.`,
                        `${isolatedEntries.length} 个模型因上游异常隔离。`,
                      )
                : entries.length > 0
                  ? uiT(`${entries.length} model(s) healthy.`, `${entries.length} 个模型正常。`)
                  : uiT('No model failures recorded.', '暂无模型异常。')}
            </p>
          )}
          </>)}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={!canVerify || confirmingProbe}
            onClick={() => {
              setError('');
              resetBudget(quoteCurrency); setConfirmingProbe(true);
            }}
          >
            <span>
              {probing
                ? uiT('Verifying…', '验证中…')
                : scoped ? uiT('Verify this model', '仅验证此模型') : uiT('Verify models', '验证模型')}
            </span>
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={loading || probing}
            onClick={() => { refreshCount.current = 0; void loadHealth(); }}
          >
            <IconRefresh size={14} className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
            <span>{uiT('Refresh')}</span>
          </Button>
        </div>
      </div>

      {scoped && reviewedRevision == null && entry && !loading && (
        <p role="status" className="mt-2 text-xs text-muted-foreground">
          {uiT('Refresh the model list and reopen this check to review the current route.', '请刷新模型列表，再打开验证窗口核对当前渠道。')}
        </p>
      )}
      {confirmingProbe && !automatic && !allIsolatedBlockedByRetryAfter && (
        <div
          className="mt-3 space-y-2 border-t border-border/60 pt-3 text-xs"
          data-testid="health-probe-confirm"
        >
          {budgetFields(probing,'protocol')}
          {savedRoute && reviewFirst && <p role="status" className="text-muted-foreground">{reviewNotice}</p>}
          <p className="text-muted-foreground">
            {scoped
              ? uiT('One-time check for this model only.', '仅验证此模型一次，不自动重试。')
              : uiT('One-time check for up to 50 enabled models on this key.', '最多验证 50 个已启用模型，共用上限。')}
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <Button
              type="button"
              size="xs"
              disabled={!canVerify || (!!savedRoute && reviewFirst)}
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
          {scoped ? resultMessage(summary.results?.[0]?.status, uiT) : uiT(
            `Checked ${summary.probed}, healthy ${summary.healthy}, unhealthy ${summary.unhealthy}, skipped ${summary.skipped}`,
            `已验证 ${summary.probed} 个，可用 ${summary.healthy} 个，异常 ${summary.unhealthy} 个，跳过 ${summary.skipped} 个`,
          )}
          {' · '}{summary.results?.some(r => r.status === 'uncertain' && r.actual_cost_nanos == null)
            ? uiT('Final cost pending', '最终费用待核对')
            : <>{uiT('Spend', '本次费用')} {summary.currency} {formatExactNanos(summary.probe_spent_nanos)}</>}
          {summary.replayed && uiT(' (previous result)', '（上次结果）')}
        </p>
      )}
      {error && (
        <p role="alert" className="mt-2 text-sm text-destructive">
          {uiT(error)}
        </p>
      )}

      {!scoped && !loading && entries.length > 0 && (
        <div className="mt-3 max-h-56 overflow-x-auto overflow-y-auto rounded-md border bg-background/70">
          <Table aria-label={uiT('Per-model health status', '单模型健康状态')}>
            <TableHeader>
              <TableRow>
                <TableHead>{uiT('Model')}</TableHead>
                <TableHead>{uiT('Status')}</TableHead>
                <TableHead className="hidden text-right sm:table-cell">{uiT('Checked', '检测时间')}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {entries.map(entry => {
                const detail = entryDetailLine(entry, uiT, isZh);
                return (
                  <TableRow key={entry.model_alias}>
                    <TableCell className="whitespace-normal">
                      <div className="font-mono text-xs break-all">{entry.model_alias}</div>
                      {detail && (
                        <div className="mt-0.5 text-[11px] text-muted-foreground">{detail}</div>
                      )}
                      <div className="mt-0.5 text-[11px] text-muted-foreground tabular-nums sm:hidden">
                        {formatDateTime(entry.last_checked_at)}
                      </div>
                    </TableCell>
                    <TableCell className="whitespace-nowrap align-top">
                      {healthBadge(entry, uiT)}
                    </TableCell>
                    <TableCell className="hidden text-right text-xs text-muted-foreground tabular-nums whitespace-nowrap align-top sm:table-cell">
                      {formatDateTime(entry.last_checked_at)}
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        </div>
      )}
      {recovery && expectedRevision != null && showRecovery && (
        <RateRecovery
          key={recovery.version}
          token={token}
          vendorId={vendorId}
          revision={expectedRevision}
          apiBase={apiBase}
          recovery={recovery}
          refresh={loadHealth}
          busy={loading || probing || confirmingProbe}
        />
      )}
    </div>
  );
}
