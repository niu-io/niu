import { useState, useEffect } from 'react';
import type { ProviderPriceSource, ProviderOffer } from '@niu-io/sdk/admin';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Label } from '@/components/ui/label';
import {
  Dialog,
  DialogContent,
  DialogTitle,
  DialogHeader,
  DialogDescription,
  DialogFooter,
} from '@/components/ui/dialog';
import { request } from '@/features/providers/api';
import { useLocale } from '@/shell/ui-locale';
import { cost } from './PriceSource';
import { decimal, fields, meterLabel, type Rates } from './RateDifference';
import type { Row } from './ModelCosts';

type Source = NonNullable<ProviderPriceSource['data']>;
type Change = { offer: ProviderOffer; model: string; rates: Rates; overrides: boolean };
const meters = [
  ['input'],
  ['text_output'],
  ['cache', 'cached_input', 'context_caching'],
  ['cache_write', 'cache_write_tokens'],
  ['reasoning', 'reasoning_tokens'],
];
function preview(rows: Row[], source: Source): Change[] {
  const seen = new Set<string>();
  return rows.flatMap(({ model: m, offer, sharedOwner, referenceOnly }) => {
    const model = m.upstream_model.replace(/^models\//, '');
    const q = Object.hasOwn(source.quotes, model) ? source.quotes[model] : null;
    if (
      !q ||
      q.incomplete ||
      source.failures.includes(model) ||
      !offer ||
      offer.rate_kind === 'media' ||
      sharedOwner ||
      referenceOnly ||
      offer.model_alias !== m.model_alias ||
      offer.currency !== (q.currency ?? 'USD') ||
      offer.context_tiers?.length ||
      seen.has(offer.id)
    )
      return [];
    const sale = m.selling_price;
    if (sale && (sale.context_tiers?.length || sale.currency !== offer.currency)) return [];
    const rule = Object.hasOwn(source.adjustments, model) ? source.adjustments[model] : undefined;
    if (
      rule &&
      ((rule.currency ?? 'USD') !== offer.currency ||
        rule.fixed.some(
          (f) =>
            !q.quote.rates.some(
              (r) =>
                r.tier === f.tier && r.meter === f.meter && r.unit === f.unit && r.condition === f.condition,
            ),
        ))
    )
      return [];
    const rates: Rates = {};
    for (const r of q.quote.rates.filter((r) => r.tier === 'Standard')) {
      const field = fields[meters.findIndex((names) => names.includes(r.meter))];
      if (
        !field ||
        rates[field] != null ||
        r.unit !== '1M tokens' ||
        (r.condition &&
          !(field === 'completion_rate' && /^including thinking tokens$/i.test(r.condition)) &&
          !(field === 'cached_prompt_rate' && r.condition.startsWith('Implicit caching only')))
      )
        return [];
      const [whole, fraction = ''] = cost(r, source, model).split('.');
      const n = BigInt(whole + fraction.padEnd(9, '0'));
      if (n > 1000000000000000n || (sale && (sale[field] == null || n > BigInt(sale[field])))) return [];
      rates[field] = n.toString();
    }
    // Only replace matching schedules. Never drop a cache or reasoning charge.
    if (
      fields.some((k) => (offer[k] == null) !== (rates[k] == null)) ||
      fields.every((k) => (offer[k] ?? null) === (rates[k] ?? null))
    )
      return [];
    seen.add(offer.id);
    return [{ model, offer, rates, overrides: !!rule }];
  });
}

function delta(before: string, after: string) {
  const a = BigInt(before),
    b = BigInt(after);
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
  const { t } = useLocale();
  const [initial] = useState(rows);
  const [changes, setChanges] = useState<Change[]>();
  const [revision, setRevision] = useState<number>();
  const [selected, setSelected] = useState(new Set<string>());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [done, setDone] = useState<string[]>();
  const url = `/api/v1/admin/providers/${encodeURIComponent(providerId)}`;
  useEffect(() => {
    const c = new AbortController();
    void request<ProviderPriceSource>(token, `${url}/prices`, 'GET', undefined, c.signal)
      .then(({ data }) => {
        if (c.signal.aborted) return;
        if (!data || !['partial', 'ready'].includes(data.status)) {
          setChanges([]);
          return;
        }
        setRevision(data.revision);
        setChanges(preview(initial, data));
      })
      .catch(() => {
        if (!c.signal.aborted) setError(true);
      });
    return () => c.abort();
  }, [token, url, initial]);
  async function submit() {
    if (busy || !changes || !selected.size || done) return;
    setBusy(true);
    const saved: string[] = [];
    try {
      const { data } = await request<ProviderPriceSource>(token, `${url}/prices`);
      if (!data || data.revision !== revision || !['partial', 'ready'].includes(data.status))
        throw new Error();
      for (const { offer: o, rates } of changes) {
        if (!selected.has(o.id)) continue;
        await request(token, `${url}/offers`, 'POST', {
          model_alias: o.model_alias,
          currency: o.currency,
          ...rates,
          context_tiers: [],
          purchase_request_fee_nanos: o.purchase_request_fee_nanos ?? '0',
          expected_revision: o.revision,
          activate: o.active,
        });
        saved.push(o.id);
      }
    } catch {
      setError(true);
    } finally {
      setBusy(false);
      setDone(saved);
      refresh();
    }
  }
  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v && !busy) close();
      }}
    >
      <DialogContent className="max-h-[90dvh] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{t('Review cost changes', '批量更新成本')}</DialogTitle>
          <DialogDescription>
            {t(
              'Current filter only. Prices per million tokens include discounts and fixed rates. Confirming replaces selected purchase rates, including manual edits. Selling prices stay unchanged.',
              '仅显示当前筛选范围。每百万 Token 的成本已计入折扣和固定报价。确认后替换所选采购成本，包括手动编辑过的金额。客户售价不变。',
            )}
          </DialogDescription>
        </DialogHeader>
        {!changes && !error && <p>{t('Reading prices…', '正在读取报价…')}</p>}
        {error && (
          <p role="alert">
            {t(
              'Stopped. Refresh and review remaining offers before retrying.',
              '已停止，请刷新后核对剩余报价再重试。',
            )}
          </p>
        )}
        {done && (
          <p role="status">
            {t(
              `Saved ${done.length} of ${selected.size} selected offers.`,
              `已保存 ${done.length} / ${selected.size} 条所选报价。`,
            )}
          </p>
        )}
        {changes && !done && (
          <p className="text-sm text-muted-foreground">
            {revision == null
              ? t('Sync public prices in Provider settings first.', '请先在渠道设置中同步公开报价。')
              : t(
                  `${changes.length} of ${initial.length} rows have compatible changes. Unchanged, incomplete or incompatible prices are skipped.`,
                  `${initial.length} 行中有 ${changes.length} 行可更新。已跳过无变化、不完整或计费方式不匹配的报价。`,
                )}
          </p>
        )}
        {changes && changes.length > 1 && !done && (
          <Label>
            <Checkbox
              disabled={busy}
              checked={selected.size === changes.length}
              onCheckedChange={(v) => setSelected(new Set(v === true ? changes.map((c) => c.offer.id) : []))}
            />
            {t('Select all changes', '选择全部变更')}
          </Label>
        )}
        {changes
          ?.filter((c) => !done || selected.has(c.offer.id))
          .map(({ offer: o, model, rates, overrides }) => (
            <div key={o.id} className="min-w-0 space-y-2 border-t pt-3 text-sm">
              <Label className="break-all">
                <Checkbox
                  disabled={busy || !!done}
                  checked={selected.has(o.id)}
                  onCheckedChange={(v) => {
                    const next = new Set(selected);
                    if (v === true) next.add(o.id);
                    else next.delete(o.id);
                    setSelected(next);
                  }}
                />
                {model} · {o.currency} {overrides && t('Model override', '模型单独报价')}{' '}
                {done && (done.includes(o.id) ? t('Saved', '已保存') : t('Check status', '请核对状态'))}
              </Label>
              {fields.map((k) => {
                const a = o[k],
                  b = rates[k];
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
          ))}
        <DialogFooter>
          <Button variant="outline" disabled={busy} onClick={close}>
            {t('Close', '关闭')}
          </Button>
          {!done && (
            <Button disabled={busy || !selected.size} onClick={() => void submit()}>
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
