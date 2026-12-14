import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { IconAlertTriangle, IconRefresh } from '@tabler/icons-react';
import type { PlatformConnectionIncident } from '@niu-io/sdk/admin';
import PageHeader from '@/components/PageHeader';
import { TableSkeleton } from '@/components/PageSkeletons';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import {
  ProviderRequestError,
  replaceVendorKey,
  type ProviderCostReconciliation,
} from '@/features/providers/api';
import {
  formatCreatedStamp,
  formatDuplicateKeyFeedback,
  formatKeyIdentity,
  localizeReplaceCandidateError,
} from '@/features/providers/components/key-display';
import { isScheduledTimeDue, useScheduledDueRefresh } from '@/features/providers/useScheduledDueRefresh';
import { formatFinancialMoney, money } from '@/lib/money';
import { useDashboardContext } from '@/shell/dashboard-context';
import { catalogTitle } from '@/lib/providers';
import { readLocale, useLocale, type Locale } from '@/shell/ui-locale';
import {
  loadIncidents,
  type EnrichedConnectionIncident,
  type IncidentLegSummary,
  type IncidentOperationRecord,
} from './api';
import IncidentConnection from './IncidentConnection';

function formatClockOnly(iso: string | null | undefined, locale: Locale): string {
  if (!iso) return '';
  const dt = new Date(iso);
  if (!Number.isFinite(dt.getTime())) return '';
  return new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit', hour12: false }).format(dt);
}

function formatSubsecondClock(iso: string | null | undefined, locale: Locale): string {
  if (!iso) return '';
  const dt = new Date(iso);
  if (!Number.isFinite(dt.getTime())) return '';
  return new Intl.DateTimeFormat(locale, {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    fractionalSecondDigits: 3,
    hour12: false,
  } as Intl.DateTimeFormatOptions).format(dt);
}

/** AZ1 364–365: Include seconds for closely spaced events and include date across day boundaries. */
function formatTimelineTimestamp(
  iso: string | null | undefined,
  anchorIso: string | null | undefined,
  locale: Locale,
): string {
  if (!iso) return '';
  const dt = new Date(iso);
  if (!Number.isFinite(dt.getTime())) return '';
  const anchor = anchorIso ? new Date(anchorIso) : new Date();
  const sameDay =
    Number.isFinite(anchor.getTime()) &&
    dt.getFullYear() === anchor.getFullYear() &&
    dt.getMonth() === anchor.getMonth() &&
    dt.getDate() === anchor.getDate();
  if (sameDay) {
    return new Intl.DateTimeFormat(locale, {
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      hour12: false,
    }).format(dt);
  }
  return new Intl.DateTimeFormat(locale, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  }).format(dt);
}

function formatLegLabel(
  leg: IncidentLegSummary | null | undefined,
  locale: Locale,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): string {
  if (!leg) return t('Unknown', '未知');
  const keyText =
    typeof leg.key_ordinal === 'number' && leg.key_ordinal > 0
      ? format('Key {0}', [leg.key_ordinal])
      : leg.credential_hint
        ? formatKeyIdentity({ has_credential: true, credential_hint: leg.credential_hint }, locale, 1)
        : '';
  return keyText ? `${leg.provider_name} · ${keyText}` : leg.provider_name;
}

function formatIncidentKeyTitle(
  incident: EnrichedConnectionIncident,
  locale: Locale,
  t: (en: string, zh?: string) => string,
): string {
  if (typeof incident.key_ordinal === 'number' && incident.key_ordinal > 0) {
    return formatKeyIdentity(
      {
        has_credential: true,
        key_ordinal: incident.key_ordinal,
        credential_hint: incident.credential_hint ?? incident.current_credential_hint,
      },
      locale,
      incident.key_ordinal,
    );
  }
  return incident.connection_name || t('API key', 'API 密钥');
}

function formatShortKeyOrdinal(
  incident: Pick<EnrichedConnectionIncident, 'key_ordinal' | 'connection_name'>,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
  t: (en: string, zh?: string) => string,
): string {
  if (typeof incident.key_ordinal === 'number' && incident.key_ordinal > 0) {
    return format('Key {0}', [incident.key_ordinal]);
  }
  return incident.connection_name || t('API key', 'API 密钥');
}

function notificationLabel(t: (english: string, chinese?: string) => string, value: PlatformConnectionIncident['notifications']) {
  if (value.state === 'delivered') return t('Receiver acknowledged', '接收方已确认');
  if (value.state === 'failed') return t('Delivery failed', '送达失败');
  if (value.state === 'sending') return t('Sending', '发送中');
  if (value.state === 'queued') return t('Queued', '排队中');
  if (value.state === 'no_recipients') return t('No affected workspace', '无受影响工作空间');
  const missing = value.not_configured + value.authority_inactive;
  return `${t('Incomplete', '不完整')} · ${missing} ${t('not notified', '未通知')}`;
}

function formatReconciliationKey(
  ordinal: number | null | undefined,
  hint: string | null | undefined,
  createdAt: string | null | undefined,
  locale: Locale,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): string {
  const base =
    typeof ordinal === 'number' && ordinal > 0
      ? formatKeyIdentity(
          { has_credential: true, key_ordinal: ordinal, credential_hint: hint },
          locale,
          ordinal,
        )
      : hint || t('API key', 'API 密钥');
  const added = formatCreatedStamp(createdAt ?? null, locale);
  if (!added) return base;
  return `${base} · ${format('Added {0}', [added])}`;
}

function IncidentList({ token, status }: { token: string; status: 'active' | 'resolved' }) {
  const { locale, t, format } = useLocale();
  const [rows, setRows] = useState<EnrichedConnectionIncident[]>([]);
  const [reconciliations, setReconciliations] = useState<ProviderCostReconciliation[]>([]);
  const [detailTarget, setDetailTarget] = useState<ProviderCostReconciliation | null>(null);
  const [impactTarget, setImpactTarget] = useState<EnrichedConnectionIncident | null>(null);
  const [selectedSwitchOp, setSelectedSwitchOp] = useState<IncidentOperationRecord | null>(null);
  const [replaceTarget, setReplaceTarget] = useState<EnrichedConnectionIncident | null>(null);
  const [replaceRecoveredAt, setReplaceRecoveredAt] = useState<string | null>(null);
  const [replaceRecovered, setReplaceRecovered] = useState(false);
  const [replaceApiKey, setReplaceApiKey] = useState('');
  const [replaceBusy, setReplaceBusy] = useState(false);
  const [replaceError, setReplaceError] = useState('');
  const [replaceNotice, setReplaceNotice] = useState('');
  const replaceInputRef = useRef<HTMLInputElement | null>(null);
  const replaceIdemRef = useRef<string | null>(null);
  const rejectedValuesRef = useRef<Map<string, string>>(new Map());
  const detailTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [cursor, setCursor] = useState<string>();
  const [next, setNext] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    setError(false);
    void loadIncidents(token, status, controller.signal, cursor)
      .then(page => {
        if (controller.signal.aborted) return;
        setRows(previous => (cursor ? [...previous, ...page.data] : page.data));
        if (!cursor) {
          setReconciliations(Array.isArray(page.cost_reconciliations) ? page.cost_reconciliations : []);
        }
        setNext(page.next_before);
      })
      .catch(() => {
        if (!controller.signal.aborted) setError(true);
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [token, status, cursor, retry]);

  // AO1 291–294 / AV1 .127: Auto-refresh open Incidents views as scheduled credential revalidations come due.
  const revalidationDueTimestamps = useMemo(
    () =>
      status === 'active'
        ? rows
            .map(item => item.revalidation?.next_check_at)
            .filter((value): value is string => Boolean(value))
        : [],
    [rows, status],
  );
  const hasRevalidationChecking = useMemo(
    () => status === 'active' && rows.some(item => item.revalidation?.state === 'checking'),
    [rows, status],
  );
  const { nowMs } = useScheduledDueRefresh({
    dueTimestamps: revalidationDueTimestamps,
    hasActiveWork: hasRevalidationChecking,
    enabled: Boolean(token && status === 'active'),
    onRefresh: useCallback(() => {
      setCursor(undefined);
      setRetry(v => v + 1);
    }, []),
  });

  // AV1 .128 (343): While the targeted Replace dialog stays open, poll live incident state every 5s.
  // The instant the original key recovers independently, immediately switch the dialog body to 343,
  // clear any unsubmitted candidate, and offer Close only.
  useEffect(() => {
    if (!replaceTarget || replaceRecovered || !token) return;
    let active = true;
    const targetRef = replaceTarget.reference;
    const checkRecovery = async () => {
      const controller = new AbortController();
      try {
        const activePage = await loadIncidents(token, 'active', controller.signal);
        if (!active) return;
        const stillActive = activePage.data.find(item => item.reference === targetRef);
        if (stillActive) {
          setReplaceTarget(stillActive);
          return;
        }
        // No longer active — read resolved list to capture the exact durable recovery timestamp.
        const resolvedPage = await loadIncidents(token, 'resolved', controller.signal).catch(() => null);
        if (!active) return;
        const resolvedMatch = resolvedPage?.data.find(item => item.reference === targetRef);
        setReplaceRecovered(true);
        setReplaceRecoveredAt(
          resolvedMatch?.recovered_at ??
            resolvedMatch?.revalidation?.last_checked_at ??
            new Date().toISOString(),
        );
        setReplaceApiKey('');
        setReplaceError('');
        replaceIdemRef.current = null;
        setRows(activePage.data);
        setNext(activePage.next_before);
        window.dispatchEvent(new CustomEvent('niu:provider-connections-updated'));
      } catch {
        // Ignore transient poll errors; submit also rechecks server-side via require_incident_active.
      }
    };
    const timer = window.setInterval(() => {
      void checkRecovery();
    }, 5_000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [replaceTarget, replaceRecovered, token]);

  // AZ1 .135 (364–365): While a resolved incident detail dialog stays open awaiting its
  // first qualifying customer call, refresh durable evidence without sending any test call.
  useEffect(() => {
    if (!impactTarget || impactTarget.status !== 'resolved' || impactTarget.first_recovered_request_at || !token) {
      return;
    }
    let active = true;
    const targetRef = impactTarget.reference;
    const poll = async () => {
      const controller = new AbortController();
      try {
        const page = await loadIncidents(token, 'resolved', controller.signal);
        if (!active) return;
        const fresh = page.data.find(item => item.reference === targetRef);
        if (fresh) {
          setImpactTarget(fresh);
          setRows(prev => prev.map(r => (r.reference === targetRef ? fresh : r)));
        }
      } catch {
        // Leave last durable evidence intact on transient poll errors.
      }
    };
    const timer = window.setInterval(() => {
      void poll();
    }, 5_000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [impactTarget, token]);

  // AQ1 .113 (310) / AV1 .125 (337): Deduplicate switched operations by operation_id across active incidents.
  // Lead with continuity of service (identifying the serving key for same-provider switches, or
  // serving provider for cross-provider switches) and verified single charge.
  const groupedSwitchSummary = useMemo(() => {
    if (status !== 'active' || rows.length === 0) return null;
    const seenOps = new Map<string, IncidentOperationRecord>();
    const takeoverProviders = new Set<string>();
    const sameProviderServingKeys = new Set<number>();
    let allSameProvider = true;

    for (const row of rows) {
      for (const op of row.operation_impact?.operations ?? []) {
        if (op.outcome === 'switched_succeeded' && !seenOps.has(op.operation_id)) {
          seenOps.set(op.operation_id, op);
          const succ = op.succeeded_leg;
          if (succ?.provider_name) {
            takeoverProviders.add(succ.provider_name);
          }
          if (
            succ &&
            op.failed_leg &&
            succ.provider_name === op.failed_leg.provider_name &&
            typeof succ.key_ordinal === 'number' &&
            succ.key_ordinal > 0
          ) {
            sameProviderServingKeys.add(succ.key_ordinal);
          } else {
            allSameProvider = false;
          }
        }
      }
    }
    if (seenOps.size === 0) return null;
    const opsList = Array.from(seenOps.values());
    let totalChargesNanos = 0n;
    let chargeCurrency: string | null = null;
    let mixedCurrencies = false;
    let allSingleCharged = true;
    for (const op of opsList) {
      if (op.charge_count > 1) allSingleCharged = false;
      if (op.charge_currency) {
        if (chargeCurrency && chargeCurrency !== op.charge_currency) {
          mixedCurrencies = true;
        } else {
          chargeCurrency = op.charge_currency;
        }
        try {
          totalChargesNanos += BigInt(op.charge_nanos || '0');
        } catch {
          // ignore malformed nanos
        }
      }
    }
    const singleServingKey =
      allSameProvider && sameProviderServingKeys.size === 1
        ? Array.from(sameProviderServingKeys)[0]
        : null;
    return {
      count: opsList.length,
      ops: opsList,
      providers: Array.from(takeoverProviders),
      singleServingKey,
      allSingleCharged,
      totalChargeText:
        !mixedCurrencies && chargeCurrency && totalChargesNanos > 0n
          ? money(totalChargesNanos.toString(), chargeCurrency)
          : null,
    };
  }, [rows, status]);

  function openReplaceDialog(incident: EnrichedConnectionIncident, trigger: HTMLButtonElement | null) {
    detailTriggerRef.current = trigger;
    setReplaceTarget(incident);
    setReplaceRecovered(false);
    setReplaceRecoveredAt(null);
    setReplaceApiKey('');
    setReplaceError('');
    setReplaceNotice('');
    replaceIdemRef.current = null;
    rejectedValuesRef.current = new Map();
  }

  function closeReplaceDialog() {
    setReplaceTarget(null);
    setReplaceRecovered(false);
    setReplaceRecoveredAt(null);
    setReplaceApiKey('');
    setReplaceError('');
    replaceIdemRef.current = null;
    rejectedValuesRef.current = new Map();
  }

  function focusReplaceInputSoon() {
    window.requestAnimationFrame(() => {
      replaceInputRef.current?.focus();
    });
  }

  async function handleSubmitReplace() {
    if (!replaceTarget?.vendor_id || replaceBusy || replaceRecovered) return;
    const trimmedKey = replaceApiKey.trim();
    if (!trimmedKey) return;

    // AV1 .126 (340): Suppress repeated submission of an unchanged rejected/duplicate candidate.
    const priorRejection = rejectedValuesRef.current.get(trimmedKey);
    if (priorRejection) {
      setReplaceError(priorRejection);
      setReplaceApiKey('');
      focusReplaceInputSoon();
      return;
    }

    setReplaceBusy(true);
    setReplaceError('');
    replaceIdemRef.current ??= crypto.randomUUID();
    const expectedRev =
      replaceTarget.vendor_revision ??
      replaceTarget.current_credential_version ??
      replaceTarget.credential_version ??
      1;
    try {
      const result = await replaceVendorKey(
        token,
        replaceTarget.vendor_id,
        trimmedKey,
        expectedRev,
        {
          idempotencyKey: replaceIdemRef.current,
          requireIncidentActive: true,
          incidentReference: replaceTarget.reference,
        },
      );

      // AV1 .128 (343): Original key recovered independently before submit — never mutate it.
      if (result.outcome === 'already_recovered') {
        replaceIdemRef.current = null;
        setReplaceRecovered(true);
        setReplaceRecoveredAt(result.recovered_at ?? new Date().toISOString());
        setReplaceApiKey('');
        setReplaceError('');
        window.dispatchEvent(new CustomEvent('niu:provider-connections-updated'));
        setCursor(undefined);
        setRetry(v => v + 1);
        return;
      }

      // AV1 .126 (339): Report duplicate by authorized key label & masked hint, clear & refocus.
      if (result.outcome === 'duplicate') {
        replaceIdemRef.current = null;
        const msg = formatDuplicateKeyFeedback(result.data, locale, {
          includeDisambiguation: true,
        });
        rejectedValuesRef.current.set(trimmedKey, msg);
        setReplaceError(msg);
        setReplaceApiKey('');
        focusReplaceInputSoon();
        return;
      }

      if (result.outcome === 'verification_uncertain') {
        replaceIdemRef.current = null;
        const msg = localizeReplaceCandidateError(
          result.error?.type ?? 'probe_execution_uncertain',
          replaceTarget.provider?.name,
          locale,
        );
        rejectedValuesRef.current.set(trimmedKey, msg);
        setReplaceError(msg);
        setReplaceApiKey('');
        focusReplaceInputSoon();
        return;
      }

      replaceIdemRef.current = null;
      const targetLabel = formatIncidentKeyTitle(replaceTarget, locale, t);
      closeReplaceDialog();
      setReplaceNotice(
        format('Replaced {0}. Active service state refreshed.', [
          replaceTarget.provider ? `${replaceTarget.provider.name} · ${targetLabel}` : targetLabel,
        ]),
      );
      window.dispatchEvent(new CustomEvent('niu:provider-connections-updated'));
      setCursor(undefined);
      setRetry(v => v + 1);
    } catch (err) {
      replaceIdemRef.current = null;
      if (err instanceof ProviderRequestError && err.status === 409) {
        // AQ1 312 / AV1 343: On stale target revision, refresh context and check if it recovered.
        setReplaceError(
          t(
            'This key changed before your edit was submitted. The list has been refreshed; review the latest status before trying again.',
            '提交前该密钥状态已发生变化。已刷新最新记录，请核对当前状态后再操作。',
          ),
        );
        setReplaceApiKey('');
        focusReplaceInputSoon();
        setCursor(undefined);
        setRetry(v => v + 1);
      } else {
        // AV1 .126 (340): Localize candidate rejection by error class — NEVER show raw English!
        const errorCode =
          err instanceof ProviderRequestError ? err.errorType : undefined;
        const msg = localizeReplaceCandidateError(
          errorCode,
          replaceTarget.provider?.name,
          locale,
        );
        rejectedValuesRef.current.set(trimmedKey, msg);
        setReplaceError(msg);
        setReplaceApiKey('');
        focusReplaceInputSoon();
      }
    } finally {
      setReplaceBusy(false);
    }
  }

  const hasAnyItem = rows.length > 0 || (status === 'active' && reconciliations.length > 0);

  // Serving sibling continuity text for the targeted Replace dialog (AV1 338).
  const replaceContinuityNote = useMemo(() => {
    if (!replaceTarget) return '';
    const siblings = Array.isArray(replaceTarget.active_healthy_siblings)
      ? replaceTarget.active_healthy_siblings
      : [];
    const sameProviderSib = siblings.find(
      s =>
        s.same_provider ||
        (s.provider_name &&
          replaceTarget.provider?.name &&
          s.provider_name === replaceTarget.provider.name),
    );
    if (sameProviderSib && typeof sameProviderSib.key_ordinal === 'number' && sameProviderSib.key_ordinal > 0) {
      return format(
        'Key {0} is continuing service in the meantime. Replaced only after verification succeeds; the original key stays unchanged if verification fails.',
        [sameProviderSib.key_ordinal],
      );
    }
    const crossProviderSib = siblings.find(s => Boolean(s.provider_name));
    if (crossProviderSib?.provider_name) {
      return format(
        'Replaced only after verification succeeds. {0} continues serving in the meantime.',
        [crossProviderSib.provider_name],
      );
    }
    return t(
      'Replaced only after verification succeeds. Your existing key stays untouched if verification fails.',
      '验证通过后才会替换。若验证失败，原密钥保持不变。',
    );
  }, [replaceTarget, format, t]);

  return (
    <section
      className="space-y-4"
      aria-label={status === 'active' ? t('Active incidents', '待处理事故') : t('Resolved incidents', '已恢复事故')}
    >
      {error && (
        <Alert variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
            <p>{t('Could not load connection incidents. The current state is unknown.', '无法读取连接事故，当前状态未知。')}</p>
            <Button variant="outline" onClick={() => setRetry(value => value + 1)}>
              {t('Try again', '重试')}
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {replaceNotice && (
        <div role="status" className="rounded-lg border border-border bg-muted/40 px-4 py-2.5 text-sm text-foreground">
          {replaceNotice}
        </div>
      )}

      {/* AQ1 .113 (310) / AV1 .125 (337): Compact continuity-first takeover summary */}
      {groupedSwitchSummary && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card px-4 py-3 text-sm">
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="font-medium text-foreground break-words">
              {groupedSwitchSummary.singleServingKey !== null
                ? format('Key {0} took over', [groupedSwitchSummary.singleServingKey])
                : groupedSwitchSummary.providers.length > 0
                  ? format('{0} took over', [groupedSwitchSummary.providers.join(', ')])
                  : format('{0} automatic switches completed', [groupedSwitchSummary.count])}
            </p>
            <p className="text-xs text-muted-foreground tabular-nums break-words">
              {groupedSwitchSummary.count === 1 && groupedSwitchSummary.totalChargeText
                ? format('Request completed · charged once · {0}', [groupedSwitchSummary.totalChargeText])
                : groupedSwitchSummary.totalChargeText
                  ? format('{0} requests completed · charged once each · {1}', [
                      groupedSwitchSummary.count,
                      groupedSwitchSummary.totalChargeText,
                    ])
                  : format('{0} requests completed without interruption.', [groupedSwitchSummary.count])}
            </p>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={event => {
              detailTriggerRef.current = event.currentTarget;
              if (groupedSwitchSummary.ops.length === 1) {
                setSelectedSwitchOp(groupedSwitchSummary.ops[0]);
              } else if (rows[0]) {
                setImpactTarget(rows[0]);
              }
            }}
          >
            {t('Details', '明细')}
          </Button>
        </div>
      )}

      {/* Z1 .86 (233–234): Historical cross-key supplier cost reconciliation items */}
      {status === 'active' && reconciliations.length > 0 && (
        <ul
          className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border"
          aria-label={t('Purchase cost reconciliations', '采购成本核对')}
        >
          {reconciliations.map(item => {
            const chargeText = item.customer_charge_currency
              ? formatFinancialMoney(item.total_customer_charge_nanos, item.customer_charge_currency)
              : null;
            return (
              <li
                key={`${item.provider_id}:${item.canonical_model_id}:${item.actual_vendor_id}:${item.attributed_vendor_id}`}
                className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 text-sm"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <p className="font-medium text-foreground break-words">
                    {format('{0} purchase costs pending review', [item.affected_requests])}
                  </p>
                  <p className="text-xs text-muted-foreground break-words">
                    {item.provider_name} · {item.display_name || item.canonical_model_id}
                    {chargeText
                      ? ` · ${format('Customer charges {0} (unchanged)', [chargeText])}`
                      : ` · ${t('Customer bills remain unchanged', '客户账单保持不变')}`}
                  </p>
                </div>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={event => {
                    detailTriggerRef.current = event.currentTarget;
                    setDetailTarget(item);
                  }}
                >
                  {t('Details', '明细')}
                </Button>
              </li>
            );
          })}
        </ul>
      )}

      {/* AV1 .125 (310, 337): Compact card rows that fit 2+ incidents cleanly in 390×844.
          Notification delivery and audit counts live in Details rather than crowding the list. */}
      {loading && !hasAnyItem ? (
        <TableSkeleton label={t('Loading incidents…', '正在加载事故…')} rows={3} columns={3} />
      ) : rows.length ? (
        <ul className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border">
          {rows.map(incident => {
            const displayModel = incident.canonical_model_id || incident.model;
            const modelTitle = catalogTitle(displayModel);
            const keyLabel = formatIncidentKeyTitle(incident, locale, t);
            const titleLine =
              typeof incident.key_ordinal === 'number' && incident.key_ordinal > 0 && incident.provider
                ? `${incident.provider.name} · ${keyLabel}`
                : incident.provider && incident.provider.name !== incident.connection_name
                  ? `${incident.provider.name} · ${incident.connection_name}`
                  : incident.connection_name;
            const impact = incident.operation_impact ?? null;
            const siblings = Array.isArray(incident.active_healthy_siblings)
              ? incident.active_healthy_siblings
              : [];
            const hasHealthySibling = siblings.length > 0;
            const isReplaced = Boolean(
              incident.credential_replaced || incident.resolution_kind === 'credential_replaced',
            );
            const isProbeRecovered = incident.resolution_kind === 'readiness_probe';
            const observedClock = formatClockOnly(incident.last_observed_at, locale);
            const replacedClock = formatClockOnly(
              incident.credential_rotated_at ?? incident.recovered_at,
              locale,
            );
            const recoveredClock = formatClockOnly(
              incident.recovered_at ?? incident.revalidation?.last_checked_at,
              locale,
            );
            const reval = incident.revalidation ?? null;
            const revalDue = isScheduledTimeDue(reval?.next_check_at, nowMs);
            const revalClock = !revalDue ? formatClockOnly(reval?.next_check_at, locale) : '';
            const incidentOps = impact?.operations ?? [];

            // Single concise outcome + timestamp line per incident (AV1 337 / 341–342).
            let statusLine: string;
            if (incident.status === 'resolved') {
              if (isReplaced) {
                statusLine = replacedClock
                  ? format('{0} key replaced', [replacedClock])
                  : t('Key replaced', '已换钥恢复');
              } else if (isProbeRecovered) {
                statusLine = recoveredClock
                  ? format('{0} automatic re-check passed', [recoveredClock])
                  : t('Automatic re-check passed', '自动复查通过');
              } else {
                statusLine = recoveredClock
                  ? format('{0} recovered', [recoveredClock])
                  : t('Recovered', '已恢复');
              }
            } else {
              const failPart =
                incident.cause === 'account_restricted'
                  ? observedClock
                    ? format('{0} account restricted', [observedClock])
                    : t('Account restricted', '账户受限')
                  : incident.cause === 'authentication_rejected'
                    ? observedClock
                      ? format('{0} verification failed', [observedClock])
                      : t('Verification failed', '验证未通过')
                    : observedClock
                      ? format('{0} upstream failure', [observedClock])
                      : t('Upstream failure', '上游故障');
              const revalPart =
                !isReplaced && reval
                  ? reval.state === 'checking' || (reval.state === 'scheduled' && revalDue)
                    ? t('Re-checking automatically now', '正在自动复查')
                    : revalClock
                      ? format('{0} auto re-check', [revalClock])
                      : null
                  : null;
              statusLine = revalPart ? `${failPart} · ${revalPart}` : failPart;
            }

            const incompleteNote =
              impact && impact.incomplete_requests > 0
                ? format('{0} incomplete (not charged)', [impact.incomplete_requests])
                : null;

            return (
              <li
                key={incident.reference}
                className="flex flex-wrap items-center justify-between gap-2.5 px-4 py-3 text-sm"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <p className="font-medium text-foreground break-words">{titleLine}</p>
                    {incident.status === 'active' && !hasHealthySibling && (
                      <Badge variant="destructive">{t('Needs attention', '需要处理')}</Badge>
                    )}
                  </div>
                  <p className="text-xs text-muted-foreground break-words tabular-nums">
                    <span>{modelTitle}</span>
                    {modelTitle !== displayModel && <span className="sr-only"> {displayModel}</span>}
                    <span aria-hidden="true"> · </span>
                    <span>{statusLine}</span>
                    {incompleteNote && (
                      <>
                        <span aria-hidden="true"> · </span>
                        <span>{incompleteNote}</span>
                      </>
                    )}
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-1.5">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={event => {
                      detailTriggerRef.current = event.currentTarget;
                      if (
                        incident.status === 'active' &&
                        incidentOps.length === 1 &&
                        incidentOps[0].outcome === 'switched_succeeded'
                      ) {
                        setSelectedSwitchOp(incidentOps[0]);
                      } else {
                        setImpactTarget(incident);
                      }
                    }}
                  >
                    {t('Details', '明细')}
                  </Button>
                  {incident.status === 'active' && !isReplaced && (
                    incident.cause === 'authentication_rejected' && incident.vendor_id ? (
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={event => openReplaceDialog(incident, event.currentTarget)}
                      >
                        {t('Replace', '替换')}
                      </Button>
                    ) : (
                      <Button asChild variant="outline" size="sm">
                        <Link
                          to={
                            incident.provider
                              ? `/admin/providers/${encodeURIComponent(incident.provider.slug)}`
                              : `/admin/incidents?connection=${encodeURIComponent(incident.reference)}`
                          }
                        >
                          {t('Manage', '管理')}
                        </Link>
                      </Button>
                    )
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      ) : (
        !error &&
        !hasAnyItem && (
          <Empty className="min-h-48">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <IconAlertTriangle size={20} aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle>
                {status === 'active'
                  ? t('No active incidents recorded', '暂无待处理事故记录')
                  : t('No recovered incidents recorded', '暂无已恢复事故记录')}
              </EmptyTitle>
              <EmptyDescription>
                {t(
                  'This view covers recognized account restrictions, authentication refusals and repeated upstream failures. Other failures remain in request logs.',
                  '此处显示已识别的账户限制、认证拒绝及上游连续故障，其他失败请查看请求日志。',
                )}
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        )
      )}

      {next && !error && (
        <div className="flex justify-end">
          <Button variant="outline" disabled={loading} onClick={() => setCursor(next)}>
            {loading ? t('Loading…', '加载中…') : t('Load more', '加载更多')}
          </Button>
        </div>
      )}

      {/* AG1 258 / AV1 337: Incident details dialog (preserves request impact, switches,
          notification delivery evidence, and observation audit metadata off the main list). */}
      <Dialog open={Boolean(impactTarget)} onOpenChange={open => { if (!open) setImpactTarget(null); }}>
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!detailTriggerRef.current?.isConnected) return;
            event.preventDefault();
            detailTriggerRef.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {impactTarget?.status === 'resolved'
                ? format('{0} recovered', [formatShortKeyOrdinal(impactTarget, format, t)])
                : t('Incident details', '故障明细')}
            </DialogTitle>
            <DialogDescription>
              {impactTarget
                ? `${impactTarget.provider?.name ?? impactTarget.connection_name} · ${catalogTitle(impactTarget.canonical_model_id || impactTarget.model)}`
                : ''}
            </DialogDescription>
          </DialogHeader>
          {impactTarget && (
            <div className="space-y-4">
              <dl className="divide-y divide-border text-sm">
                {(impactTarget.credential_hint || impactTarget.current_credential_hint) && (
                  <div className="flex items-baseline justify-between gap-4 py-2">
                    <dt className="text-muted-foreground">
                      {impactTarget.provider?.name ?? impactTarget.connection_name}
                    </dt>
                    <dd className="text-right font-medium whitespace-nowrap text-foreground">
                      {impactTarget.credential_hint ?? impactTarget.current_credential_hint}
                    </dd>
                  </div>
                )}
                <div className="flex items-baseline justify-between gap-4 py-2">
                  <dt className="text-muted-foreground">
                    {impactTarget.cause === 'authentication_rejected'
                      ? t('Verification failed', '验证未通过')
                      : t('First observed', '首次观察')}
                  </dt>
                  <dd className="text-right font-medium tabular-nums text-foreground">
                    {formatTimelineTimestamp(
                      impactTarget.first_observed_at,
                      impactTarget.recovered_at ?? impactTarget.last_observed_at,
                      locale,
                    )}
                  </dd>
                </div>
                <div className="flex items-baseline justify-between gap-4 py-2">
                  <dt className="text-muted-foreground">
                    {impactTarget.recovered_at
                      ? impactTarget.resolution_kind === 'readiness_probe'
                        ? t('Automatic re-check passed', '自动复查通过')
                        : impactTarget.resolution_kind === 'credential_replaced'
                          ? t('Key replaced', '已换钥恢复')
                          : t('Recovered at', '恢复时间')
                      : t('Last observed', '最近观察')}
                  </dt>
                  <dd className="text-right font-medium tabular-nums text-foreground">
                    {formatTimelineTimestamp(
                      impactTarget.recovered_at ?? impactTarget.last_observed_at,
                      impactTarget.first_observed_at,
                      locale,
                    )}
                  </dd>
                </div>
                {impactTarget.status === 'resolved' && (
                  <div className="flex items-baseline justify-between gap-4 py-2">
                    <dt className="text-muted-foreground">
                      {t('First succeeded call after recovery', '恢复后首次成功调用')}
                    </dt>
                    <dd className="text-right font-medium tabular-nums text-foreground">
                      {impactTarget.first_recovered_request_at
                        ? formatTimelineTimestamp(
                            impactTarget.first_recovered_request_at,
                            impactTarget.recovered_at,
                            locale,
                          )
                        : t('No new calls yet', '暂无新调用')}
                    </dd>
                  </div>
                )}
                <div className="flex items-baseline justify-between gap-4 py-2">
                  <dt className="text-muted-foreground">{t('Recorded failures', '记录的失败次数')}</dt>
                  <dd className="text-right font-medium tabular-nums text-foreground">
                    {BigInt(impactTarget.observations).toLocaleString(readLocale())}
                  </dd>
                </div>
                <div className="flex items-baseline justify-between gap-4 py-2">
                  <dt className="text-muted-foreground">{t('Notifications', '通知')}</dt>
                  <dd className="text-right font-medium text-foreground">
                    {notificationLabel(t, impactTarget.notifications)}
                  </dd>
                </div>
                {impactTarget.operation_impact && (
                  <>
                    <div className="flex items-baseline justify-between gap-4 py-2">
                      <dt className="text-muted-foreground">{t('Affected requests', '涉及请求')}</dt>
                      <dd className="text-right font-medium tabular-nums text-foreground">
                        {impactTarget.operation_impact.total_requests}
                      </dd>
                    </div>
                    <div className="flex items-baseline justify-between gap-4 py-2">
                      <dt className="text-muted-foreground">{t('Completed via automatic switch', '自动切换完成')}</dt>
                      <dd className="text-right font-medium tabular-nums text-foreground">
                        {impactTarget.operation_impact.switched_succeeded}
                      </dd>
                    </div>
                    <div className="flex items-baseline justify-between gap-4 py-2">
                      <dt className="text-muted-foreground">{t('Incomplete (not charged)', '未完成（未扣款）')}</dt>
                      <dd className="text-right font-medium tabular-nums text-foreground">
                        {impactTarget.operation_impact.incomplete_requests}
                      </dd>
                    </div>
                    {impactTarget.operation_impact.actual_charges_currency && (
                      <div className="flex items-baseline justify-between gap-4 py-2">
                        <dt className="text-muted-foreground">{t('Actual charges', '实际扣款')}</dt>
                        <dd className="text-right font-medium tabular-nums text-foreground">
                          {format('{0} calls', [impactTarget.operation_impact.actual_charges_count])} ·{' '}
                          {money(
                            impactTarget.operation_impact.actual_charges_nanos,
                            impactTarget.operation_impact.actual_charges_currency,
                          )}
                        </dd>
                      </div>
                    )}
                    <div className="flex items-baseline justify-between gap-4 py-2">
                      <dt className="text-muted-foreground">{t('Remaining hold', '仍冻结的金额')}</dt>
                      <dd className="text-right font-medium tabular-nums text-foreground">
                        {impactTarget.operation_impact.actual_charges_currency
                          ? money(
                              impactTarget.operation_impact.outstanding_hold_nanos,
                              impactTarget.operation_impact.actual_charges_currency,
                            )
                          : impactTarget.operation_impact.outstanding_hold_nanos === '0'
                            ? '$0.00'
                            : impactTarget.operation_impact.outstanding_hold_nanos}
                      </dd>
                    </div>
                  </>
                )}
              </dl>
              {(impactTarget.operation_impact?.operations?.length ?? 0) > 0 && (
                <ul className="divide-y divide-border rounded-lg border border-border text-xs">
                  {(impactTarget.operation_impact?.operations ?? []).map(op => (
                    <li key={op.operation_id} className="flex items-center justify-between gap-2 px-3 py-2">
                      <div className="min-w-0 space-y-0.5">
                        <p className="font-medium tabular-nums text-foreground">
                          {formatSubsecondClock(op.occurred_at, locale)} · {op.workspace_name}
                        </p>
                        <p className="text-muted-foreground break-words">
                          {op.succeeded_leg
                            ? `${formatLegLabel(op.failed_leg, locale, t, format)} → ${formatLegLabel(op.succeeded_leg, locale, t, format)}`
                            : formatLegLabel(op.failed_leg, locale, t, format)}
                        </p>
                      </div>
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        onClick={() => {
                          setImpactTarget(null);
                          setSelectedSwitchOp(op);
                        }}
                      >
                        {t('Details', '明细')}
                      </Button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setImpactTarget(null)}>
              {t('Close', '关闭')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* AQ1 311 (.113): Exact per-operation switch detail dialog */}
      <Dialog open={Boolean(selectedSwitchOp)} onOpenChange={open => { if (!open) setSelectedSwitchOp(null); }}>
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!detailTriggerRef.current?.isConnected) return;
            event.preventDefault();
            detailTriggerRef.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>{t('Switch details', '切换明细')}</DialogTitle>
            <DialogDescription className="sr-only">
              {t('Recorded execution, hold, customer charge, and purchase cost for this switched request.', '本次切换请求的实际执行、预留、客户扣款与采购费用明细。')}
            </DialogDescription>
          </DialogHeader>
          {selectedSwitchOp && (
            <dl className="divide-y divide-border text-sm">
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Request time', '请求时间')}</dt>
                <dd className="text-right font-medium tabular-nums text-foreground">
                  {formatSubsecondClock(selectedSwitchOp.occurred_at, locale)}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Workspace', '工作空间')}</dt>
                <dd className="text-right font-medium text-foreground break-words">
                  {selectedSwitchOp.workspace_name}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Did not execute', '未执行')}</dt>
                <dd className="text-right font-medium text-foreground break-words">
                  {formatLegLabel(selectedSwitchOp.failed_leg, locale, t, format)}
                </dd>
              </div>
              {selectedSwitchOp.succeeded_leg && (
                <div className="flex items-baseline justify-between gap-4 py-2.5">
                  <dt className="text-muted-foreground">{t('Completed', '已完成')}</dt>
                  <dd className="text-right font-medium text-foreground break-words">
                    {formatLegLabel(selectedSwitchOp.succeeded_leg, locale, t, format)}
                  </dd>
                </div>
              )}
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Customer charge', '客户扣款')}</dt>
                <dd className="text-right font-medium tabular-nums text-foreground">
                  {selectedSwitchOp.charge_count > 0 && selectedSwitchOp.charge_currency
                    ? `${format('{0} charge(s)', [selectedSwitchOp.charge_count])} · ${money(selectedSwitchOp.charge_nanos, selectedSwitchOp.charge_currency)}`
                    : selectedSwitchOp.outcome === 'incomplete'
                      ? money('0', selectedSwitchOp.outstanding_hold_currency || 'USD')
                      : t('Pending settlement', '待结算')}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Remaining hold', '仍冻结的金额')}</dt>
                <dd className="text-right font-medium tabular-nums text-foreground">
                  {money(
                    selectedSwitchOp.outstanding_hold_nanos || '0',
                    selectedSwitchOp.outstanding_hold_currency || selectedSwitchOp.charge_currency || 'USD',
                  )}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Purchase cost', '采购费用')}</dt>
                <dd className="text-right font-medium tabular-nums text-foreground">
                  {selectedSwitchOp.provider_expense
                    ? selectedSwitchOp.provider_expense.status === 'pending'
                      ? t('Pending review', '待核对')
                      : money(
                          selectedSwitchOp.provider_expense.amount_nanos,
                          selectedSwitchOp.provider_expense.currency,
                        )
                    : selectedSwitchOp.outcome === 'incomplete'
                      ? money('0', selectedSwitchOp.outstanding_hold_currency || 'USD')
                      : t('Pending review', '待核对')}
                </dd>
              </div>
            </dl>
          )}
          <DialogFooter>
            <Button type="button" className="w-full" onClick={() => setSelectedSwitchOp(null)}>
              {t('Close', '关闭')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* AQ1 312 (.114) / AV1 338–340 & 343: Bound single-field Replace Key dialog.
          Immediately transitions to 343 ("已恢复 · 无需替换") when original key recovers. */}
      <Dialog
        open={Boolean(replaceTarget)}
        onOpenChange={open => {
          if (!open && !replaceBusy) {
            closeReplaceDialog();
          }
        }}
      >
        <DialogContent
          className="sm:max-w-md"
          onOpenAutoFocus={event => {
            if (!replaceRecovered) {
              event.preventDefault();
              replaceInputRef.current?.focus();
            }
          }}
          onCloseAutoFocus={event => {
            if (!detailTriggerRef.current?.isConnected) return;
            event.preventDefault();
            detailTriggerRef.current.focus();
          }}
        >
          {replaceRecovered && replaceTarget ? (
            <>
              <DialogHeader>
                <DialogTitle>
                  {format('{0} recovered', [formatShortKeyOrdinal(replaceTarget, format, t)])}
                </DialogTitle>
                <DialogDescription>
                  {replaceTarget.provider
                    ? `${replaceTarget.provider.name} · ${formatIncidentKeyTitle(replaceTarget, locale, t)}`
                    : formatIncidentKeyTitle(replaceTarget, locale, t)}
                </DialogDescription>
              </DialogHeader>
              <p className="text-sm leading-relaxed text-foreground">
                {formatClockOnly(replaceRecoveredAt, locale)
                  ? format(
                      'Automatic verification passed at {0}. The original key is available again; no replacement is needed.',
                      [formatClockOnly(replaceRecoveredAt, locale)],
                    )
                  : t(
                      'Automatic verification passed. The original key is available again; no replacement is needed.',
                      '自动验证已通过。原密钥已可用，无需替换。',
                    )}
              </p>
              <DialogFooter>
                <Button type="button" className="w-full" onClick={closeReplaceDialog}>
                  {t('Close', '关闭')}
                </Button>
              </DialogFooter>
            </>
          ) : (
            <>
              <DialogHeader>
                <DialogTitle>{t('Replace key', '替换密钥')}</DialogTitle>
                {replaceTarget && (
                  <DialogDescription asChild>
                    <div className="space-y-0.5 text-sm">
                      <p className="font-medium text-foreground">
                        {replaceTarget.provider
                          ? `${replaceTarget.provider.name} · ${formatIncidentKeyTitle(replaceTarget, locale, t)}`
                          : formatIncidentKeyTitle(replaceTarget, locale, t)}
                      </p>
                      <p className="text-xs text-muted-foreground tabular-nums">
                        {[
                          replaceTarget.vendor_created_at
                            ? format('Added {0}', [
                                formatCreatedStamp(replaceTarget.vendor_created_at, locale) ||
                                  formatClockOnly(replaceTarget.vendor_created_at, locale) ||
                                  '',
                              ])
                            : null,
                          formatClockOnly(replaceTarget.last_observed_at, locale)
                            ? format('{0} verification failed', [
                                formatClockOnly(replaceTarget.last_observed_at, locale),
                              ])
                            : t('Latest verification failed', '最近一次验证未通过'),
                          replaceTarget.revalidation?.state === 'checking' ||
                          isScheduledTimeDue(replaceTarget.revalidation?.next_check_at, nowMs)
                            ? t('Re-checking automatically now', '正在自动复查')
                            : formatClockOnly(replaceTarget.revalidation?.next_check_at, locale)
                              ? format('{0} auto re-check', [
                                  formatClockOnly(replaceTarget.revalidation?.next_check_at, locale),
                                ])
                              : null,
                        ]
                          .filter(Boolean)
                          .join(' · ')}
                      </p>
                    </div>
                  </DialogDescription>
                )}
              </DialogHeader>
              <form
                className="space-y-4"
                onSubmit={event => {
                  event.preventDefault();
                  void handleSubmitReplace();
                }}
              >
                <div className="space-y-2">
                  <Label htmlFor="incident-replace-api-key">{t('New API key', '新 API 密钥')}</Label>
                  <Input
                    ref={replaceInputRef}
                    id="incident-replace-api-key"
                    type="password"
                    autoComplete="off"
                    spellCheck={false}
                    value={replaceApiKey}
                    disabled={replaceBusy}
                    placeholder={t('Paste new key', '粘贴新密钥')}
                    onChange={event => {
                      setReplaceApiKey(event.target.value);
                      setReplaceError('');
                      replaceIdemRef.current = null;
                    }}
                  />
                </div>
                {replaceContinuityNote && (
                  <p className="text-xs leading-relaxed text-muted-foreground">
                    {replaceContinuityNote}
                  </p>
                )}
                {replaceError && (
                  <p role="alert" className="text-xs leading-relaxed text-destructive">
                    {replaceError}
                  </p>
                )}
                <DialogFooter className="flex-col gap-2 sm:flex-col">
                  <Button
                    type="submit"
                    className="w-full"
                    disabled={replaceBusy || !replaceApiKey.trim()}
                  >
                    {replaceBusy ? t('Verifying…', '正在验证…') : t('Confirm replacement', '确认替换')}
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    className="w-full"
                    disabled={replaceBusy}
                    onClick={closeReplaceDialog}
                  >
                    {t('Cancel', '取消')}
                  </Button>
                </DialogFooter>
              </form>
            </>
          )}
        </DialogContent>
      </Dialog>

      {/* Z1 .86 (234): Single-level read-only cost reconciliation detail dialog */}
      <Dialog open={Boolean(detailTarget)} onOpenChange={open => { if (!open) setDetailTarget(null); }}>
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!detailTriggerRef.current?.isConnected) return;
            event.preventDefault();
            detailTriggerRef.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {detailTarget
                ? format('{0} costs pending reconciliation', [detailTarget.affected_requests])
                : t('Purchase cost reconciliation', '采购成本核对')}
            </DialogTitle>
            <DialogDescription className="sr-only">
              {t('Details of supplier costs currently under reconciliation.', '待核对采购成本明细。')}
            </DialogDescription>
          </DialogHeader>
          {detailTarget && (
            <dl className="divide-y divide-border text-sm">
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Model', '模型')}</dt>
                <dd className="text-right font-medium text-foreground break-words">
                  {detailTarget.display_name || detailTarget.canonical_model_id}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Actual key used', '实际使用')}</dt>
                <dd className="text-right font-medium text-foreground">
                  {formatReconciliationKey(
                    detailTarget.actual_key_ordinal,
                    detailTarget.actual_credential_hint,
                    detailTarget.actual_created_at,
                    locale,
                    t,
                    format,
                  )}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Quoted from key', '原报价来自')}</dt>
                <dd className="text-right font-medium text-foreground">
                  {formatReconciliationKey(
                    detailTarget.attributed_key_ordinal,
                    detailTarget.attributed_credential_hint,
                    detailTarget.attributed_created_at,
                    locale,
                    t,
                    format,
                  )}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Affected requests', '受影响的请求')}</dt>
                <dd className="text-right font-medium tabular-nums text-foreground">
                  {format('{0} calls', [detailTarget.affected_requests.toLocaleString(readLocale())])}
                </dd>
              </div>
              {detailTarget.customer_charge_currency && (
                <div className="flex items-baseline justify-between gap-4 py-2.5">
                  <dt className="text-muted-foreground">{t('Corresponding customer charges', '对应客户扣款')}</dt>
                  <dd className="text-right font-medium tabular-nums text-foreground">
                    {formatFinancialMoney(
                      detailTarget.total_customer_charge_nanos,
                      detailTarget.customer_charge_currency,
                    )}
                  </dd>
                </div>
              )}
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Purchase cost', '采购成本')}</dt>
                <dd className="text-right font-medium text-foreground">{t('Pending review', '待核对')}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Customer bill', '客户账单')}</dt>
                <dd className="text-right font-medium text-foreground">{t('Unchanged', '保持不变')}</dd>
              </div>
            </dl>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setDetailTarget(null)}>
              {t('Close', '关闭')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}

export default function ConnectionIncidents() {
  const context = useDashboardContext();
  const { t } = useLocale();
  const [query, setQuery] = useSearchParams();
  const status = query.get('status') === 'resolved' ? 'resolved' : 'active';
  const [refresh, setRefresh] = useState(0);
  const identity = `${context.token}:${context.session?.kind}:${context.session?.operator?.id ?? ''}`;
  const connectionReference = query.get('connection');
  if (connectionReference !== null) return <IncidentConnection key={connectionReference} reference={connectionReference} />;
  return (
    <div className="w-full min-w-0 space-y-5">
      <Tabs
        value={status}
        onValueChange={value =>
          setQuery(current => {
            const next = new URLSearchParams(current);
            if (value === 'resolved') next.set('status', value);
            else next.delete('status');
            return next;
          })
        }
      >
        <PageHeader
          title={t('Connection incidents', '连接事故')}
          tabs={
            <TabsList variant="line" aria-label={t('Connection incident sections', '连接事故分区')}>
              <TabsTrigger value="active">{t('Needs attention', '待处理')}</TabsTrigger>
              <TabsTrigger value="resolved">{t('History', '历史记录')}</TabsTrigger>
            </TabsList>
          }
          action={
            <Button variant="outline" onClick={() => setRefresh(value => value + 1)}>
              <IconRefresh size={16} />
              {t('Refresh', '刷新')}
            </Button>
          }
        />
        <p className="text-sm text-muted-foreground">
          {t(
            'Isolated keys are re-checked automatically under existing authorization and resume new requests as soon as verification passes.',
            '异常隔离的密钥会在现有授权下按计划自动复查，验证通过后自动恢复新请求。',
          )}
        </p>
        <TabsContent value="active">
          {status === 'active' ? <IncidentList key={`${identity}:active:${refresh}`} token={context.token} status="active" /> : null}
        </TabsContent>
        <TabsContent value="resolved">
          {status === 'resolved' ? <IncidentList key={`${identity}:resolved:${refresh}`} token={context.token} status="resolved" /> : null}
        </TabsContent>
      </Tabs>
    </div>
  );
}
