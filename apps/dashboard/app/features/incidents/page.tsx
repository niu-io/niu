import { useEffect, useRef, useState } from 'react';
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
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import type { ProviderCostReconciliation } from '@/features/providers/api';
import { formatCreatedStamp, formatKeyIdentity } from '@/features/providers/components/key-display';
import { formatFinancialMoney } from '@/lib/money';
import { useDashboardContext } from '@/shell/dashboard-context';
import { catalogTitle } from '@/lib/providers';
import { readLocale, useLocale, type Locale } from '@/shell/ui-locale';
import { loadIncidents, type EnrichedConnectionIncident } from './api';
import IncidentConnection from './IncidentConnection';

function formatClockOnly(iso: string | null | undefined, locale: Locale): string {
  if (!iso) return '';
  const dt = new Date(iso);
  if (!Number.isFinite(dt.getTime())) return '';
  return new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit', hour12: false }).format(dt);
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
  const detailTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [cursor, setCursor] = useState<string>();
  const [next, setNext] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    setLoading(true); setError(false);
    void loadIncidents(token, status, controller.signal, cursor)
      .then(page => {
        if (controller.signal.aborted) return;
        setRows(previous => cursor ? [...previous, ...page.data] : page.data);
        if (!cursor) {
          setReconciliations(Array.isArray(page.cost_reconciliations) ? page.cost_reconciliations : []);
        }
        setNext(page.next_before);
      })
      .catch(() => { if (!controller.signal.aborted) setError(true); })
      .finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [token, status, cursor, retry]);
  const date = (value: string) => new Intl.DateTimeFormat(readLocale(), { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(value));
  const hasAnyItem = rows.length > 0 || (status === 'active' && reconciliations.length > 0);
  return <section className="space-y-4" aria-label={status === 'active' ? t('Active incidents', '待处理事故') : t('Resolved incidents', '已恢复事故')}>
    {error && <Alert variant="destructive"><AlertDescription className="flex flex-wrap items-center justify-between gap-3"><p>{t('Could not load connection incidents. The current state is unknown.', '无法读取连接事故，当前状态未知。')}</p><Button variant="outline" onClick={() => setRetry(value => value + 1)}>{t('Try again', '重试')}</Button></AlertDescription></Alert>}

    {/* Z1 .86 (233–234): Historical cross-key supplier cost reconciliation items */}
    {status === 'active' && reconciliations.length > 0 && (
      <ul className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border" aria-label={t('Purchase cost reconciliations', '采购成本核对')}>
        {reconciliations.map(item => {
          const chargeText =
            item.customer_charge_currency
              ? formatFinancialMoney(item.total_customer_charge_nanos, item.customer_charge_currency)
              : null;
          return (
            <li
              key={`${item.provider_id}:${item.canonical_model_id}:${item.actual_vendor_id}:${item.attributed_vendor_id}`}
              className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5 text-sm"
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
                {t('View details', '查看明细')}
              </Button>
            </li>
          );
        })}
      </ul>
    )}

    {loading && !hasAnyItem ? <TableSkeleton label={t('Loading incidents…', '正在加载事故…')} rows={4} columns={4} /> : rows.length ? <Table className="block sm:table">
      <TableHeader className="hidden sm:table-header-group"><TableRow><TableHead>{t('Connection and model', '连接与模型')}</TableHead><TableHead>{t('Issue', '问题')}</TableHead><TableHead>{t('Status', '状态')}</TableHead><TableHead>{t('Observed', '观察时间')}</TableHead><TableHead className="text-right">{t('Recorded failures', '记录的失败次数')}</TableHead><TableHead>{t('Notifications', '通知')}</TableHead><TableHead>{t('Action', '操作')}</TableHead></TableRow></TableHeader>
      <TableBody className="block sm:table-row-group">{rows.map(incident => {
        const displayModel = incident.canonical_model_id || incident.model;
        const keyLabel = formatIncidentKeyTitle(incident, locale, t);
        const impact = incident.operation_impact ?? null;
        const siblings = Array.isArray(incident.active_healthy_siblings) ? incident.active_healthy_siblings : [];
        const hasHealthySibling = siblings.length > 0;
        const firstSibLabel = siblings[0] && typeof siblings[0].key_ordinal === 'number'
          ? format('Key {0}', [siblings[0].key_ordinal])
          : t('Another key', '其他密钥');
        const isReplaced = Boolean(incident.credential_replaced || incident.resolution_kind === 'credential_replaced');
        const replacedClock = formatClockOnly(incident.credential_rotated_at, locale);
        const firstCallClock = formatClockOnly(incident.first_recovered_request_at, locale);
        return <TableRow className="block py-3 sm:table-row sm:py-0" key={incident.reference}>
        <TableCell className="block whitespace-normal align-top sm:table-cell">
          <p className="font-medium">
            {typeof incident.key_ordinal === 'number' && incident.key_ordinal > 0 && incident.provider
              ? `${incident.provider.name} · ${keyLabel}`
              : incident.connection_name}
          </p>
          <p className="text-sm text-muted-foreground break-words">{catalogTitle(displayModel)}{catalogTitle(displayModel) !== displayModel && <span className="sr-only"> {displayModel}</span>}</p>
        </TableCell>
        <TableCell className="block whitespace-normal align-top sm:table-cell">
          <p>
            {incident.cause === 'account_restricted'
              ? t('Upstream account restricted', '上游账户受限')
              : incident.cause === 'authentication_rejected'
                ? t('Upstream authentication rejected', '上游认证被拒绝')
                : t('Repeated upstream failures', '上游连续故障')}
          </p>
          <p className="mt-1 text-sm text-muted-foreground">
            {incident.status === 'resolved'
              ? isReplaced
                ? replacedClock && firstCallClock
                  ? format('Replaced {0} · first live call succeeded {1}', [replacedClock, firstCallClock])
                  : replacedClock
                    ? format('Key replaced at {0}', [replacedClock])
                    : t('Key replaced. Service restored.', '已更换新密钥，服务已恢复。')
                : t('A later successful request verified the connection and model mapping at that time.', '后续成功请求验证了当时的连接与模型映射。')
              : hasHealthySibling
                ? format('{0} is currently serving. No interruption for new requests.', [firstSibLabel])
                : incident.cause === 'account_restricted'
                  ? t('Contact the Provider to restore access.', '请联系供应商恢复访问。')
                  : incident.cause === 'authentication_rejected'
                    ? t('Replace or reauthorize the API key.', '请更换 密钥或重新授权。')
                    : t('Check the Provider service and connection. A new authorized request can verify recovery and may incur charges; inspect earlier requests before retrying.', '请检查供应商服务与连接。新的授权请求可验证恢复，但可能产生费用；重试前请检查先前的请求。')}
          </p>
          {impact && impact.total_requests > 0 && (
            <p className="mt-1 text-xs text-muted-foreground tabular-nums">
              {impact.incomplete_requests > 0
                ? format('{0} incomplete (not charged)', [impact.incomplete_requests])
                : t('0 incomplete requests', '0 次未完成')}
              {impact.switched_succeeded > 0
                ? ` · ${format('{0} completed via automatic switch', [impact.switched_succeeded])}`
                : ''}
            </p>
          )}
        </TableCell>
        <TableCell className="block align-top sm:table-cell">
          <Badge variant={incident.status === 'active' ? (hasHealthySibling ? 'secondary' : 'destructive') : 'secondary'}>
            {incident.status === 'active'
              ? hasHealthySibling
                ? t('Service healthy', '服务正常')
                : t('Needs attention', '需要处理')
              : isReplaced
                ? t('Key replaced', '已换钥恢复')
                : t('Recovered', '已恢复')}
          </Badge>
        </TableCell>
        <TableCell className="block whitespace-normal align-top sm:table-cell"><p>{date(incident.recovered_at ?? incident.last_observed_at)}</p><p className="mt-1 text-xs text-muted-foreground">{t('First observed', '首次观察')}{' '}{date(incident.first_observed_at)}</p></TableCell>
        <TableCell className="block text-right tabular-nums align-top sm:table-cell"><span className="sm:hidden">{t('Recorded failures', '记录的失败次数')}: </span>{BigInt(incident.observations).toLocaleString(readLocale())}</TableCell>
        <TableCell className="block whitespace-normal align-top sm:table-cell"><p>{notificationLabel(t, incident.notifications)}</p><p className="mt-1 text-xs text-muted-foreground">{incident.notifications.workspaces === 1 ? t('1 affected workspace', '1 个受影响工作空间') : `${incident.notifications.workspaces} ${t('affected workspaces', '个受影响工作空间')}`}</p></TableCell>
        <TableCell className="block align-top sm:table-cell">
          <div className="flex flex-wrap items-center gap-1.5">
            {impact && impact.total_requests > 0 && (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={event => {
                  detailTriggerRef.current = event.currentTarget;
                  setImpactTarget(incident);
                }}
              >
                {t('View details', '查看明细')}
              </Button>
            )}
            {incident.status === 'active' && !isReplaced && (
              <Button asChild variant="outline" size="sm">
                <Link to={incident.provider ? `/admin/providers/${encodeURIComponent(incident.provider.slug)}` : `/admin/incidents?connection=${encodeURIComponent(incident.reference)}`}>
                  {incident.cause === 'authentication_rejected' ? t('Replace key', '替换密钥') : t('Manage connection', '管理连接')}
                </Link>
              </Button>
            )}
          </div>
        </TableCell>
      </TableRow>;
      })}</TableBody>
    </Table> : !error && !hasAnyItem && <Empty className="min-h-48"><EmptyHeader><EmptyMedia variant="icon"><IconAlertTriangle size={20} aria-hidden="true" /></EmptyMedia><EmptyTitle>{status === 'active' ? t('No active incidents recorded', '暂无待处理事故记录') : t('No recovered incidents recorded', '暂无已恢复事故记录')}</EmptyTitle><EmptyDescription>{t('This view covers recognized account restrictions, authentication refusals and repeated upstream failures. Other failures remain in request logs.', '此处显示已识别的账户限制、认证拒绝及上游连续故障，其他失败请查看请求日志。')}</EmptyDescription></EmptyHeader></Empty>}
    {next && !error && <div className="flex justify-end"><Button variant="outline" disabled={loading} onClick={() => setCursor(next)}>{loading ? t('Loading…', '加载中…') : t('Load more', '加载更多')}</Button></div>}

    {/* AG1 258: Operation-level impact detail dialog */}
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
          <DialogTitle>{t('Request impact summary', '故障期间请求明细')}</DialogTitle>
          <DialogDescription>
            {impactTarget
              ? `${impactTarget.provider?.name ?? impactTarget.connection_name} · ${catalogTitle(impactTarget.canonical_model_id || impactTarget.model)}`
              : ''}
          </DialogDescription>
        </DialogHeader>
        {impactTarget?.operation_impact && (
          <dl className="divide-y divide-border text-sm">
            <div className="flex items-baseline justify-between gap-4 py-2.5">
              <dt className="text-muted-foreground">{t('Total requests', '总提交请求')}</dt>
              <dd className="text-right font-medium tabular-nums text-foreground">
                {impactTarget.operation_impact.total_requests}
              </dd>
            </div>
            <div className="flex items-baseline justify-between gap-4 py-2.5">
              <dt className="text-muted-foreground">{t('Completed directly', '直接完成')}</dt>
              <dd className="text-right font-medium tabular-nums text-foreground">
                {impactTarget.operation_impact.direct_succeeded}
              </dd>
            </div>
            <div className="flex items-baseline justify-between gap-4 py-2.5">
              <dt className="text-muted-foreground">{t('Completed via automatic switch', '自动切换密钥完成')}</dt>
              <dd className="text-right font-medium tabular-nums text-foreground">
                {impactTarget.operation_impact.switched_succeeded}
              </dd>
            </div>
            <div className="flex items-baseline justify-between gap-4 py-2.5">
              <dt className="text-muted-foreground">{t('Incomplete (not charged)', '未完成（未扣款）')}</dt>
              <dd className="text-right font-medium tabular-nums text-foreground">
                {impactTarget.operation_impact.incomplete_requests}
              </dd>
            </div>
            {impactTarget.operation_impact.actual_charges_currency && (
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Actual charges', '实际扣款')}</dt>
                <dd className="text-right font-medium tabular-nums text-foreground">
                  {format('{0} calls', [impactTarget.operation_impact.actual_charges_count])} ·{' '}
                  {formatFinancialMoney(
                    impactTarget.operation_impact.actual_charges_nanos,
                    impactTarget.operation_impact.actual_charges_currency,
                  )}
                </dd>
              </div>
            )}
            <div className="flex items-baseline justify-between gap-4 py-2.5">
              <dt className="text-muted-foreground">{t('Unsettled holds', '未释放预留')}</dt>
              <dd className="text-right font-medium tabular-nums text-foreground">
                {impactTarget.operation_impact.outstanding_hold_nanos === '0'
                  ? t('None', '无')
                  : impactTarget.operation_impact.outstanding_hold_nanos}
              </dd>
            </div>
            {impactTarget.operation_impact.workspace_names.length > 0 && (
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{t('Affected workspaces', '涉及工作空间')}</dt>
                <dd className="text-right font-medium text-foreground break-words">
                  {impactTarget.operation_impact.workspace_names.join(', ')}
                </dd>
              </div>
            )}
          </dl>
        )}
        <DialogFooter>
          <Button type="button" variant="outline" onClick={() => setImpactTarget(null)}>
            {t('Close', '关闭')}
          </Button>
        </DialogFooter>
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
  </section>;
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
  return <div className="w-full min-w-0 space-y-5">
    <Tabs value={status} onValueChange={value => setQuery(current => { const next = new URLSearchParams(current); if (value === 'resolved') next.set('status', value); else next.delete('status'); return next; })}>
      <PageHeader
        title={t('Connection incidents', '连接事故')}
        tabs={
          <TabsList variant="line" aria-label={t('Connection incident sections', '连接事故分区')}>
            <TabsTrigger value="active">{t('Needs attention', '待处理')}</TabsTrigger>
            <TabsTrigger value="resolved">{t('History', '历史记录')}</TabsTrigger>
          </TabsList>
        }
        action={<Button variant="outline" onClick={() => setRefresh(value => value + 1)}><IconRefresh size={16} />{t('Refresh', '刷新')}</Button>}
      />
      <p className="text-sm text-muted-foreground">{t('Incidents and recovery are based on actual Provider requests. Idle connections are not probed.', '仅根据实际请求判断故障和恢复状态，空闲连接不会主动探测。')}</p>
      <TabsContent value="active">{status === 'active' ? <IncidentList key={`${identity}:active:${refresh}`} token={context.token} status="active" /> : null}</TabsContent>
      <TabsContent value="resolved">{status === 'resolved' ? <IncidentList key={`${identity}:resolved:${refresh}`} token={context.token} status="resolved" /> : null}</TabsContent>
    </Tabs>
  </div>;
}
