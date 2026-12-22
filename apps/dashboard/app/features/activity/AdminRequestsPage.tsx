import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import { IconActivity, IconChevronDown, IconRefresh } from '@tabler/icons-react';
import PageHeader from '@/components/PageHeader';
import { MetricStripSkeleton, TableSkeleton } from '@/components/PageSkeletons';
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
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia } from '@/components/ui/empty';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { fetchQuery, peekQuery } from '@/lib/query-cache';
import { money } from '@/lib/money';
import { readLocale as readUILocale, useLocale as useUILocale } from '@/shell/ui-locale';

type AdminWorkspaceOption = {
  workspace_slug: string;
  workspace_name: string;
  customer_slug: string;
  customer_name: string;
};

type CurrencyAmount = {
  currency: string;
  amount_nanos: string;
};

type AdminRequestsSummary = {
  total_requests: number;
  direct_completed: number;
  auto_failover: number;
  not_executed: number;
  pending_verification: number;
  prompt_tokens: string;
  completion_tokens: string;
  cached_prompt_tokens: string;
  customer_charges: CurrencyAmount[];
  provider_payables: CurrencyAmount[];
};

type AdminRequestRow = {
  reference: string;
  created_at: string;
  customer_name: string;
  customer_slug: string;
  workspace_name: string;
  workspace_slug: string;
  model_alias: string;
  routed_model_alias?: string | null;
  provider_name: string | null;
  provider_slug: string | null;
  credential_short_label: string | null;
  credential_last4: string | null;
  http_status: number | null;
  latency_ms: number | null;
  attempt_count: number;
  outcome: 'direct_completed' | 'auto_failover' | 'not_executed' | 'pending_verification';
  prompt_tokens: number | null;
  completion_tokens: number | null;
  cached_prompt_tokens: number | null;
  reasoning_completion_tokens: number | null;
  cache_write_prompt_tokens: number | null;
  customer_charge_nanos: string;
  customer_charge_currency: string | null;
  provider_cost_nanos: string;
  provider_cost_currency: string | null;
  settlement_certainty: string;
  reconciliation_status: string;
};

type AdminRequestPagePayload = {
  summary: AdminRequestsSummary;
  workspaces: AdminWorkspaceOption[];
  data: AdminRequestRow[];
  next_before: string | null;
};

type AdminAttemptEvidence = {
  reference: string;
  attempt_index: number;
  model_alias: string;
  routed_model_alias?: string | null;
  provider_model: string | null;
  provider_name: string | null;
  provider_slug: string | null;
  credential_short_label: string | null;
  credential_alias: string | null;
  credential_last4: string | null;
  execution: string;
  usage_confidence: string;
  settlement: string;
  http_status: number | null;
  latency_ms: number | null;
  created_at: string;
  completed_at: string | null;
  prompt_tokens: number | null;
  completion_tokens: number | null;
  cached_prompt_tokens: number | null;
  reasoning_completion_tokens: number | null;
  cache_write_prompt_tokens: number | null;
  customer_charge_nanos: string | null;
  customer_charge_currency: string | null;
  provider_cost_nanos: string | null;
  provider_cost_currency: string | null;
  settlement_certainty: string;
  reconciliation_status: string;
  applied_time_band: string | null;
  agreement_timezone: string | null;
};

type AdminRequestEvidence = {
  reference: string;
  customer_name: string;
  customer_slug: string;
  workspace_name: string;
  workspace_slug: string;
  attempt_count: number;
  attempts: AdminAttemptEvidence[];
};

function formatLocalTimestamp(iso: string | null | undefined, locale: string): string {
  if (!iso) return '—';
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) return '—';
  return parsed.toLocaleString(locale, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  });
}

function formatAmounts(items: CurrencyAmount[]): string {
  if (!items.length) return '—';
  return items.map(item => money(item.amount_nanos, item.currency)).join(' · ');
}

export default function AdminRequestsPage({ token }: { token: string }) {
  const { t: uiT, format: uiF } = useUILocale();
  const uiTRef = useRef(uiT);
  uiTRef.current = uiT;
  const locale = readUILocale() === 'zh-CN' ? 'zh-CN' : 'en-US';
  const [params, setParams] = useSearchParams();
  const selectedWorkspace = params.get('workspace') ?? '';
  const selectedOutcome = params.get('outcome') ?? '';
  const activeRef = params.get('ref') ?? '';

  const [payload, setPayload] = useState<AdminRequestPagePayload | null>(null);
  const [rows, setRows] = useState<AdminRequestRow[]>([]);
  const [nextBefore, setNextBefore] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [error, setError] = useState('');
  const [evidence, setEvidence] = useState<AdminRequestEvidence | null>(null);
  const [evidenceLoading, setEvidenceLoading] = useState(false);
  const [evidenceError, setEvidenceError] = useState('');
  const openerRef = useRef<HTMLElement | null>(null);
  const listRequestRef = useRef<AbortController | null>(null);
  const evidenceRequestRef = useRef<AbortController | null>(null);

  const buildQuery = useCallback(
    (before?: string | null) => {
      const q = new URLSearchParams();
      q.set('limit', '50');
      if (selectedWorkspace) q.set('workspace', selectedWorkspace);
      if (selectedOutcome) q.set('outcome', selectedOutcome);
      if (before) q.set('before', before);
      return q.toString();
    },
    [selectedWorkspace, selectedOutcome],
  );

  const loadRequests = useCallback((force = false) => {
    listRequestRef.current?.abort();
    const controller = new AbortController();
    listRequestRef.current = controller;
    const queryPath = `/api/v1/admin/requests?${buildQuery()}`;
    const scope = token || 'public';
    const cached = !force ? peekQuery<AdminRequestPagePayload>(scope, queryPath) : undefined;
    if (cached) {
      setPayload(cached);
      setRows(cached.data ?? []);
      setNextBefore(cached.next_before ?? null);
      setLoading(false);
    } else {
      setLoading(true);
    }
    setError('');
    void fetchQuery<AdminRequestPagePayload>(
      scope,
      queryPath,
      async signal => {
        const res = await fetch(queryPath, {
          headers: { authorization: `Bearer ${token}` },
          signal,
        });
        const body = await res.json().catch(() => null);
        if (!res.ok) {
          throw new Error(
            body?.error?.message
              ? uiTRef.current(String(body.error.message))
              : uiTRef.current('Could not load platform requests. Try again.', '无法读取平台请求记录，请重试。'),
          );
        }
        return body as AdminRequestPagePayload;
      },
      { signal: controller.signal, force, freshMs: 15_000, awaitRevalidate: true },
    )
      .then(data => {
        if (controller.signal.aborted) return;
        setPayload(data);
        setRows(data.data ?? []);
        setNextBefore(data.next_before ?? null);
      })
      .catch(cause => {
        if (!controller.signal.aborted) {
          setError(
            cause instanceof Error
              ? cause.message
              : uiTRef.current('Could not load platform requests. Try again.', '无法读取平台请求记录，请重试。'),
          );
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
  }, [token, buildQuery]);

  useEffect(() => {
    loadRequests(false);
    return () => listRequestRef.current?.abort();
  }, [loadRequests]);

  const loadEvidence = useCallback(() => {
    evidenceRequestRef.current?.abort();
    if (!activeRef) {
      setEvidence(null);
      setEvidenceError('');
      setEvidenceLoading(false);
      return;
    }
    const controller = new AbortController();
    evidenceRequestRef.current = controller;
    setEvidence(null);
    setEvidenceLoading(true);
    setEvidenceError('');
    void fetch(`/api/v1/admin/requests/${encodeURIComponent(activeRef)}`, {
      headers: { authorization: `Bearer ${token}` },
      signal: controller.signal,
    })
      .then(async res => {
        const body = await res.json().catch(() => null);
        if (!res.ok) {
          throw new Error(
            body?.error?.message
              ? uiTRef.current(String(body.error.message))
              : uiTRef.current('Could not load request evidence.', '无法加载该请求的凭证详情。'),
          );
        }
        return (body?.data ?? null) as AdminRequestEvidence | null;
      })
      .then(data => {
        if (!controller.signal.aborted) setEvidence(data);
      })
      .catch(cause => {
        if (!controller.signal.aborted) {
          setEvidence(null);
          setEvidenceError(
            cause instanceof Error
              ? cause.message
              : uiTRef.current('Could not load request evidence.', '无法加载该请求的凭证详情。'),
          );
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setEvidenceLoading(false);
      });
  }, [token, activeRef]);

  useEffect(() => {
    loadEvidence();
    return () => evidenceRequestRef.current?.abort();
  }, [loadEvidence]);

  async function loadOlder() {
    if (!nextBefore || loadingOlder) return;
    setLoadingOlder(true);
    setError('');
    try {
      const res = await fetch(`/api/v1/admin/requests?${buildQuery(nextBefore)}`, {
        headers: { authorization: `Bearer ${token}` },
      });
      const body = (await res.json().catch(() => null)) as AdminRequestPagePayload | null;
      if (!res.ok || !body) {
        throw new Error(uiT('Could not load older requests.', '无法加载更早的请求记录。'));
      }
      setRows(prev => {
        const seen = new Set(prev.map(r => r.reference));
        return [...prev, ...(body.data ?? []).filter(r => !seen.has(r.reference))];
      });
      setNextBefore(body.next_before ?? null);
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : uiT('Could not load older requests.', '无法加载更早的请求记录。'),
      );
    } finally {
      setLoadingOlder(false);
    }
  }

  const updateFilter = useCallback(
    (next: { workspace?: string; outcome?: string; ref?: string }) => {
      setParams(prev => {
        const q = new URLSearchParams(prev);
        if (next.workspace !== undefined) {
          if (next.workspace) q.set('workspace', next.workspace);
          else q.delete('workspace');
        }
        if (next.outcome !== undefined) {
          if (next.outcome) q.set('outcome', next.outcome);
          else q.delete('outcome');
        }
        if (next.ref !== undefined) {
          if (next.ref) q.set('ref', next.ref);
          else q.delete('ref');
        }
        return q;
      });
    },
    [setParams],
  );

  function outcomeBadge(outcome: AdminRequestRow['outcome']): {
    label: string;
    variant: 'default' | 'secondary' | 'outline';
  } {
    switch (outcome) {
      case 'direct_completed':
        return { label: uiT('Direct completed', '直接完成'), variant: 'secondary' };
      case 'auto_failover':
        return { label: uiT('Auto failover', '自动接手'), variant: 'default' };
      case 'not_executed':
        return { label: uiT('Not executed', '未执行'), variant: 'outline' };
      default:
        return { label: uiT('Pending verification', '待核'), variant: 'outline' };
    }
  }

  function executionLabel(execution: string): string {
    switch (execution) {
      case 'confirmed_completed':
        return uiT('Completed', '已完成');
      case 'confirmed_not_executed':
      case 'not_sent':
        return uiT('Not executed', '未执行');
      case 'may_have_executed':
        return uiT('Pending verification', '执行待核');
      default:
        return execution;
    }
  }

  const workspaces = payload?.workspaces ?? [];
  const selectedWorkspaceObj = useMemo(
    () => workspaces.find(w => w.workspace_slug === selectedWorkspace) ?? null,
    [workspaces, selectedWorkspace],
  );
  const summary = payload?.summary ?? null;

  const outcomeOptions: Array<{ value: string; label: string }> = [
    { value: '', label: uiT('All outcomes', '全部结果') },
    { value: 'direct_completed', label: uiT('Direct completed', '直接完成') },
    { value: 'auto_failover', label: uiT('Auto failover', '自动接手') },
    { value: 'not_executed', label: uiT('Not executed', '未执行') },
    { value: 'pending_verification', label: uiT('Pending verification', '待核') },
  ];
  const currentOutcomeLabel =
    outcomeOptions.find(opt => opt.value === selectedOutcome)?.label ?? outcomeOptions[0].label;

  return (
    <section className="min-w-0 space-y-6" aria-label={uiT('Platform requests', '平台请求记录')}>
      <PageHeader
        title={uiT('Requests', '请求')}
        action={
          <div className="flex flex-wrap items-center gap-2">
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button variant="outline" size="sm" disabled={loading} className="min-w-0">
                  <span className="max-w-52 truncate">
                    {selectedWorkspaceObj
                      ? `${selectedWorkspaceObj.customer_name} · ${selectedWorkspaceObj.workspace_name}`
                      : selectedWorkspace
                        ? `/${selectedWorkspace}`
                        : uiT('All workspaces', '所有工作空间')}
                  </span>
                  <IconChevronDown size={16} className="shrink-0" aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent
                align="end"
                collisionPadding={16}
                className="max-h-80 max-w-[calc(100vw-32px)] overflow-y-auto"
              >
                <DropdownMenuRadioGroup
                  value={selectedWorkspace}
                  onValueChange={value => updateFilter({ workspace: value })}
                >
                  <DropdownMenuRadioItem value="">
                    {uiT('All workspaces', '所有工作空间')}
                  </DropdownMenuRadioItem>
                  {workspaces.map(ws => (
                    <DropdownMenuRadioItem key={ws.workspace_slug} value={ws.workspace_slug}>
                      <span className="min-w-0 whitespace-normal break-words">
                        {ws.customer_name} · {ws.workspace_name}
                      </span>
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>

            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button variant="outline" size="sm" disabled={loading}>
                  <span>{currentOutcomeLabel}</span>
                  <IconChevronDown size={16} className="shrink-0" aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuRadioGroup
                  value={selectedOutcome}
                  onValueChange={value => updateFilter({ outcome: value })}
                >
                  {outcomeOptions.map(opt => (
                    <DropdownMenuRadioItem key={opt.value || 'all'} value={opt.value}>
                      {opt.label}
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>

            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={uiT('Refresh requests', '刷新请求')}
              disabled={loading || loadingOlder}
              onClick={() => {
                loadRequests();
                if (activeRef) loadEvidence();
              }}
            >
              <IconRefresh size={16} aria-hidden="true" />
            </Button>
          </div>
        }
      />

      {error && (
        <Alert variant="destructive">
          <AlertDescription>
            <p>{error}</p>
            <div className="mt-2 flex flex-wrap gap-2">
              <Button variant="outline" size="sm" onClick={() => loadRequests()}>
                {uiT('Try again')}
              </Button>
              {(selectedWorkspace || selectedOutcome) && (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => updateFilter({ workspace: '', outcome: '' })}
                >
                  {uiT('Clear filter', '清除筛选')}
                </Button>
              )}
            </div>
          </AlertDescription>
        </Alert>
      )}

      {loading && !payload ? (
        <div className="space-y-4">
          <MetricStripSkeleton count={4} label={uiT('Loading requests…', '正在读取请求记录…')} />
          <TableSkeleton columns={6} rows={5} label="" />
        </div>
      ) : (
        <>
          {summary && (
            <div className="grid grid-cols-2 gap-4 border-b border-border/70 pb-5 sm:grid-cols-4">
              <div className="space-y-1">
                <p className="text-xs text-muted-foreground">{uiT('Total requests', '请求总数')}</p>
                <p className="text-xl font-semibold tabular-nums">
                  {summary.total_requests.toLocaleString(locale)}
                </p>
                <p className="text-xs text-muted-foreground tabular-nums">
                  {uiF('Direct {0} · Failover {1}', [
                    summary.direct_completed.toLocaleString(locale),
                    summary.auto_failover.toLocaleString(locale),
                  ])}
                </p>
              </div>
              <div className="space-y-1">
                <p className="text-xs text-muted-foreground">{uiT('Tokens', 'Token 用量')}</p>
                <p className="text-xl font-semibold tabular-nums">
                  {(BigInt(summary.prompt_tokens || '0') + BigInt(summary.completion_tokens || '0')).toLocaleString(locale)}
                </p>
                <p className="text-xs text-muted-foreground tabular-nums">
                  {BigInt(summary.cached_prompt_tokens || '0') > 0n
                    ? uiF('Includes {0} cached input', [BigInt(summary.cached_prompt_tokens).toLocaleString(locale)])
                    : uiF('{0} in · {1} out', [
                        BigInt(summary.prompt_tokens || '0').toLocaleString(locale),
                        BigInt(summary.completion_tokens || '0').toLocaleString(locale),
                      ])}
                </p>
              </div>
              <div className="space-y-1">
                <p className="text-xs text-muted-foreground">{uiT('Customer charges', '客户扣款')}</p>
                <p className="text-xl font-semibold tabular-nums">
                  {formatAmounts(summary.customer_charges)}
                </p>
              </div>
              <div className="space-y-1">
                <p className="text-xs text-muted-foreground">{uiT('Provider payables', '供应商应付')}</p>
                <p className="text-xl font-semibold tabular-nums">
                  {formatAmounts(summary.provider_payables)}
                </p>
              </div>
            </div>
          )}

          {rows.length === 0 ? (
            <Empty className="min-h-40 py-8">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <IconActivity size={18} aria-hidden="true" />
                </EmptyMedia>
                <EmptyDescription>
                  {selectedWorkspace || selectedOutcome
                    ? uiT('No requests match the current filter.', '当前筛选条件下暂无请求记录。')
                    : uiT('No customer requests have been recorded yet.', '暂无客户请求记录。')}
                </EmptyDescription>
              </EmptyHeader>
            </Empty>
          ) : (
            <div className="min-w-0 space-y-3">
              {/* Stacked summary list on narrow & tablet screens (< lg) so status, usage, billing, and Evidence remain fully visible and clickable */}
              <ul className="divide-y divide-border/70 border-y border-border/70 lg:hidden">
                {rows.map(row => {
                  const badge = outcomeBadge(row.outcome);
                  const customerCharge = row.customer_charge_currency
                    ? money(row.customer_charge_nanos, row.customer_charge_currency)
                    : '—';
                  const providerCost = row.provider_cost_currency
                    ? money(row.provider_cost_nanos, row.provider_cost_currency)
                    : '—';
                  const sourceText = [
                    row.provider_name,
                    row.credential_short_label,
                    row.credential_last4 ? `…${row.credential_last4}` : null,
                  ]
                    .filter(Boolean)
                    .join(' · ');
                  return (
                    <li key={row.reference} className="space-y-2 py-3.5 text-sm">
                      <div className="flex flex-wrap items-start justify-between gap-2">
                        <div className="min-w-0 space-y-0.5">
                          <div className="break-all font-medium text-foreground">{row.model_alias}</div>
                          <p className="text-xs text-muted-foreground">
                            {[
                              row.customer_name || row.customer_slug,
                              row.workspace_name || row.workspace_slug,
                              sourceText || null,
                            ]
                              .filter(Boolean)
                              .join(' · ')}
                          </p>
                        </div>
                        <div className="flex shrink-0 flex-wrap items-center gap-1.5">
                          <Badge variant={badge.variant}>{badge.label}</Badge>
                          {row.attempt_count > 1 && (
                            <span className="text-xs text-muted-foreground tabular-nums">
                              {uiF('{0} attempts', [row.attempt_count])}
                            </span>
                          )}
                        </div>
                      </div>

                      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 text-xs">
                        <div className="min-w-0 space-y-0.5 text-muted-foreground tabular-nums">
                          <div>
                            <span className="font-mono text-foreground">{row.reference}</span>
                            {' · '}
                            <span>{formatLocalTimestamp(row.created_at, locale)}</span>
                          </div>
                          <div>
                            {row.prompt_tokens !== null && row.completion_tokens !== null
                              ? `${row.prompt_tokens.toLocaleString(locale)} / ${row.completion_tokens.toLocaleString(locale)}${
                                  row.cached_prompt_tokens != null && row.cached_prompt_tokens > 0
                                    ? ` (${uiF('{0} cached', [row.cached_prompt_tokens.toLocaleString(locale)])})`
                                    : ''
                                }`
                              : '—'}
                          </div>
                        </div>
                        <div className="flex shrink-0 items-center gap-3">
                          <div className="text-right tabular-nums">
                            <div className="font-medium text-foreground">{customerCharge}</div>
                            <div className="text-muted-foreground">
                              {uiF('Cost {0}', [providerCost])}
                            </div>
                          </div>
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            onClick={event => {
                              openerRef.current = event.currentTarget;
                              updateFilter({ ref: row.reference });
                            }}
                          >
                            {uiT('Evidence', '凭证')}
                          </Button>
                        </div>
                      </div>
                    </li>
                  );
                })}
              </ul>

              {/* Full multi-column table on wide desktop screens (lg+) */}
              <div className="hidden lg:block">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>{uiT('Reference', '凭证号')}</TableHead>
                      <TableHead>{uiT('Time', '时间')}</TableHead>
                      <TableHead>{uiT('Customer & workspace', '客户与工作空间')}</TableHead>
                      <TableHead>{uiT('Model & source', '模型与来源')}</TableHead>
                      <TableHead>{uiT('Status', '结果')}</TableHead>
                      <TableHead className="text-right">{uiT('Tokens', '用量')}</TableHead>
                      <TableHead className="text-right">{uiT('Billing', '扣款 / 应付')}</TableHead>
                      <TableHead className="text-right">{uiT('Action', '操作')}</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {rows.map(row => {
                      const badge = outcomeBadge(row.outcome);
                      const customerCharge = row.customer_charge_currency
                        ? money(row.customer_charge_nanos, row.customer_charge_currency)
                        : '—';
                      const providerCost = row.provider_cost_currency
                        ? money(row.provider_cost_nanos, row.provider_cost_currency)
                        : '—';
                      return (
                        <TableRow
                          key={row.reference}
                          className="cursor-pointer"
                          onClick={event => {
                            if (shouldIgnoreRowNavigation(event)) return;
                            openerRef.current = event.currentTarget.querySelector('button');
                            updateFilter({ ref: row.reference });
                          }}
                        >
                          <TableCell className="font-mono text-xs">{row.reference}</TableCell>
                          <TableCell className="whitespace-nowrap text-xs text-muted-foreground">
                            {formatLocalTimestamp(row.created_at, locale)}
                          </TableCell>
                          <TableCell className="whitespace-normal break-words">
                            <div className="font-medium text-foreground">
                              {row.customer_name || row.customer_slug}
                            </div>
                            <p className="text-xs text-muted-foreground">
                              {row.workspace_name || row.workspace_slug}
                            </p>
                          </TableCell>
                          <TableCell className="whitespace-normal break-words">
                            <div className="font-medium text-foreground">{row.model_alias}</div>
                            {row.provider_name && (
                              <p className="text-xs text-muted-foreground">
                                {[
                                  row.provider_name,
                                  row.credential_short_label,
                                  row.credential_last4 ? `…${row.credential_last4}` : null,
                                ]
                                  .filter(Boolean)
                                  .join(' · ')}
                              </p>
                            )}
                          </TableCell>
                          <TableCell>
                            <div className="flex flex-wrap items-center gap-1.5">
                              <Badge variant={badge.variant}>{badge.label}</Badge>
                              {row.attempt_count > 1 && (
                                <span className="text-xs text-muted-foreground tabular-nums">
                                  {uiF('{0} attempts', [row.attempt_count])}
                                </span>
                              )}
                            </div>
                          </TableCell>
                          <TableCell className="text-right text-xs tabular-nums">
                            {row.prompt_tokens !== null && row.completion_tokens !== null ? (
                              <div className="space-y-0.5">
                                <div>
                                  {row.prompt_tokens.toLocaleString(locale)} /{' '}
                                  {row.completion_tokens.toLocaleString(locale)}
                                </div>
                                {row.cached_prompt_tokens != null && row.cached_prompt_tokens > 0 && (
                                  <div className="text-muted-foreground">
                                    {uiF('{0} cached', [row.cached_prompt_tokens.toLocaleString(locale)])}
                                  </div>
                                )}
                              </div>
                            ) : (
                              '—'
                            )}
                          </TableCell>
                          <TableCell className="text-right text-xs tabular-nums">
                            <div className="font-medium text-foreground">{customerCharge}</div>
                            <div className="text-muted-foreground">
                              {uiF('Cost {0}', [providerCost])}
                            </div>
                          </TableCell>
                          <TableCell className="text-right">
                            <Button
                              type="button"
                              variant="ghost"
                              size="sm"
                              onClick={event => {
                                openerRef.current = event.currentTarget;
                                updateFilter({ ref: row.reference });
                              }}
                            >
                              {uiT('Evidence', '凭证')}
                            </Button>
                          </TableCell>
                        </TableRow>
                      );
                    })}
                  </TableBody>
                </Table>
              </div>

              {nextBefore && (
                <div className="pt-2">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={loadingOlder}
                    onClick={() => void loadOlder()}
                  >
                    {loadingOlder
                      ? uiT('Loading…', '加载中…')
                      : uiT('Load older requests', '加载更早请求')}
                  </Button>
                </div>
              )}
            </div>
          )}
        </>
      )}

      {/* Single-level request billing & routing evidence dialog (ZERO message content, ZERO raw UUIDs) */}
      <Dialog
        open={Boolean(activeRef)}
        onOpenChange={open => {
          if (!open) updateFilter({ ref: '' });
        }}
      >
        <DialogContent
          className="sm:max-w-2xl"
          onCloseAutoFocus={event => {
            if (openerRef.current?.isConnected) {
              event.preventDefault();
              openerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {uiF('Request evidence · {0}', [activeRef])}
            </DialogTitle>
            <DialogDescription>
              {uiT(
                'Routing, token usage, customer billing, and provider payable evidence. Prompt and response bodies are never shown here.',
                '路由尝试、Token 用量、客户扣款与供应商应付凭证。不展示任何提示词或回答正文内容。',
              )}
            </DialogDescription>
          </DialogHeader>

          {evidenceLoading ? (
            <p className="text-sm text-muted-foreground" role="status">
              {uiT('Loading request evidence…', '正在加载凭证详情…')}
            </p>
          ) : evidenceError ? (
            <Alert variant="destructive">
              <AlertDescription className="space-y-2">
                <p>{evidenceError}</p>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => loadEvidence()}
                >
                  {uiT('Try again')}
                </Button>
              </AlertDescription>
            </Alert>
          ) : evidence ? (
            <div className="space-y-4 text-sm">
              <div className="grid grid-cols-2 gap-3 rounded-lg bg-muted/40 p-3.5">
                <div>
                  <p className="text-xs text-muted-foreground">{uiT('Customer', '客户')}</p>
                  <p className="font-medium">
                    <Link
                      to={`/admin/customers/${encodeURIComponent(evidence.customer_slug)}`}
                      className="hover:underline"
                    >
                      {evidence.customer_name || evidence.customer_slug}
                    </Link>
                  </p>
                </div>
                <div>
                  <p className="text-xs text-muted-foreground">{uiT('Workspace', '工作空间')}</p>
                  <p className="font-medium">
                    {evidence.workspace_name} (/{evidence.workspace_slug})
                  </p>
                </div>
              </div>

              <div className="space-y-2">
                <p className="text-xs font-medium text-muted-foreground">
                  {uiF('Execution attempts ({0})', [evidence.attempt_count])}
                </p>
                <ul className="divide-y divide-border/70 rounded-lg border border-border/70">
                  {evidence.attempts.map(att => (
                    <li key={att.reference} className="space-y-2 p-3.5">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex flex-wrap items-center gap-2">
                          <Badge variant="outline" className="font-mono text-xs">
                            #{att.attempt_index} · {att.reference}
                          </Badge>
                          <span className="font-medium">{att.model_alias}</span>
                          <Badge variant={att.execution === 'confirmed_completed' ? 'secondary' : 'outline'}>
                            {executionLabel(att.execution)}
                          </Badge>
                          {att.http_status != null && (
                            <span className="font-mono text-xs text-muted-foreground">
                              HTTP {att.http_status}
                            </span>
                          )}
                        </div>
                        <span className="text-xs text-muted-foreground">
                          {formatLocalTimestamp(att.created_at, locale)}
                        </span>
                      </div>

                      <div className="grid grid-cols-1 gap-2 text-xs text-muted-foreground sm:grid-cols-3">
                        <div>
                          <span>{uiT('Source', '来源')}: </span>
                          <span className="text-foreground">
                            {[
                              att.provider_name || '—',
                              att.credential_short_label,
                              att.credential_alias,
                              att.credential_last4 ? `…${att.credential_last4}` : null,
                            ]
                              .filter(Boolean)
                              .join(' · ')}
                          </span>
                          {att.routed_model_alias && att.routed_model_alias !== att.model_alias && (
                            <div className="mt-0.5 font-mono text-[11px] text-muted-foreground break-all">
                              {uiT('Route branch', '实际分支')}: {att.routed_model_alias}
                            </div>
                          )}
                        </div>
                        <div className="tabular-nums">
                          <span>{uiT('Tokens', '用量')}: </span>
                          <span className="text-foreground">
                            {uiF('{0} in · {1} out', [
                              att.prompt_tokens != null ? att.prompt_tokens.toLocaleString(locale) : '—',
                              att.completion_tokens != null ? att.completion_tokens.toLocaleString(locale) : '—',
                            ])}
                            {att.cached_prompt_tokens != null && att.cached_prompt_tokens > 0
                              ? ` (${uiF('{0} cached', [att.cached_prompt_tokens.toLocaleString(locale)])})`
                              : ''}
                          </span>
                        </div>
                        <div className="tabular-nums">
                          <span>{uiT('Customer / Payable', '客户扣款 / 应付')}: </span>
                          <span className="text-foreground">
                            {att.customer_charge_nanos && att.customer_charge_currency
                              ? money(att.customer_charge_nanos, att.customer_charge_currency)
                              : '—'}{' '}
                            /{' '}
                            {att.provider_cost_nanos && att.provider_cost_currency
                              ? money(att.provider_cost_nanos, att.provider_cost_currency)
                              : '—'}
                          </span>
                        </div>
                      </div>
                    </li>
                  ))}
                </ul>
              </div>
            </div>
          ) : null}

          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => updateFilter({ ref: '' })}>
              {uiT('Close')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
