import { useEffect, useState } from 'react';
import type {
  ProviderOffer,
  ProviderPriceSource,
  RetailPriceRecord,
  RetailPromotionPage,
} from '@niu-io/sdk/admin';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Label } from '@/components/ui/label';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { ListRowsSkeleton } from '@/components/PageSkeletons';
import { ProviderRequestError, request, writeMayHaveCommitted } from '@/features/providers/api';
import { providerOffers } from '@/features/providers/model-inventory';
import { formatUserFacingError } from '@/lib/user-facing-error';
import { useLocale } from '@/shell/ui-locale';
import { cost, hasRequestFeeRate, hasStaleOverride, isMultimodalQuote } from './PriceSource';
import { decimal, fields, meterLabel, type Rates } from './RateDifference';
import type { Row } from './ModelCosts';

type Source = NonNullable<ProviderPriceSource['data']>;
type Promotion = RetailPromotionPage['data'][number];
type FloorSchedule = Rates & { request_fee_nanos?: string; context_tiers?: Rates[] };
type TextOffer = Extract<ProviderOffer, { rate_kind?: 'text' }>;
export type BatchChange = {
  offer: TextOffer;
  model: string;
  rates: Rates;
  overrides: boolean;
  increased: boolean;
};
export type SkipSummary = {
  staleOverrides: number;
  sellingFloor: number;
  requestFees: number;
  multimodal: number;
  other: number;
};
export type BatchPreview = {
  changes: BatchChange[];
  skipped: SkipSummary;
};
type ItemOutcome =
  | { state: 'saved' }
  | { state: 'unconfirmed'; uncertain: boolean; reason: string }
  | { state: 'not_run' };
type RunReport = {
  kind: 'completed' | 'precheck_failed' | 'stopped';
  message?: string;
  outcomes: Map<string, ItemOutcome>;
};

const MAX_RATE_NANOS = 1_000_000_000_000_000n;
const STANDARD_PRICES_PATH = '/api/v1/admin/pricing/standard-prices';
const meters = [
  ['input'],
  ['text_output'],
  ['cache', 'cached_input', 'context_caching'],
  ['cache_write', 'cache_write_tokens'],
  ['reasoning', 'reasoning_tokens'],
];

function parseNonNegativeNanos(raw: string | number | null | undefined): bigint {
  if (raw == null) return 0n;
  const text = String(raw).trim();
  if (!/^\d+$/.test(text)) return 1n;
  return BigInt(text);
}

function rowRetailAliases(row: Row, offer: ProviderOffer): string[] {
  const aliases = new Set<string>();
  for (const alias of [offer.model_alias, offer.public_model_id, row.callableId]) {
    if (typeof alias === 'string' && alias.trim()) aliases.add(alias.trim());
  }
  return [...aliases];
}

function exceedsTextFloor(
  rates: Rates,
  purchaseRequestFee: bigint,
  offerCurrency: string,
  floor: FloorSchedule,
  floorCurrency: string,
): boolean {
  if (floorCurrency !== offerCurrency) return true;
  if (purchaseRequestFee > parseNonNegativeNanos(floor.request_fee_nanos)) return true;
  const bands: Rates[] = [floor, ...(floor.context_tiers ?? [])];
  for (const band of bands) {
    for (const k of fields) {
      const next = rates[k];
      if (next == null) continue;
      const limit = band[k];
      if (limit == null || BigInt(next) > BigInt(limit)) return true;
    }
  }
  return false;
}

type DraftCandidate = {
  row: Row;
  offer: TextOffer;
  model: string;
  rates: Rates;
  overrides: boolean;
  increased: boolean;
};

function collectDraftCandidates(
  rows: Row[],
  source: Source,
): { candidates: DraftCandidate[]; skipped: SkipSummary } {
  const seen = new Set<string>();
  const candidates: DraftCandidate[] = [];
  const skipped: SkipSummary = {
    staleOverrides: 0,
    sellingFloor: 0,
    requestFees: 0,
    multimodal: 0,
    other: 0,
  };
  for (const row of rows) {
    const { model: m, offer, sharedOwner, referenceOnly } = row;
    const model = m.upstream_model.replace(/^models\//, '');
    const q = Object.hasOwn(source.quotes, model) ? source.quotes[model] : null;
    if (!offer || sharedOwner || referenceOnly || offer.model_alias !== m.model_alias || seen.has(offer.id)) {
      skipped.other += 1;
      continue;
    }
    if (offer.rate_kind === 'media') {
      skipped.multimodal += 1;
      continue;
    }
    if (!q || q.incomplete || source.failures.includes(model)) {
      skipped.other += 1;
      continue;
    }
    if (hasStaleOverride(source, q, model)) {
      skipped.staleOverrides += 1;
      continue;
    }
    if (
      isMultimodalQuote(model, q, offer.model_alias) ||
      (row.callableId ? isMultimodalQuote(row.callableId, q) : false)
    ) {
      skipped.multimodal += 1;
      continue;
    }
    if (
      hasRequestFeeRate(q) ||
      parseNonNegativeNanos(offer.purchase_request_fee_nanos) > 0n ||
      parseNonNegativeNanos(m.pricing_details?.purchase_request_fee_nanos) > 0n
    ) {
      skipped.requestFees += 1;
      continue;
    }
    if (offer.currency !== (q.currency ?? 'USD') || offer.context_tiers?.length) {
      skipped.other += 1;
      continue;
    }
    const rates: Rates = {};
    let compatible = true;
    for (const r of q.quote.rates.filter((item) => item.tier === 'Standard')) {
      const field = fields[meters.findIndex((names) => names.includes(r.meter))];
      if (
        !field ||
        rates[field] != null ||
        r.unit !== '1M tokens' ||
        (r.condition &&
          !(field === 'completion_rate' && /^including thinking tokens$/i.test(r.condition)) &&
          !(field === 'cached_prompt_rate' && r.condition.startsWith('Implicit caching only')))
      ) {
        compatible = false;
        break;
      }
      const [whole, fraction = ''] = cost(r, source, model).split('.');
      const n = BigInt(whole + fraction.padEnd(9, '0'));
      if (n < 0n || n > MAX_RATE_NANOS) {
        compatible = false;
        break;
      }
      rates[field] = n.toString();
    }
    // Only replace matching complete schedules. Never drop or invent cache/reasoning meters.
    if (
      !compatible ||
      rates.prompt_rate == null ||
      rates.completion_rate == null ||
      fields.some((k) => (offer[k] == null) !== (rates[k] == null)) ||
      fields.every((k) => (offer[k] ?? null) === (rates[k] ?? null))
    ) {
      skipped.other += 1;
      continue;
    }
    const rule = Object.hasOwn(source.adjustments ?? {}, model) ? source.adjustments[model] : undefined;
    const increased = fields.some((k) => {
      const before = offer[k];
      const after = rates[k];
      return before != null && after != null && BigInt(after) > BigInt(before);
    });
    seen.add(offer.id);
    candidates.push({ row, offer, model, rates, overrides: !!rule, increased });
  }
  return { candidates, skipped };
}

export function previewBatchChanges(
  rows: Row[],
  source: Source,
  retailByAlias: Map<string, RetailPriceRecord>,
  promotionsByPriceId: Map<string, Promotion[]>,
): BatchPreview {
  const { candidates, skipped } = collectDraftCandidates(rows, source);
  const changes: BatchChange[] = [];
  for (const candidate of candidates) {
    const { row, offer, model, rates, overrides, increased } = candidate;
    const aliases = rowRetailAliases(row, offer);
    let blockedByMultimodal = false;
    let blockedByFloor = false;
    const matchedRecords = aliases
      .map((alias) => retailByAlias.get(alias))
      .filter((record): record is RetailPriceRecord => Boolean(record));
    for (const record of matchedRecords) {
      if (record.schedule.kind !== 'text') {
        blockedByMultimodal = true;
        break;
      }
      if (
        record.schedule.context_tiers?.length ||
        exceedsTextFloor(rates, 0n, offer.currency, record.schedule, record.currency)
      ) {
        blockedByFloor = true;
        break;
      }
      const promotions = promotionsByPriceId.get(record.price_id) ?? [];
      for (const promo of promotions) {
        if (promo.schedule.kind !== 'text') {
          blockedByMultimodal = true;
          break;
        }
        if (exceedsTextFloor(rates, 0n, offer.currency, promo.schedule, record.currency)) {
          blockedByFloor = true;
          break;
        }
      }
      if (blockedByMultimodal || blockedByFloor) break;
    }
    if (!blockedByMultimodal && !blockedByFloor && matchedRecords.length === 0 && row.model.selling_price) {
      const sale = row.model.selling_price;
      if (
        sale.context_tiers?.length ||
        exceedsTextFloor(rates, 0n, offer.currency, sale, sale.currency)
      ) {
        blockedByFloor = true;
      }
    }
    if (blockedByMultimodal) {
      skipped.multimodal += 1;
      continue;
    }
    if (blockedByFloor) {
      skipped.sellingFloor += 1;
      continue;
    }
    changes.push({ offer, model, rates, overrides, increased });
  }
  return { changes, skipped };
}

async function fetchAllStandardPrices(
  token: string,
  signal: AbortSignal,
): Promise<Map<string, RetailPriceRecord>> {
  const map = new Map<string, RetailPriceRecord>();
  const cursors = new Set<string>();
  let after: string | null = null;
  while (!signal.aborted) {
    const query = new URLSearchParams({ limit: '100' });
    if (after) query.set('after', after);
    const path = `${STANDARD_PRICES_PATH}?${query}`;
    const res: { data: RetailPriceRecord[]; next_after?: string | null } = await request(
      token,
      path,
      'GET',
      undefined,
      signal,
    );
    if (!Array.isArray(res?.data)) {
      throw new Error('Selling price list could not be verified.');
    }
    for (const row of res.data) {
      if (typeof row?.model_alias === 'string' && row.model_alias.trim()) {
        map.set(row.model_alias, row);
      }
    }
    const nextCursor: string | null = res.next_after ?? null;
    if (!nextCursor) break;
    if (nextCursor === after || cursors.has(nextCursor)) {
      throw new Error('Selling price pagination did not advance.');
    }
    cursors.add(nextCursor);
    after = nextCursor;
  }
  return map;
}

async function fetchActivePromotions(
  token: string,
  priceId: string,
  signal: AbortSignal,
): Promise<Promotion[]> {
  const active: Promotion[] = [];
  const cursors = new Set<string>();
  let before: string | null = null;
  while (!signal.aborted) {
    const query = new URLSearchParams({ limit: '50' });
    if (before) query.set('before', before);
    const path = `${STANDARD_PRICES_PATH}/${encodeURIComponent(priceId)}/promotions?${query}`;
    const page: RetailPromotionPage = await request(token, path, 'GET', undefined, signal);
    if (
      page?.price_id !== priceId ||
      !Array.isArray(page.data) ||
      !/^\d+$/.test(page.as_of ?? '')
    ) {
      throw new Error('Promotion states could not be verified.');
    }
    const asOf = BigInt(page.as_of);
    for (const promo of page.data) {
      const stillEligible =
        promo.state !== 'ended' ||
        (/^\d+$/.test(promo.eligibility_until ?? '') && BigInt(promo.eligibility_until) > asOf);
      if (stillEligible) active.push(promo);
    }
    const nextBefore: string | null = page.next_before ?? null;
    if (!nextBefore) break;
    if (nextBefore === before || cursors.has(nextBefore)) {
      throw new Error('Promotion pagination did not advance.');
    }
    cursors.add(nextBefore);
    before = nextBefore;
  }
  return active;
}

function delta(before: string, after: string) {
  const a = BigInt(before);
  const b = BigInt(after);
  if (!a) return '—';
  const diff = b - a;
  const pct = Number(((diff < 0n ? -diff : diff) * 10000n + a / 2n) / a) / 100;
  return `${(diff > 0n ? '+' : '−') + pct}%`;
}

export function BatchCosts({
  token,
  providerId,
  rows,
  close,
  refresh,
}: {
  token: string;
  providerId: string;
  rows: Row[];
  close: () => void;
  refresh: () => void;
}) {
  const { t, locale } = useLocale();
  const [initial] = useState(rows);
  const [reloadTick, setReloadTick] = useState(0);
  const [loading, setLoading] = useState(true);
  const [loadFailure, setLoadFailure] = useState<{ error: unknown } | null>(null);
  const [changes, setChanges] = useState<BatchChange[]>();
  const [skipped, setSkipped] = useState<SkipSummary>();
  const [revision, setRevision] = useState<number>();
  const [checkedAt, setCheckedAt] = useState<string | null>(null);
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<RunReport | null>(null);
  const url = `/api/v1/admin/providers/${encodeURIComponent(providerId)}`;

  useEffect(() => {
    const c = new AbortController();
    setLoading(true);
    setLoadFailure(null);
    setReport(null);
    setSelected(new Set());
    async function load() {
      try {
        const [{ data }, latestOffers] = await Promise.all([
          request<ProviderPriceSource>(token, `${url}/prices`, 'GET', undefined, c.signal),
          reloadTick > 0 ? providerOffers(token, providerId, c.signal) : Promise.resolve(null),
        ]);
        if (c.signal.aborted) return;
        if (!data || !['partial', 'ready'].includes(data.status)) {
          setRevision(undefined);
          setCheckedAt(data?.checked ?? null);
          setChanges([]);
          setSkipped(undefined);
          return;
        }
        const effectiveRows = latestOffers
          ? initial.map((row) => ({
              ...row,
              offer: latestOffers.get(row.model.model_alias),
            }))
          : initial;
        const draft = collectDraftCandidates(effectiveRows, data);
        const retailByAlias = await fetchAllStandardPrices(token, c.signal);
        if (c.signal.aborted) return;
        const matchedPriceIds = new Set<string>();
        for (const candidate of draft.candidates) {
          for (const alias of rowRetailAliases(candidate.row, candidate.offer)) {
            const record = retailByAlias.get(alias);
            if (record?.schedule.kind === 'text') matchedPriceIds.add(record.price_id);
          }
        }
        const promotionsByPriceId = new Map<string, Promotion[]>();
        const ids = [...matchedPriceIds];
        for (let i = 0; i < ids.length; i += 4) {
          await Promise.all(
            ids.slice(i, i + 4).map(async (priceId) => {
              const list = await fetchActivePromotions(token, priceId, c.signal);
              promotionsByPriceId.set(priceId, list);
            }),
          );
          if (c.signal.aborted) return;
        }
        const result = previewBatchChanges(effectiveRows, data, retailByAlias, promotionsByPriceId);
        setRevision(data.revision);
        setCheckedAt(data.checked ?? null);
        setChanges(result.changes);
        setSkipped(result.skipped);
      } catch (err) {
        if (!c.signal.aborted) {
          setChanges(undefined);
          setSkipped(undefined);
          setLoadFailure({ error: err });
        }
      } finally {
        if (!c.signal.aborted) setLoading(false);
      }
    }
    void load();
    return () => c.abort();
  }, [token, url, providerId, initial, reloadTick]);

  const loadError = loadFailure
    ? formatUserFacingError(
        loadFailure.error,
        t(
          'Unable to verify reference prices, selling prices, or active promotions. Retry before updating costs.',
          '无法核验公开报价、客户售价或生效中促销，请重试后再更新成本。',
        ),
        locale,
      )
    : '';

  function safeRefresh() {
    if (busy) return;
    refresh();
    setReloadTick((v) => v + 1);
  }

  function explainFailure(err: unknown, uncertain: boolean): string {
    if (
      err instanceof ProviderRequestError &&
      err.message.startsWith('Cost exceeds a selling price')
    ) {
      return t(
        'Rejected: cost exceeds a selling price or active promotion.',
        '已拒绝：成本高于现有售价或生效中的促销价。',
      );
    }
    if (err instanceof ProviderRequestError && err.status === 409) {
      return t(
        'Rejected: offer revision changed before saving.',
        '已拒绝：该报价已被其他操作更新，本次未保存。',
      );
    }
    const base = formatUserFacingError(
      err,
      t('Update could not be confirmed.', '未能确认该条更新结果。'),
      locale,
    );
    return uncertain
      ? `${base} ${t(
          'This update may have saved on the server. Refresh to verify before retrying.',
          '该条修改可能已在服务端保存，请先刷新核对当前成本后再决定是否重试。',
        )}`
      : base;
  }

  async function submit() {
    if (busy || loading || !changes || !selected.size || report) return;
    setBusy(true);
    const orderedSelected = changes.filter((item) => selected.has(item.offer.id));
    const outcomes = new Map<string, ItemOutcome>();
    for (const item of orderedSelected) {
      outcomes.set(item.offer.id, { state: 'not_run' });
    }
    let committedAny = false;
    try {
      const { data } = await request<ProviderPriceSource>(token, `${url}/prices`);
      if (!data || data.revision !== revision || !['partial', 'ready'].includes(data.status)) {
        setReport({
          kind: 'precheck_failed',
          message: t(
            'Price source changed before updates started. No offers were modified. Refresh the preview before continuing.',
            '公开报价源已更新或不可用，本次未执行任何修改。请先刷新预览后再核对提交。',
          ),
          outcomes,
        });
        return;
      }
      for (const { offer: o, rates } of changes) {
        if (!selected.has(o.id)) continue;
        try {
          await request(token, `${url}/offers`, 'POST', {
            model_alias: o.model_alias,
            currency: o.currency,
            ...rates,
            context_tiers: [],
            purchase_request_fee_nanos: o.purchase_request_fee_nanos ?? '0',
            expected_revision: o.revision,
            activate: o.active,
          });
          outcomes.set(o.id, { state: 'saved' });
          committedAny = true;
        } catch (err) {
          const uncertain = writeMayHaveCommitted(err);
          outcomes.set(o.id, {
            state: 'unconfirmed',
            uncertain,
            reason: explainFailure(err, uncertain),
          });
          setReport({
            kind: 'stopped',
            outcomes,
          });
          refresh();
          return;
        }
      }
      setReport({
        kind: 'completed',
        outcomes,
      });
      refresh();
    } catch (err) {
      const uncertain = writeMayHaveCommitted(err);
      setReport({
        kind: 'precheck_failed',
        message: formatUserFacingError(
          err,
          uncertain
            ? t(
                'Could not verify the latest price source before starting. No offers were modified.',
                '开始前无法核验最新报价源，本次未执行任何修改。',
              )
            : t(
                'Price source verification failed. No offers were modified.',
                '报价源核验失败，本次未执行任何修改。',
              ),
          locale,
        ),
        outcomes,
      });
      if (committedAny) refresh();
    } finally {
      setBusy(false);
    }
  }

  const savedCount = report
    ? [...report.outcomes.values()].filter((o) => o.state === 'saved').length
    : 0;
  const unconfirmedCount = report
    ? [...report.outcomes.values()].filter((o) => o.state === 'unconfirmed').length
    : 0;
  const notRunCount = report
    ? [...report.outcomes.values()].filter((o) => o.state === 'not_run').length
    : 0;

  const safetyReasons = skipped
    ? [
        skipped.staleOverrides > 0 &&
          t(
            `${skipped.staleOverrides} stale fixed override`,
            `${skipped.staleOverrides} 条过期固定价覆盖`,
          ),
        skipped.sellingFloor > 0 &&
          t(
            `${skipped.sellingFloor} above selling or promotion floor`,
            `${skipped.sellingFloor} 条高于售价或促销价`,
          ),
        skipped.requestFees > 0 &&
          t(
            `${skipped.requestFees} with per-request fee`,
            `${skipped.requestFees} 条含按次请求费`,
          ),
        skipped.multimodal > 0 &&
          t(`${skipped.multimodal} multimodal/media`, `${skipped.multimodal} 条多模态或媒体计费`),
      ].filter((item): item is string => Boolean(item))
    : [];

  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v && !busy) close();
      }}
    >
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{t('Review cost changes', '批量更新成本')}</DialogTitle>
          <DialogDescription>
            {t(
              'Current filter only. Prices per million tokens include discounts and fixed rates. Confirming replaces selected purchase rates, including manual edits. Selling prices stay unchanged.',
              '仅显示当前筛选范围。每百万 Token 的成本已计入折扣和固定报价。确认后替换所选采购成本，包括手动编辑过的金额。客户售价不变。',
            )}
          </DialogDescription>
        </DialogHeader>
        {loading && (
          <ListRowsSkeleton
            rows={3}
            label={t('Reading prices and selling floors…', '正在核对报价与售价下限…')}
          />
        )}
        {!loading && loadError && (
          <Alert variant="destructive">
            <AlertDescription className="space-y-2">
              <p>{loadError}</p>
              <Button type="button" variant="outline" size="sm" onClick={safeRefresh}>
                {t('Retry', '重试')}
              </Button>
            </AlertDescription>
          </Alert>
        )}
        {!loading && report && (
          <Alert variant={report.kind === 'completed' ? 'default' : 'destructive'}>
            <AlertDescription>
              {report.kind === 'completed'
                ? t(
                    `Completed: ${savedCount} of ${selected.size} selected offers saved.`,
                    `已完成：${savedCount} / ${selected.size} 条所选报价已保存。`,
                  )
                : report.kind === 'precheck_failed'
                  ? report.message
                  : t(
                      `Stopped: ${savedCount} saved, ${unconfirmedCount} unconfirmed, ${notRunCount} not run. Refresh to verify current offers before continuing.`,
                      `已中止：已完成 ${savedCount} 条，未确认 ${unconfirmedCount} 条，未执行 ${notRunCount} 条。请先刷新核对当前报价后再继续。`,
                    )}
            </AlertDescription>
          </Alert>
        )}
        {!loading && !loadError && changes && !report && (
          <div className="space-y-1 text-sm text-muted-foreground">
            <p>
              {revision == null
                ? t(
                    'Sync public prices in Provider settings first.',
                    '请先在供应商设置中同步公开报价。',
                  )
                : t(
                    `${changes.length} of ${initial.length} rows have compatible changes. Unchanged, incomplete or incompatible prices are skipped.`,
                    `${initial.length} 行中有 ${changes.length} 行可更新。已跳过无变化、不完整或计费方式不匹配的报价。`,
                  )}
            </p>
            {checkedAt && (
              <p className="text-xs">
                {t('Reference snapshot synced', '公开报价同步时间')} ·{' '}
                {new Date(checkedAt).toLocaleString()}
              </p>
            )}
            {safetyReasons.length > 0 && (
              <p className="text-xs">
                {t('Protected skips', '安全跳过')} · {safetyReasons.join(t(', ', '、'))}
              </p>
            )}
          </div>
        )}
        {!loading && !loadError && changes && changes.length > 1 && !report && (
          <Label>
            <Checkbox
              disabled={busy}
              checked={selected.size === changes.length}
              onCheckedChange={(v) =>
                setSelected(new Set(v === true ? changes.map((c) => c.offer.id) : []))
              }
            />
            {t('Select all changes', '选择全部变更')}
          </Label>
        )}
        {!loading &&
          !loadError &&
          changes
            ?.filter((c) => !report || report.outcomes.has(c.offer.id))
            .map(({ offer: o, model, rates, overrides, increased }) => {
              const outcome = report?.outcomes.get(o.id);
              return (
                <div key={o.id} className="min-w-0 space-y-2 border-t pt-3 text-sm">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <Label className="min-w-0 break-all">
                      <Checkbox
                        disabled={busy || !!report}
                        checked={selected.has(o.id)}
                        onCheckedChange={(v) => {
                          const next = new Set(selected);
                          if (v === true) next.add(o.id);
                          else next.delete(o.id);
                          setSelected(next);
                        }}
                      />
                      <span>
                        {o.model_alias}
                        {model !== o.model_alias ? ` · ${model}` : ''} · {o.currency}
                      </span>
                    </Label>
                    <div className="flex flex-wrap items-center gap-1.5">
                      {!o.active && (
                        <Badge variant="outline">{t('Paused', '已停用')}</Badge>
                      )}
                      {overrides && (
                        <Badge variant="outline">{t('Model override', '模型单独报价')}</Badge>
                      )}
                      {increased && !outcome && (
                        <Badge variant="outline" className="text-amber-800 dark:text-amber-300">
                          {t('Higher cost', '成本上涨')}
                        </Badge>
                      )}
                      {outcome?.state === 'saved' && (
                        <Badge variant="secondary">{t('Saved', '已完成')}</Badge>
                      )}
                      {outcome?.state === 'unconfirmed' && (
                        <Badge variant="destructive">{t('Unconfirmed', '未确认')}</Badge>
                      )}
                      {outcome?.state === 'not_run' && (
                        <Badge variant="outline">{t('Not run', '未执行')}</Badge>
                      )}
                    </div>
                  </div>
                  {outcome?.state === 'unconfirmed' && (
                    <p role="alert" className="text-xs text-destructive">
                      {outcome.reason}
                    </p>
                  )}
                  {fields.map((k) => {
                    const a = o[k];
                    const b = rates[k];
                    return a != null && b != null && a !== b ? (
                      <div key={k} className="flex flex-wrap justify-between gap-1 tabular-nums">
                        <span>{meterLabel(k, t)}</span>
                        <span>
                          {decimal(a)} → {decimal(b)} ({delta(a, b)})
                        </span>
                      </div>
                    ) : null;
                  })}
                </div>
              );
            })}
        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={close}>
            {t('Close', '关闭')}
          </Button>
          {report && report.kind !== 'completed' && (
            <Button type="button" variant="outline" disabled={busy} onClick={safeRefresh}>
              {report.kind === 'precheck_failed'
                ? t('Refresh preview', '刷新预览')
                : t('Refresh & review remaining', '刷新并核对剩余项')}
            </Button>
          )}
          {!report && !loadError && (
            <Button type="button" disabled={busy || loading || !selected.size} onClick={() => void submit()}>
              {busy
                ? t('Updating…', '更新中…')
                : t(`Confirm updates (${selected.size})`, `确认更新 ${selected.size} 条`)}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
