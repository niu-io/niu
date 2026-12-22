import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { IconCheck, IconAlertTriangle, IconScale } from '@tabler/icons-react';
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
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { ListRowsSkeleton } from '@/components/PageSkeletons';
import { request } from '@/features/providers/api';
import { money } from '@/lib/money';
import { isValidIanaTimeZone } from '@/lib/iana-timezone';
import { formatUserFacingError } from '@/lib/user-facing-error';
import { readLocale, useLocale } from '@/shell/ui-locale';

const I64_MAX = 9_223_372_036_854_775_807n;

export type SupportedDimensionEntry = {
  dimension?: string;
  modality?: string;
  tokens?: number | string;
  amount_nanos?: string | number;
  applied_term_kind?: string | null;
};

export type UnsupportedDimensionEntry = {
  dimension?: string;
  modality?: string;
  tokens?: number | string;
  reason?: string;
  minimum_spend_nanos?: string | number | null;
  cap_tokens?: number | string | null;
  cap_months?: number | null;
};

export type ProviderEarningBreakdown = {
  attempt_id: string;
  provider_id: string;
  model_alias: string;
  currency: string;
  timezone: string;
  applied_time_band: string;
  context_minimum_input_tokens: number | null;
  /** Exact decimal integer strings serialized from PostgreSQL i64 nanos (never IEEE-754 float). */
  reserved_bound_nanos: string | null;
  base_unadjusted_nanos: string | null;
  settled_payable_nanos: string | null;
  settlement_certainty: string;
  supported_dimensions: Array<SupportedDimensionEntry | string>;
  unsupported_dimensions: Array<UnsupportedDimensionEntry | string>;
  reconciliation_status: string;
  reconciled_amount_nanos: string | null;
  variance_nanos: string | null;
  variance_reason: string | null;
  reconciled_at: string | null;
  created_at: string;
};

/** Parse an exact signed decimal integer string (i64 range) without touching Number(). */
export function parseExactInt64String(value: string | null | undefined): bigint | null {
  if (typeof value !== 'string') return null;
  const trimmed = value.trim();
  if (!/^-?[0-9]+$/.test(trimmed)) return null;
  try {
    const parsed = BigInt(trimmed);
    if (parsed < -I64_MAX - 1n || parsed > I64_MAX) return null;
    return parsed;
  } catch {
    return null;
  }
}

/** Parse a user decimal currency string into an exact non-negative i64 nanos decimal string. */
export function parseDecimalCurrencyToExactNanosString(value: string): string {
  const trimmed = value.trim();
  if (!/^\d+(\.\d{1,9})?$/.test(trimmed)) {
    throw new Error('Enter a non-negative amount with at most 9 decimal places.');
  }
  const [whole, frac = ''] = trimmed.split('.');
  const total = BigInt(whole) * 1_000_000_000n + BigInt(frac.padEnd(9, '0'));
  if (total < 0n || total > I64_MAX) {
    throw new Error('Amount is too large. Check the decimal point.');
  }
  return total.toString();
}

/** Format an exact non-negative decimal nanos string into an editable decimal string using pure BigInt arithmetic. */
export function nanosStringToDecimalInput(nanos: string | null | undefined): string {
  const big = parseExactInt64String(nanos);
  if (big === null || big < 0n) return '';
  const whole = big / 1_000_000_000n;
  const frac = (big % 1_000_000_000n).toString().padStart(9, '0').replace(/0+$/, '');
  return frac ? `${whole.toString()}.${frac}` : whole.toString();
}

function humanDimensionName(
  dimension: string | undefined,
  modality: string | undefined,
  t: (en: string, zh?: string) => string,
): string {
  switch (dimension) {
    case 'requests':
      return t('Request fee', '请求费');
    case 'input_tokens':
      return modality === 'IMAGE'
        ? t('Image input', '图像输入')
        : modality === 'VIDEO'
          ? t('Video input', '视频输入')
          : t('Text input', '文本输入');
    case 'cached_input_tokens':
      return modality === 'IMAGE'
        ? t('Cached image input', '缓存图像输入')
        : modality === 'VIDEO'
          ? t('Cached video input', '缓存视频输入')
          : t('Cached input', '缓存读取');
    case 'cache_write_tokens':
      return t('Cache write', '缓存写入');
    case 'output_tokens':
      return t('Output', '输出');
    case 'reasoning_tokens':
      return t('Reasoning output', '推理输出');
    case 'audio_input_tokens':
      return t('Audio input', '音频输入');
    case 'cached_audio_input_tokens':
      return t('Cached audio input', '缓存音频输入');
    case 'image_input_tokens':
      return t('Image input', '图像输入');
    case 'video_input_tokens':
      return t('Video input', '视频输入');
    case 'monthly_minimum':
      return t('Monthly minimum spend', '月度最低消费');
    case 'quarterly_rebate':
      return t('Quarterly rebate', '季度返利');
    case 'surcharge_threshold':
      return t('Cumulative spend threshold', '累计消费门槛');
    case 'tiered_cap':
      return t('Account cumulative cap', '账户累计封顶');
    case 'time_window_holiday_calendar':
      return t('Holiday pricing calendar', '节假日分时日历');
    default:
      if (modality === 'AUDIO') return t('Audio usage', '音频用量');
      if (modality === 'IMAGE') return t('Image usage', '图像用量');
      if (modality === 'VIDEO') return t('Video usage', '视频用量');
      return t('Usage component', '计费分项');
  }
}

function humanUnsupportedReason(reason: string | undefined, t: (en: string, zh?: string) => string): string {
  switch (reason) {
    case 'audio_modality_rate_missing':
    case 'cached_audio_modality_rate_missing':
      return t('audio rate unverified', '缺少音频费率');
    case 'image_modality_rate_missing':
      return t('image rate unverified', '缺少图像费率');
    case 'video_modality_rate_missing':
      return t('video rate unverified', '缺少视频费率');
    case 'unmapped_modality_rate_missing':
      return t('modality rate unverified', '缺少该模态费率');
    case 'period_end_true_up_not_double_counted_per_request':
      return t(
        'Review with the provider statement. No automatic adjustment.',
        '请与供应商账单核对，此项不会自动调账。',
      );
    case 'rebate_not_offset_against_immediate_payable':
      return t('rebate settled separately', '返利另行核销');
    case 'cumulative_threshold_reconciled_at_period_end':
      return t(
        'Review with the provider statement. No automatic adjustment.',
        '请与供应商账单核对，此项不会自动调账。',
      );
    case 'account_cumulative_cap_reconciliation_required':
      return t(
        'Review with the provider statement. No automatic adjustment.',
        '请与供应商账单核对，此项不会自动调账。',
      );
    case 'holiday_calendar_absent_conservative_peak_applied_pending_bill_reconciliation':
      return t('conservative peak bound pending invoice', '暂按高峰上界，待账单核对');
    default:
      return t('pending invoice verification', '待供应商账单核对');
  }
}

function humanTimeBand(band: string, t: (en: string, zh?: string) => string): string {
  switch (band) {
    case 'standard':
      return t('Standard hours', '常规时段');
    case 'peak':
      return t('Peak hours', '高峰时段');
    case 'off_peak':
      return t('Off-peak hours', '低谷时段');
    case 'holiday_calendar_absent_peak_bound':
      return t('Conservative peak bound', '保守高峰上界');
    default:
      return t('Standard schedule', '约定排期');
  }
}

export function formatSupportedDimensions(
  raw: unknown,
  currency: string,
  t: (en: string, zh?: string) => string,
): string[] {
  if (!Array.isArray(raw)) return [];
  const locale = readLocale();
  const labels: string[] = [];
  for (const item of raw) {
    if (typeof item === 'string') {
      labels.push(humanDimensionName(item, undefined, t));
      continue;
    }
    if (!item || typeof item !== 'object') continue;
    const entry = item as SupportedDimensionEntry;
    const name = humanDimensionName(entry.dimension, entry.modality, t);
    const parts: string[] = [];
    if (entry.tokens != null) {
      const tok =
        typeof entry.tokens === 'string'
          ? parseExactInt64String(entry.tokens)
          : BigInt(Math.trunc(entry.tokens));
      if (tok !== null && tok > 0n) {
        parts.push(`${tok.toLocaleString(locale)} tok`);
      }
    }
    const amtStr =
      typeof entry.amount_nanos === 'string'
        ? entry.amount_nanos
        : typeof entry.amount_nanos === 'number' && Number.isSafeInteger(entry.amount_nanos)
          ? String(entry.amount_nanos)
          : null;
    if (amtStr && parseExactInt64String(amtStr) !== null) {
      parts.push(money(amtStr, currency));
    }
    labels.push(parts.length > 0 ? `${name} (${parts.join(' · ')})` : name);
  }
  return labels;
}

export function formatUnsupportedDimensions(raw: unknown, t: (en: string, zh?: string) => string): string[] {
  if (!Array.isArray(raw)) return [];
  const labels: string[] = [];
  for (const item of raw) {
    if (typeof item === 'string') {
      labels.push(humanDimensionName(item, undefined, t));
      continue;
    }
    if (!item || typeof item !== 'object') continue;
    const entry = item as UnsupportedDimensionEntry;
    const name = humanDimensionName(entry.dimension, entry.modality, t);
    const reason = humanUnsupportedReason(entry.reason, t);
    labels.push(`${name} · ${reason}`);
  }
  return labels;
}

function withUniqueLabels(prefix: string, labels: readonly string[]): Array<{ key: string; label: string }> {
  const seen = new Map<string, number>();
  return labels.map((label) => {
    const count = (seen.get(label) ?? 0) + 1;
    seen.set(label, count);
    return { key: count === 1 ? `${prefix}:${label}` : `${prefix}:${label}#${count}`, label };
  });
}

export default function ProviderPayableBreakdowns({
  token,
  providerId,
  refreshSignal,
  onReconciled,
}: {
  token: string;
  providerId: string;
  refreshSignal: number;
  onReconciled: () => void;
}) {
  const { t, format } = useLocale();
  const tRef = useRef(t);
  tRef.current = t;
  const [nextAfter, setNextAfter] = useState<string | null>(null);
  const [onlyPending, setOnlyPending] = useState(false);
  const [rows, setRows] = useState<ProviderEarningBreakdown[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  const [target, setTarget] = useState<ProviderEarningBreakdown | null>(null);
  const [amountInput, setAmountInput] = useState('');
  const [reasonInput, setReasonInput] = useState('');
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState('');
  const [notice, setNotice] = useState('');
  const openerRef = useRef<HTMLButtonElement | null>(null);
  const activeRequestRef = useRef<AbortController | null>(null);
  const lastRefreshSignalRef = useRef(refreshSignal);

  const loadBreakdowns = useCallback(
    async (after?: string) => {
      if (!token || !providerId || !/^[0-9a-f-]{36}$/i.test(providerId)) return;
      activeRequestRef.current?.abort();
      const controller = new AbortController();
      activeRequestRef.current = controller;
    if (after === undefined) {
      setNextAfter(null);
      setLoading(true);
    }
    setError('');
    try {
      const res = await request<{ data: ProviderEarningBreakdown[]; next_after?: string | null }>(
        token,
        `/api/v1/admin/providers/${encodeURIComponent(providerId)}/breakdowns?only_pending=${onlyPending ? 'true' : 'false'}&limit=50${after ? `&after=${encodeURIComponent(after)}` : ''}`,
        'GET',
        undefined,
        controller.signal,
      );
      if (!controller.signal.aborted) {
        if (!Array.isArray(res?.data)) {
          throw new Error('Malformed payable breakdowns response.');
        }
        setRows((current) => {
          if (!after) return res.data;
          const seen = new Set(current.map((item) => item.attempt_id));
          return [...current, ...res.data.filter((item) => !seen.has(item.attempt_id))];
        });
        setNextAfter(res.next_after ?? null);
      }
    } catch {
      if (!controller.signal.aborted) {
        setError(tRef.current('Could not load payable breakdowns.', '无法加载应付分项明细。'));
      }
    } finally {
      if (!controller.signal.aborted) setLoading(false);
    }
    },
    [token, providerId, onlyPending],
  );

  useEffect(() => {
    setRows([]);
    setNextAfter(null);
  }, [token, providerId, onlyPending]);

  useEffect(() => {
    void loadBreakdowns();
    return () => activeRequestRef.current?.abort();
  }, [loadBreakdowns]);

  useEffect(() => {
    if (lastRefreshSignalRef.current === refreshSignal) return;
    lastRefreshSignalRef.current = refreshSignal;
    void loadBreakdowns();
  }, [refreshSignal, loadBreakdowns]);

  async function handleReconcile(event: FormEvent) {
    event.preventDefault();
    if (!target || saving) return;
    const trimmedReason = reasonInput.trim();
    if (!trimmedReason) {
      setSaveError(
        t('Enter a reconciliation reason or invoice reference.', '请填写核对原因或供应商对账单号。'),
      );
      return;
    }
    let exactNanosString: string;
    try {
      exactNanosString = parseDecimalCurrencyToExactNanosString(amountInput);
    } catch (cause) {
      setSaveError(cause instanceof Error ? cause.message : t('Invalid amount.', '金额格式无效。'));
      return;
    }
    setSaving(true);
    setSaveError('');
    try {
      await request(
        token,
        `/api/v1/admin/providers/attempts/${encodeURIComponent(target.attempt_id)}/reconcile`,
        'POST',
        {
          reconciled_amount_nanos: exactNanosString,
          variance_reason: trimmedReason,
        },
      );
      setTarget(null);
      setNotice(
        t(
          'Payable reconciled and synchronized across reports and unpaid totals.',
          '应付金额已核对入账，报表与未付总额已同步。',
        ),
      );
      if (onReconciled) onReconciled();
      else void loadBreakdowns();
    } catch (cause) {
      setSaveError(
        formatUserFacingError(
          cause instanceof Error ? cause.message : '',
          t('Could not record reconciliation.', '无法保存核对结果。'),
        ),
      );
    } finally {
      setSaving(false);
    }
  }

  function statusBadge(row: ProviderEarningBreakdown) {
    if (row.reconciliation_status === 'reconciled') {
      return (
        <Badge variant="secondary" className="font-normal">
          {t('Reconciled', '已核对')}
        </Badge>
      );
    }
    if (row.settlement_certainty !== 'verified' || row.settled_payable_nanos === null) {
      return (
        <Badge variant="destructive" className="font-normal">
          {t('Uncertain — pending confirmation', '待核金额')}
        </Badge>
      );
    }
    if (row.reconciliation_status === 'pending_reconciliation' || row.reconciliation_status === 'disputed') {
      return (
        <Badge variant="outline" className="font-normal">
          {t('Pending reconciliation', '待核对')}
        </Badge>
      );
    }
    return (
      <Badge variant="secondary" className="font-normal">
        {t('Verified', '已核定')}
      </Badge>
    );
  }

  const formatDateTime = (iso: string, tz?: string) => {
    try {
      return new Intl.DateTimeFormat(readLocale(), {
        dateStyle: 'short',
        timeStyle: 'short',
        ...(tz && isValidIanaTimeZone(tz) ? { timeZone: tz } : {}),
      }).format(new Date(iso));
    } catch {
      return iso;
    }
  };

  return (
    <div className="provider-admin-block space-y-3">
      <div className="provider-admin-section-heading flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2>{t('Cost per request', '每次请求的采购费用')}</h2>
          <p className="text-xs text-muted-foreground">
            {t(
              'Check pending amounts against provider invoices.',
              '待核金额请对照供应商账单确认。',
            )}
          </p>
        </div>
        <div className="flex items-center gap-1.5">
          <Button
            type="button"
            size="sm"
            variant="outline"
            aria-pressed={!onlyPending}
            onClick={() => setOnlyPending(false)}
          >
            {t('All items', '全部记录')}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            aria-pressed={onlyPending}
            onClick={() => setOnlyPending(true)}
          >
            {t('Pending reconciliation', '仅待核对')}
          </Button>
        </div>
      </div>

      {notice && (
        <p role="status" className="flex items-center gap-1.5 text-sm text-emerald-700 dark:text-emerald-400">
          <IconCheck size={15} aria-hidden="true" />
          <span>{notice}</span>
        </p>
      )}
      {error && (
        <Alert variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
            <span>{error}</span>
            <Button type="button" variant="outline" size="sm" onClick={() => void loadBreakdowns()}>
              {t('Retry', '重试')}
            </Button>
          </AlertDescription>
        </Alert>
      )}

      {loading ? (
        <ListRowsSkeleton rows={3} label={t('Loading payable breakdowns…', '正在加载应付分项…')} />
      ) : rows.length === 0 ? (
        <Empty className="min-h-24 bg-transparent py-5">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <IconScale size={18} aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle>
              {onlyPending
                ? t('No pending payable reconciliations', '暂无待核对的应付分项')
                : t('No itemized payable breakdowns yet', '暂无采购应付分项记录')}
            </EmptyTitle>
            <EmptyDescription>
              {t(
                'Recorded automatically after requests run.',
                '请求执行后自动记录在此。',
              )}
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <div className="table-wrap">
          <Table className="provider-usage-rows" aria-label={t('Itemized payable breakdowns', '应付分项明细')}>
            <TableHeader>
              <TableRow>
                <TableHead>{t('Model & time', '模型与时间')}</TableHead>
                <TableHead>{t('Status', '状态')}</TableHead>
                <TableHead>{t('Dimensions', '计费维度')}</TableHead>
                <TableHead className="text-right">{t('Reserved bound', '预留上界')}</TableHead>
                <TableHead className="text-right">{t('Effective payable', '生效应付')}</TableHead>
                <TableHead className="text-right">{t('Action', '操作')}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {rows.map((row) => {
                const supported = formatSupportedDimensions(row.supported_dimensions, row.currency, t);
                const unsupported = formatUnsupportedDimensions(row.unsupported_dimensions, t);
                const effectiveStr = row.reconciled_amount_nanos ?? row.settled_payable_nanos;
                const effectiveBig = parseExactInt64String(effectiveStr);
                const reservedBig = parseExactInt64String(row.reserved_bound_nanos);
                const varianceBig = parseExactInt64String(row.variance_nanos);
                return (
                  <TableRow key={row.attempt_id}>
                    <TableCell data-label={t('Model & time', '模型与时间')} className="align-top whitespace-normal">
                      <div className="font-medium">{row.model_alias}</div>
                      <div className="text-xs text-muted-foreground tabular-nums">
                        {formatDateTime(row.created_at, row.timezone)} · {humanTimeBand(row.applied_time_band, t)} (
                        {row.timezone})
                      </div>
                    </TableCell>
                    <TableCell data-label={t('Status','状态')} className="align-top">
                      <div className="space-y-1">
                        {statusBadge(row)}
                        {row.variance_reason && (
                          <p className="max-w-48 text-xs text-muted-foreground break-words">
                            {row.variance_reason}
                          </p>
                        )}
                      </div>
                    </TableCell>
                    <TableCell data-label={t('Dimensions','计费项')} className="align-top whitespace-normal text-xs">
                      {supported.length > 0 && (
                        <ul className="space-y-0.5 text-muted-foreground">
                          {withUniqueLabels(`sup:${row.attempt_id}`, supported).map(({ key, label }) => (
                            <li key={key}>{label}</li>
                          ))}
                        </ul>
                      )}
                      {unsupported.length > 0 && (
                        <ul className="mt-1 space-y-0.5 text-amber-700 dark:text-amber-300">
                          {withUniqueLabels(`unsup:${row.attempt_id}`, unsupported).map(({ key, label }) => (
                            <li key={key} className="flex items-start gap-1">
                              <IconAlertTriangle size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
                              <span>{label}</span>
                            </li>
                          ))}
                        </ul>
                      )}
                    </TableCell>
                    <TableCell data-label={t('Reserved bound','预留上界')} className="text-right align-top tabular-nums">
                      {reservedBig !== null ? money(reservedBig.toString(), row.currency) : '—'}
                    </TableCell>
                    <TableCell data-label={t('Effective payable','生效应付')} className="text-right align-top tabular-nums">
                      {effectiveBig !== null ? (
                        <div>
                          <div className="font-medium">{money(effectiveBig.toString(), row.currency)}</div>
                          {varianceBig !== null && varianceBig !== 0n && (
                            <div className="text-xs text-muted-foreground">
                              {format('Variance: {0}', [
                                `${varianceBig > 0n ? '+' : '-'}${money((varianceBig < 0n ? -varianceBig : varianceBig).toString(), row.currency)}`,
                              ])}
                            </div>
                          )}
                        </div>
                      ) : (
                        <span className="text-xs font-medium text-amber-700 dark:text-amber-300">
                          {t('Pending confirmation', '待核确认')}
                        </span>
                      )}
                    </TableCell>
                    <TableCell data-label={t('Action','操作')} className="text-right align-top">
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={(event) => {
                          openerRef.current = event.currentTarget;
                          setSaveError('');
                          setAmountInput(
                            effectiveStr ?? row.base_unadjusted_nanos
                              ? nanosStringToDecimalInput(effectiveStr ?? row.base_unadjusted_nanos)
                              : '',
                          );
                          setReasonInput(row.variance_reason ?? '');
                          setTarget(row);
                        }}
                      >
                        {row.reconciliation_status === 'reconciled'
                          ? t('Adjust', '更正核对')
                          : t('Reconcile', '核对确认')}
                      </Button>
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        </div>
      )}

      {nextAfter && (
        <Button
          type="button"
          variant="outline"
          disabled={loading}
          onClick={() => void loadBreakdowns(nextAfter)}
        >
          {t('Load more charges', '加载更多明细')}
        </Button>
      )}
      <Dialog
        open={Boolean(target)}
        onOpenChange={(open) => {
          if (!saving && !open) {
            setTarget(null);
            setSaveError('');
          }
        }}
      >
        <DialogContent
          onCloseAutoFocus={(event) => {
            if (openerRef.current?.isConnected) {
              event.preventDefault();
              openerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{t('Reconcile provider payable', '核对确认供应商应付')}</DialogTitle>
            <DialogDescription>
              {target
                ? t(
                    `Confirm the billed payable for ${target.model_alias} (${target.currency}).`,
                    `确认 ${target.model_alias}（${target.currency}）的实际账单应付金额。`,
                  )
                : t(
                    'Confirm the billed payable with an invoice reference.',
                    '核对并确认实际账单应付金额。',
                  )}
            </DialogDescription>
          </DialogHeader>
          <form
            onSubmit={(event) => void handleReconcile(event)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && event.target instanceof HTMLInputElement) event.preventDefault();
            }}
            className="grid gap-4"
          >
            <div className="grid gap-2">
              <Label htmlFor="reconcile-amount">
                {target
                  ? format('Confirmed payable ({0})', [target.currency])
                  : t('Confirmed payable', '确认应付金额')}
              </Label>
              <Input
                id="reconcile-amount"
                inputMode="decimal"
                required
                disabled={saving}
                value={amountInput}
                onChange={(event) => setAmountInput(event.target.value)}
              />
            </div>
            <div className="grid gap-2">
              <Label htmlFor="reconcile-reason">
                {t('Invoice reference & variance reason', '账单凭证与差异说明')}
              </Label>
              <Input
                id="reconcile-reason"
                required
                maxLength={500}
                disabled={saving}
                value={reasonInput}
                placeholder={t(
                  'e.g. Monthly statement INV-2026-12 verified audio tier',
                  '例如：12月对账单 INV-2026-12 核定音频分档价',
                )}
                onChange={(event) => setReasonInput(event.target.value)}
              />
            </div>
            {saveError && (
              <p role="alert" className="text-sm text-destructive">
                {saveError}
              </p>
            )}
            <DialogFooter>
              <Button type="button" variant="outline" disabled={saving} onClick={() => setTarget(null)}>
                {t('Cancel', '取消')}
              </Button>
              <Button type="submit" disabled={saving}>
                {saving ? t('Saving…', '保存中…') : t('Confirm payable', '确认入账')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </div>
  );
}
