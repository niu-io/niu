import { BatchCosts } from './BatchCosts';
import { PriceReference } from './PriceSource';
import { fetchAllStandardTextPrices, sellingAlias } from '@/features/retail-pricing/api';
import { Check, ChevronDown, Info, X } from 'lucide-react';
import { Checkbox } from '@/components/ui/checkbox';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import PageHeader from '@/components/PageHeader';
import { ListRowsSkeleton, TableSkeleton } from '@/components/PageSkeletons';
import ConnectionModelHealth from '@/features/providers/components/ConnectionModelHealth';
import { isolationReason, publishedModelId, publishedRoute, providerOffers, awaitingInitialPrice } from '@/features/providers/model-inventory';
import { loadPublicCatalogModels } from '@/features/models/public-catalog';
import { useDashboardContext } from '@/shell/dashboard-context';
import { endpointCurrency, useProbeBudget, type ProbeLimit } from '@/features/providers/use-probe-budget';
import { PricingCurrencyNotice } from './PricingCurrencyNotice';
import { useCallback, useEffect, useState, useRef } from 'react';
import { extractUpstreamStandardPrices, requiresRequestPricing, type AdapterModelPrice } from './upstream-pricing';
import { AddChannelModels, ExtraMeterNotice, PublicQuote, RequestQuote } from './AddChannelModels';
import { ProviderModelEditorDialog, type ModelEditorTarget } from './ProviderModelEditorDialog';
import { Link, useSearchParams, useNavigate, useLocation } from 'react-router';
import { IconCheck, IconCpu, IconDots, IconLoader2, IconPlus, IconRefresh } from '@tabler/icons-react';
import type { ProviderOffer, ProviderPriceEvidence } from '@niu-io/sdk/admin';
import {
  request,
  VendorRequestError,
  type ProviderCatalogModel,
  type ProviderConnection,
  type ProviderModel,
  type ModelWrite,
  type ProviderCredentialOnboardingState,
  type VendorOnboardingJob,
} from '@/features/providers/api';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { useLocale } from '@/shell/ui-locale';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { formatRateMoney as money } from '@/lib/money';
import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import { invalidateForMutation, isQueryFresh, isQueryInvalidated, peekQuery, primeQuery } from '@/lib/query-cache';

import { fields, type Field, type Rates, meterLabel, RateDifference, decimal } from './RateDifference';
type Quote = Pick<AdapterModelPrice, 'rates' | 'unsupported_dimensions'> & Partial<Record<`${Field}_per_1m_nanos`, number | string | null>> & {
  settlement_quote?: { currency: string; rate: string };
  purchase_request_fee_nanos?: number | string;
  public_reference?: Quote;
  openrouter?: Quote;
  agreement_id?: string;
  agreement_reference?: Quote;
  missing_meters?: Field[];
  currency?: string;
  context_tiers?: Rates[];
  activation_held_reason?: string;
  probe_skip_reason?: string;
  probe_bound_nanos?: string;
  source_rules?: { source?: string; snapshot_date?: string; model?: string; nano_ceiling?: boolean; write_ceiling?: boolean };
};
type Candidate = {
  configuredOnly?: boolean;
  unpricedImport?: boolean;
  vendor_id: string;
  vendor_revision: number;
  short_label?: string;
  key_last4?: string;
  model_alias: string;
  upstream_model: string;
  selling_alias?: string;
  sale_unavailable?: boolean;
  selling_price?: Rates & { currency: string; request_fee_nanos?: string; minimum_charge_nanos?: string; context_tiers?: Rates[] };
  probe_status: string;
  pricing_status: string;
  callable_ready: boolean;
  pricing_details: Quote | null;
  health_isolated?: boolean;
  health_issue?: string | null;
  operator_disabled?: boolean;
  vendor_enabled: boolean;
  paused_at?: string;
};
type Agreement = {
  id: string;
  scope_kind: string;
  model_aliases: string[];
  basis_kind: string;
  revision: number;
  vendor_id: string;
  status: string;
  effective_until?: string;
  terms_json: { term_kind: string }[];
};
export type Row = {
  callableId?: string;
  referenceOnly?: ProviderCatalogModel;
  model: Candidate;
  reviewedModelRevision?: number;
  alsoDiscovered?: Row[];
  sharedOwner?: { label: string; upstream: string; published: boolean };
  offer?: ProviderOffer;
  editableRevision?: number;
};
type Props = { token: string; providerId: string; path: string; catalog: string };
const api = '/api/v1/admin/providers';
const exact = (raw: string) => {
  if (!/^\d{1,10}(\.\d{1,9})?$/.test(raw.trim())) return null;
  const [a, b = ''] = raw.trim().split('.');
  const n = BigInt(a) * 1000000000n + BigInt(b.padEnd(9, '0'));
  return n <= 9223372036854775807n ? n.toString() : null;
};
function quotedForReview(row: Row) {
  return (!row.sharedOwner || row.sharedOwner.published) && !row.model.callable_ready && !row.offer && row.model.vendor_enabled && !row.model.operator_disabled &&
    !row.model.health_isolated && schedule(row).length > 0;
}
function schedule({ model, offer }: Row): Rates[] {
  if (offer && offer.rate_kind !== 'media')
    return [Object.fromEntries(fields.map((f) => [f, offer[f] ?? null])), ...(offer.context_tiers ?? [])];
  const q = model.pricing_details;
  if (!q || !['verified_official', 'verified_contract', 'verified_free'].includes(model.pricing_status))
    return [];
  const base: Rates = {};
  for (const field of fields) {
    const n = q[`${field}_per_1m_nanos`];
    if (n != null && /^\d+$/.test(String(n)) && (typeof n === 'string' || Number.isSafeInteger(n)))
      base[field] = String(n);
  }
  return base.prompt_rate && base.completion_rate ? [base, ...(q.context_tiers ?? [])] : [];
}

function quoteFromPreview(list: NonNullable<ProviderCatalogModel['public_text_price']>): Quote {
  const [base, ...tiers] = list.bands;
  return {
    currency: list.currency,
    context_tiers: tiers,
    source_rules: { source: list.source, write_ceiling: list.write_ceiling },
    ...Object.fromEntries(fields.map(k => [`${k}_per_1m_nanos`, base[k] ?? null])),
  };
}

function CostDifference({ costs, model, currency }: { costs: Rates[]; model: Candidate; currency?: string | null }) {
  const reference = model.pricing_details?.openrouter;
  if (!reference || !currency || reference.currency !== currency || !costs.length) return null;
  const other = schedule({ model: { ...model, pricing_status: 'verified_official', pricing_details: reference } });
  return <RateDifference costs={costs} other={other} currency={currency}
    skipWrite={!!reference.source_rules?.write_ceiling || !!model.pricing_details?.source_rules?.write_ceiling} />;
}

function EditCost({
  path,
  row,
  token,
  providerId,
  onClose,
  onSaved,
  endpoint,
}: {
  endpoint?: string;
  path:string;
  row: Row;
  token: string;
  providerId: string;
  onClose: () => void;
  onSaved: (jobId?: string, pausedRevision?: string) => void;
}) {
  const { t } = useLocale();
  const { currency: platform } = usePlatformCurrency();
  const { model: m, offer } = row;
  const current = schedule(row);
  const [listedPrice, setListedPrice] = useState<Quote | null>();
  const published = m.pricing_details?.public_reference ?? listedPrice;
  // Only request a catalogue when the administrator opens a price without
  // a saved basis. A different vendor's reference cannot price this channel.
  const needsBasis = !!offer && !m.pricing_details?.public_reference && !m.pricing_details?.agreement_reference &&
    !m.pricing_details?.agreement_id && m.vendor_enabled && !m.paused_at;
  useEffect(() => {
    if (!needsBasis) return;
    const controller = new AbortController();
    async function loadList() {
      const result = await request<{data: ProviderCatalogModel[]; pricing?: ProviderPriceEvidence}>(
        token, `${api}/connections/${encodeURIComponent(m.vendor_id)}/catalog`, 'GET', undefined, controller.signal);
      const direct = result.data.find(item=>item.id===m.upstream_model)?.public_text_price;
      if (direct?.bands.length && !direct.write_ceiling) return quoteFromPreview(direct);
      const evidence = result.pricing;
      if (evidence?.source !== 'https://openrouter.ai/api/v1/models' || evidence.basis !== 'advertised') return null;
      const price = evidence.prices.find(p=>p.model===m.upstream_model);
      if (!price || (Array.isArray(price.source_rules) && price.source_rules.length) || price.rates.some(r=>!!r.condition)) return null;
      const item = extractUpstreamStandardPrices({data:{source:evidence.source, prices:[price]}}).get(m.upstream_model);
      if (!item) return null;
      return {
        currency:item.currency, source_rules:{source:evidence.source},
        prompt_rate_per_1m_nanos:item.inputPer1MNanos, completion_rate_per_1m_nanos:item.outputPer1MNanos,
        cached_prompt_rate_per_1m_nanos:item.cachedInputPer1MNanos ?? undefined,
        cache_write_prompt_rate_per_1m_nanos:item.cacheWriteInputPer1MNanos ?? undefined,
        reasoning_completion_rate_per_1m_nanos:item.reasoningOutputPer1MNanos ?? undefined,
      };
    }
    void loadList().catch(()=>null).then(value=>{if (!controller.signal.aborted) setListedPrice(value);});
    return ()=>controller.abort();
  },[token,needsBasis,m.vendor_id,m.upstream_model]);
  const agreed =
    m.pricing_details?.agreement_reference ?? (m.pricing_details?.agreement_id ? m.pricing_details : null);
  const baseline = published && published.currency === offer?.currency ? published : agreed;
  const settlement = agreed?.settlement_quote;
  const quoted = schedule({
    model: { ...m, pricing_status: 'verified_official', pricing_details: baseline },
  });
  const comparable =
    !!offer &&
    baseline?.currency === offer.currency &&
    (BigInt(offer.purchase_request_fee_nanos ?? '0') === 0n || baseline.purchase_request_fee_nanos != null) &&
    quoted.length === current.length &&
    current.every(
      (r, i) =>
        r.minimum_input_tokens === quoted[i].minimum_input_tokens &&
        fields.every((k) => (r[k] != null) === (quoted[i][k] != null)),
    );
  const original = comparable ? quoted : current;
  const currentFee = String(offer?.purchase_request_fee_nanos ?? m.pricing_details?.purchase_request_fee_nanos ?? '0');
  const referenceFee = String(comparable && baseline?.purchase_request_fee_nanos != null
    ? baseline.purchase_request_fee_nanos : currentFee);
  const [feeDraft, setFeeDraft] = useState(() => decimal(currentFee));
  const [showRequestFee, setShowRequestFee] = useState(() => currentFee !== '0' || referenceFee !== '0');
  const editing = !!offer;
  const missing = m.pricing_details?.missing_meters ?? [];
  const currency = offer?.currency || platform;
  const [source, setSource] = useState('');
  const [factor, setFactor] = useState('');
  const [confirmed, setConfirmed] = useState(false);
  const quotedCurrency = m.pricing_details?.currency;
  const inputCurrency = editing
    ? currency
    : source || quotedCurrency || endpointCurrency(endpoint) || platform;
  const converting = !editing && !!currency && !!inputCurrency && currency !== inputCurrency;
  const fx = converting ? BigInt(exact(factor) ?? '0') : 1000000000n;
  const fixedSource = !!quotedCurrency && current.length > 0;
  const supported =
    (currency === 'USD' || currency === 'CNY') && (inputCurrency === 'USD' || inputCurrency === 'CNY');
  const newQuote = !editing && fixedSource && !!published && !agreed && !missing.length;
  const [mode, setMode] = useState<'discount' | 'detail'>(comparable || newQuote ? 'discount' : 'detail');
  const [percent, setPercent] = useState(newQuote ? '100' : '');
  const [draft, setDraft] = useState<(Rates & { rowKey: string })[]>(() =>
    editing || fixedSource || missing.length > 0
      ? current.map((r) => ({
          rowKey: r.minimum_input_tokens ?? 'base',
          minimum_input_tokens: r.minimum_input_tokens,
          ...Object.fromEntries(fields.map((k) => [k, r[k] != null ? decimal(r[k]) : null])),
        }))
      : [{ rowKey: 'base', prompt_rate: '', completion_rate: '' }],
  );
  const [exceptions, setExceptions] = useState<Set<string>>(() => new Set());
  function keepException(key: string) {
    setExceptions(keys => new Set(keys).add(key));
    setConfirmed(false);
    setError('');
  }
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [id] = useState(() => crypto.randomUUID());
  const [start] = useState(() => new Date().toISOString());
  const bps = /^\d{1,3}(\.\d{1,2})?$/.test(percent) ? Math.round(Number(percent) * 100) : -1;
  const sourceFee = mode === 'discount' && !exceptions.has('fee')
    ? bps >= 0 && bps <= 10000 ? ((BigInt(referenceFee) * BigInt(bps) + 9999n) / 10000n).toString() : null
    : exact(feeDraft);
  const fee = sourceFee == null ? null : (BigInt(sourceFee) * fx + 999999999n) / 1000000000n;
  const sourceRates = draft.map((r, i) => {
    const result: Rates = {};
    if (i) result.minimum_input_tokens = r.minimum_input_tokens ?? original[i]?.minimum_input_tokens;
    for (const k of fields) {
      const n = original[i]?.[k];
      result[k] =
        mode === 'discount' && !exceptions.has(i + k)
          ? n != null && bps >= 0 && bps <= 10000
            ? ((BigInt(n) * BigInt(bps) + 9999n) / 10000n).toString()
            : null
          : r[k] != null
            ? exact(r[k])
            : null;
    }
    return result;
  });
  // Copy source units before conversion. A later discount changes only untouched meters.
  function changeMode(next: 'discount' | 'detail') {
    if (next === mode) return;
    if (next === 'detail' && bps >= 0 && bps <= 10000) {
      setDraft(draft.map((row, i) => ({
        ...row,
        ...Object.fromEntries(fields.map(k => {
          const value = sourceRates[i][k];
          return [k, exceptions.has(i + k) || value == null ? row[k] : decimal(value)];
        })),
      })));
      if (!exceptions.has('fee') && sourceFee != null) setFeeDraft(decimal(sourceFee));
    }
    setConfirmed(false);
    setError('');
    setMode(next);
  }
  const rates = sourceRates.map((band) => {
    const result = { ...band };
    for (const k of fields) {
      const price = band[k];
      if (price != null) result[k] = ((BigInt(price) * fx + 999999999n) / 1000000000n).toString();
    }
    return result;
  });
  const increased = editing ? fields.filter(field=>rates.some((band,i)=>{
    const before = current[i]?.[field];
    const after = band[field];
    return before != null && after != null && BigInt(after) > BigInt(before);
  })).map(field=>meterLabel(field,t)) : [];
  if (editing && fee != null && fee > BigInt(currentFee)) increased.push(t('Request fee', '请求费'));
  const overflow = rates.some((r) => fields.some((k) => r[k] != null && BigInt(r[k]) > 1000000000000000n));
  const ordered = rates.every(
    (band, i) =>
      !i ||
      (/^[1-9]\d{0,14}$/.test(band.minimum_input_tokens ?? '') &&
        Number(band.minimum_input_tokens) > Number(rates[i - 1].minimum_input_tokens ?? 0)),
  );
  const retailAlias = m.selling_alias ?? m.model_alias;
  const [sale, setSale] = useState(m.selling_price);
  const [checkingSale, setCheckingSale] = useState(!m.selling_price);
  const [saleError, setSaleError] = useState(false);
  const [saleRefresh, setSaleRefresh] = useState(0);
  const returningFromPricing = useRef(false);
  useEffect(() => {
    function refreshOnReturn() {
      if (!returningFromPricing.current) return;
      returningFromPricing.current = false;
      setSaleRefresh(n=>n+1);
    }
    window.addEventListener('focus', refreshOnReturn);
    return () => window.removeEventListener('focus', refreshOnReturn);
  }, []);
  useEffect(() => {
    if (m.selling_price && !saleRefresh) {
      setSale(m.selling_price);
      setCheckingSale(false);
      setSaleError(false);
      return;
    }
    const controller = new AbortController();
    setSale(undefined);
    setCheckingSale(true);
    setSaleError(false);
    fetchAllStandardTextPrices(token, controller.signal).then(prices => {
      if (controller.signal.aborted) return;
      const item = prices.get(retailAlias);
      if (item?.schedule.kind === 'text') setSale({ ...item.schedule, currency: item.currency });
    }).catch(() => {
      if (!controller.signal.aborted) setSaleError(true);
    }).finally(() => {
      if (!controller.signal.aborted) setCheckingSale(false);
    });
    return () => controller.abort();
  }, [token, retailAlias, m.selling_price, saleRefresh]);
  const aboveSale: string[] = [];
  if (sale && sale.currency === currency && ordered && rates.length && (!converting || fx > 0n)) {
    const selling = [sale, ...(sale.context_tiers ?? [])];
    const threshold = (band: Rates) => Number(band.minimum_input_tokens ?? 0);
    const starts = [...new Set([...rates, ...selling].map(threshold))].sort((a,b)=>a-b);
    for (const start of starts) {
      const at = (bands: Rates[]) => bands.reduce((previous, band) => threshold(band) <= start ? band : previous);
      const cost = at(rates);
      const price = at(selling);
      for (const k of fields) {
        if (cost[k] == null || price[k] == null || BigInt(cost[k]) <= BigInt(price[k])) continue;
        const label = meterLabel(k,t);
        aboveSale.push(starts.length === 1 ? label : t(`${label} at ${start} tokens`, `${start} Token 档的${label}`));
      }
    }
  }
  if (sale && sale.currency === currency && fee != null && fee > BigInt(sale.request_fee_nanos ?? '0')) {
    aboveSale.push(t('Request fee','请求费'));
  }
  const valid =
    !checkingSale && !aboveSale.length && (mode !== 'discount' || (bps >= 0 && bps <= 10000)) &&
    ordered && fee != null && fee <= 1000000000000000n &&
    !!currency &&
    !overflow &&
    (editing || supported) &&
    rates.length > 0 &&
    (!converting || (fx > 0n && confirmed)) &&
    rates.every((r, i) => fields.every((k) => draft[i][k] == null || r[k] != null));
  async function save(publishAtCost = false) {
    if (!valid || busy || fee == null || (publishAtCost && row.sharedOwner)) return;
    setBusy(true);
    setError('');
    try {
      const [base, ...tiers] = rates;
      if (editing) {
        const posted = await request<{data:{revision:string}}>(token, `${api}/${providerId}/offers`, 'POST', {
          model_alias: m.model_alias,
          currency,
          ...base,
          purchase_request_fee_nanos: fee.toString(),
          context_tiers: tiers,
          expected_revision: offer.revision,
          activate: offer.active,
        });
        if (!offer.active) {
          onSaved(undefined, posted.data.revision);
          return;
        }
      } else {
        const terms = [
          'input_tokens',
          'output_tokens',
          'cached_input_tokens',
          'cache_write_tokens',
          'reasoning_tokens',
        ].flatMap((dimension, i) => {
          const n = base[fields[i]];
          if (n == null) return [];
          const amount = Number(n);
          if (!Number.isSafeInteger(amount)) throw new Error();
          return [
            {
              term_kind: 'fixed_fee',
              applies_to_dimension: dimension,
              extra_amount_nanos: amount,
              effective_from: start,
              metadata: { currency, rate_unit: 'per_1m_tokens' },
            },
          ];
        });
        const response = await request<{ resumed_verification_jobs?: { job_id: string }[] }>(
          token,
          `${api}/${providerId}/agreements`,
          'POST',
          {
            vendor_id: m.vendor_id,
            vendor_revision: m.vendor_revision,
            scope_kind: 'model',
            model_aliases: [m.model_alias],
            basis_kind: 'custom_net',
            currency,
            timezone: 'UTC',
            effective_from: start,
            status: 'active',
            pricing_wait_status: 'resolved',
            expected_revision: row.editableRevision ?? null,
            verify_model: true,
            publish_at_cost_consent: publishAtCost,
            ...(converting || tiers.length || fee > 0n
              ? {
                  settlement_quote: {
                    purchase_request_fee_nanos: sourceFee,
                    currency: inputCurrency,
                    rate: converting ? factor.trim() : '1',
                    confirmed: !converting || confirmed,
                    bands: sourceRates.map((band, i) => ({
                      ...band,
                      minimum_input_tokens: i ? band.minimum_input_tokens : '0',
                    })),
                  },
                }
              : { terms }),
            idempotency_key: id,
          },
        );
        onSaved(response.resumed_verification_jobs?.[0]?.job_id);
        return;
      }
      onSaved();
    } catch (e) {
      setError(
        e instanceof VendorRequestError
          ? e.message.startsWith('Cost exceeds a selling price')
            ? t('Cost exceeds a selling price or promotion.', '成本高于现有售价或促销价，未保存。')
            : e.message
          : t(
              'Could not confirm the rates. Check the currency and amounts.',
              '未能确认成本，请核对币种和单价。',
            ),
      );
    } finally {
      setBusy(false);
    }
  }
  if (!editing && !fixedSource && /^(?:models\/)?gemini-(?:nano-banana-|.*-image(?:-|$))/.test(m.upstream_model)) {
    return <Dialog open onOpenChange={v=>{if(!v)onClose()}}>
      <DialogContent className="sm:max-w-xl">
        <DialogHeader><DialogTitle>{t('Image cost reference','图片成本参考')}</DialogTitle>
          <DialogDescription>{m.upstream_model} · {t('Text rates alone cannot cover image output.','仅填写文本单价无法覆盖图片输出。')}</DialogDescription></DialogHeader>
        <PriceReference showMissing token={token} providerId={providerId} model={m.upstream_model}/>
        <DialogFooter><Button variant="outline" onClick={onClose}>{t('Close','关闭')}</Button>
          <Button asChild><Link to={`${path}/settings?price=${encodeURIComponent(m.upstream_model.replace(/^models\//,''))}`}>{t('Review price source','核对价格来源')}</Link></Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>;
  }
  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v && !busy) onClose();
      }}
    >
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{editing ? t('Adjust cost', '调整成本') : newQuote ? t('Confirm cost', '确认采购成本') : t('Enter cost', '填写成本')}</DialogTitle>
          <DialogDescription className="break-words">
            {m.upstream_model}
            {editing
              ? ` · ${t('Selling prices stay unchanged.', '客户售价不变。')}`
              : m.short_label ? ` · ${m.short_label}` : ''}
          </DialogDescription>
        </DialogHeader>
        <PriceReference token={token} providerId={providerId} model={m.upstream_model} modelAlias={m.model_alias}
          apply={!editing && !fixedSource && !agreed && !missing.length && !draft.some(r=>fields.some(k=>r[k])) && draft.length===1 && !busy ? (input,output,cache)=>{
            setSource('USD'); setMode('detail'); setConfirmed(false); setFactor('');
            setDraft([{...draft[0],prompt_rate:input,completion_rate:output,cached_prompt_rate:cache}]);
          } : undefined}/>
        {row.referenceOnly && <PublicQuote model={row.referenceOnly} imported />}
        {offer && !offer.active && (
          <p className="text-sm text-muted-foreground">
            {t('Saving keeps this price paused. Review the updated rates before enabling it.', '保存后报价仍停用。请核对新报价，再确认启用。')}
          </p>
        )}
        <ExtraMeterNotice price={published ?? m.pricing_details} />
        {!currency ? (
          <>
            <PricingCurrencyNotice />
            <DialogFooter>
              <Button variant="outline" onClick={onClose}>{t('Back to models','返回模型列表')}</Button>
            </DialogFooter>
          </>
        ) : <>
        {editing && settlement && settlement.currency !== currency && (
          <p className="text-xs text-muted-foreground">
            {t('Original agreed rate', '原约定汇率')} · 1 {settlement.currency} = {settlement.rate} {currency}
          </p>
        )}
        {!editing && currency && (
          <div className="space-y-3">
            <div className="flex flex-wrap items-center gap-2 text-sm">
              <span>{t('Provider quote', '渠道报价币种')}</span>
              {fixedSource ? (
                <strong>{inputCurrency}</strong>
              ) : (
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button
                      size="sm"
                      variant="outline"
                      disabled={busy}
                      aria-label={t('Quote currency', '报价币种')}
                    >
                      {inputCurrency} <ChevronDown />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    {['CNY', 'USD'].map((unit) => (
                      <DropdownMenuItem
                        key={unit}
                        onSelect={() => {
                          if (unit === inputCurrency) return;
                          setSource(unit);
                          setConfirmed(false);
                          setFactor('');
                          setFeeDraft(value => value === '0' ? '0' : '');
                          setDraft(
                            draft.map((band) => ({
                              rowKey: band.rowKey,
                              minimum_input_tokens: band.minimum_input_tokens,
                              ...Object.fromEntries(fields.map((k) => [k, band[k] == null ? null : ''])),
                            })),
                          );
                        }}
                      >
                        {unit}
                        {unit === inputCurrency && <Check className="ml-auto" />}
                      </DropdownMenuItem>
                    ))}
                  </DropdownMenuContent>
                </DropdownMenu>
              )}
              <span className="text-muted-foreground">
                {t('Settlement', '平台结算')} {currency}
              </span>
            </div>
            {!supported && (
              <p role="alert">
                {t('Verification supports CNY and USD only.', '目前仅支持人民币或美元验证。')}
              </p>
            )}
          </div>
        )}
        {editing && !comparable && (
          needsBasis && listedPrice === undefined ? (
            <div className="flex items-center gap-1.5 text-xs text-muted-foreground" role="status">
              <IconLoader2 className="size-3.5 animate-spin" aria-hidden="true" />
              <span>{t('Checking list price for discounts…', '正在查找公开基准价…')}</span>
            </div>
          ) : (
            <p className="text-xs text-muted-foreground" role="status">
              {t('No matching list price; enter agreed rates directly.', '无同口径基准价，请直接填写单价。')}
            </p>
          )
        )}
        {(comparable || newQuote) && (
          <div className="flex gap-2">
            {(['discount', 'detail'] as const).map((k) => (
              <Button
                key={k}
                variant={mode === k ? 'secondary' : 'ghost'}
                size="sm"
                aria-pressed={mode === k}
                disabled={busy}
                onClick={() => {
                  changeMode(k);
                }}
              >
                {k === 'discount' ? t('Discount', '快捷折扣') : t('Edit rates', '逐项改价')}
              </Button>
            ))}
          </div>
        )}
        {mode === 'discount' && (
          <div className="space-y-2">
            <Label htmlFor="cost-discount">
              {newQuote || baseline === published
                ? t('Share of list price paid (%)', '按公开原价支付（%）')
                : t('Share of agreed base rate paid (%)', '按协议基准价支付（%）')}
            </Label>
            <div className="flex gap-2 flex-wrap">
              {['100', '95', '90', '80'].map((v) => (
                <Button
                  key={v}
                  aria-pressed={v === percent}
                  variant={v === percent ? 'secondary' : 'outline'}
                  size="sm"
                  disabled={busy}
                  onClick={() => { setConfirmed(false); setPercent(v); }}
                >
                  {v === '100'
                    ? comparable || newQuote
                      ? t('Base rate', '原价')
                      : t('Keep current cost', '维持现价')
                    : t(`${v}% of base`, `${String(Number(v) / 10)} 折`)}
                </Button>
              ))}
              <Input
                className="w-28"
                id="cost-discount"
                inputMode="decimal"
                value={percent}
                disabled={busy}
                onChange={(e) => { setConfirmed(false); setPercent(e.target.value); }}
                placeholder={t('Other %', '自定比例 %')}
              />
            </div>
          </div>
        )}
        {(comparable || newQuote) && exceptions.size > 0 && (
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
            <span role="status">{t(`${exceptions.size} manual overrides stay fixed when changing discounts.`, `${exceptions.size} 项手动改价，调整折扣时保持不变。`)}</span>
            {mode === 'discount' && (
              <Button size="sm" variant="outline" disabled={busy || bps < 0 || bps > 10000}
                onClick={() => {
                  setExceptions(new Set());
                  setConfirmed(false);
                  setDraft(current.map((row, i) => ({
                    rowKey: draft[i].rowKey,
                    minimum_input_tokens: row.minimum_input_tokens,
                    ...Object.fromEntries(fields.map(k => [k, row[k] == null ? null : decimal(row[k])])),
                  })));
                  setFeeDraft(decimal(currentFee));
                }}>
                {t('Apply discount to all', '全部按折扣计算')}
              </Button>
            )}
          </div>
        )}
        <div className="space-y-3">
          {draft.map((r, i) => (
            <div key={r.rowKey} className="space-y-2 border-y border-border/60 py-3">
              {converting && (
                <p className="text-xs">
                  {mode === 'discount' ? t('Meter · settlement cost · discounted cost', '计费项 · 结算成本 · 折后成本') : t('Meter · settlement cost · quote', '计费项 · 结算成本 · 渠道报价')}
                </p>
              )}
              <div className="text-xs font-medium text-muted-foreground">
                {i && !editing && !fixedSource ? (
                  <div className="flex items-center gap-2 mb-2">
                    <Label htmlFor={`band-${i}`}>{t('Input tokens from', '输入 Token 达到')}</Label>
                    <Input
                      className="w-28"
                      id={`band-${i}`}
                      disabled={busy}
                      inputMode="numeric"
                      value={r.minimum_input_tokens ?? ''}
                      onChange={(e) => {
                        setConfirmed(false);
                        setDraft(
                          draft.map((v, j) => (j === i ? { ...v, minimum_input_tokens: e.target.value } : v)),
                        );
                      }}
                    />
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={busy}
                      onClick={() => {
                        setConfirmed(false);
                        setDraft(draft.filter((_, j) => j !== i));
                      }}
                    >
                      {t('Remove tier', '移除此档')}
                    </Button>
                  </div>
                ) : i ? (
                  t(
                    `From ${original[i].minimum_input_tokens} tokens · `,
                    `输入达到 ${original[i].minimum_input_tokens} Token · `,
                  )
                ) : draft.length > 1 ? (
                  t('Base · ', '基础价 · ')
                ) : (
                  ''
                )}
                {currency && (
                  <>
                    {inputCurrency} / {t('1M tokens', '百万 Token')}
                  </>
                )}
              </div>
              {editing && (
                <div className={mode === 'discount'
                  ? 'grid grid-cols-4 gap-2 text-right text-xs text-muted-foreground'
                  : 'grid grid-cols-3 gap-2 text-right text-xs text-muted-foreground'}>
                  <span className="text-left">{t('Meter','计费项')}</span>
                  {mode === 'discount' && <span>{baseline === published ? t('List','公价') : t('Base','基准价')}</span>}
                  <span>{t('Current','当前成本')}</span>
                  <span>{t('New','新成本')}</span>
                </div>
              )}
              {fields.map(
                (k) =>
                  r[k] != null && (
                    <div
                      key={k}
                      className={editing
                        ? `grid ${mode === 'discount' ? 'grid-cols-4' : 'grid-cols-3'} items-center gap-2 text-right text-sm tabular-nums [overflow-wrap:anywhere]`
                        : 'grid grid-cols-[1fr_auto_minmax(6rem,1fr)] items-center gap-3 text-sm tabular-nums'}
                    >
                      <Label className="flex-wrap" htmlFor={i + k}>{meterLabel(k, t)}
                        {(comparable || newQuote) && exceptions.has(i + k) && <span className="text-xs text-muted-foreground">{t('Manual','手动')}</span>}
                      </Label>
                      {editing && mode === 'discount' && (
                        <span className="text-muted-foreground">{original[i][k] != null ? money(original[i][k],currency || '') : '—'}</span>
                      )}
                      <span className="text-muted-foreground">
                        {editing && current[i]?.[k] != null ? money(current[i][k],currency || '') : converting
                          ? fx > 0n && rates[i][k] != null
                            ? money(rates[i][k], currency)
                            : '—'
                          : original[i]?.[k] != null
                            ? money(original[i][k], currency || '')
                            : ''}
                      </span>
                      {mode === 'detail' ? (
                        <Input
                          id={i + k}
                          disabled={busy || !currency}
                          className="text-right"
                          inputMode="decimal"
                          value={r[k] ?? ''}
                          onChange={(e) => {
                            keepException(i + k);
                            setDraft(draft.map((v, j) => (j === i ? { ...v, [k]: e.target.value } : v)));
                          }}
                        />
                      ) : (
                        <output className="text-right font-medium">
                          {sourceRates[i][k] != null ? money(sourceRates[i][k], inputCurrency || '') : '—'}
                        </output>
                      )}
                    </div>
                  ),
              )}
            </div>
          ))}
        </div>
        {increased.length > 0 && <p role="status" className="text-sm font-medium text-amber-800 dark:text-amber-300">
          {t('Higher than current cost','高于当前成本')} · {increased.join(t(', ', '、'))}
        </p>}
        {(showRequestFee || referenceFee !== '0' || exceptions.has('fee')) && (
          <div className="space-y-2 border-t border-border/60 pt-3">
            <Label htmlFor="cost-request-fee">{t('Fixed charge per completed request', '每次完成请求的固定费用')} · {inputCurrency}</Label>
            {mode === 'detail' && (
              <Input id="cost-request-fee" inputMode="decimal" value={feeDraft} disabled={busy}
                onChange={e => {keepException('fee'); setFeeDraft(e.target.value);}} />
            )}
            <p className="text-xs text-muted-foreground">
              {mode === 'detail' ? t('Added once per request on top of tokens. Enter 0 if none.', '按次加收，无此费用填 0。')
                : exceptions.has('fee') ? t('Manual fee per request','手动设置的请求费') : t('Discounted fee per request', '折后每次请求费用')}
              {fee != null && currency && (converting || mode === 'discount') && ` · ${money(fee.toString(),currency)}`}
            </p>
            {!editing && fee != null && fee >= 2000000n && (
              <p className="text-xs">{t('If the verification limit is insufficient, the price is saved for a separate check with your chosen cap.', '如验证额度不足，将保留报价，稍后可单独调整上限再验证。')}</p>
            )}
          </div>
        )}
        {!editing && mode === 'detail' && (
          <details className="text-sm">
            <summary className="cursor-pointer select-none text-xs text-muted-foreground hover:text-foreground">
              {t('Advanced billing', '高级计费项')}
            </summary>
            <div className="mt-2.5 space-y-2.5 border-t border-border/60 pt-2.5">
              {draft.map((r, i) => (
                <div key={r.rowKey} className="flex flex-wrap items-center gap-1.5">
                  {draft.length > 1 && (
                    <span className="w-full text-xs text-muted-foreground">
                      {i ? t(`Tier ${i + 1}`, `阶梯 ${i + 1}`) : t('Base', '基础价')}
                    </span>
                  )}
                  {fields.slice(2).map((k) => (
                    <Button
                      key={k}
                      variant={r[k] == null ? 'outline' : 'secondary'}
                      aria-pressed={r[k] != null}
                      disabled={busy}
                      size="sm"
                      onClick={() => {
                        keepException(i + k);
                        setDraft(
                          draft.map((v, j) => (j === i ? { ...v, [k]: r[k] == null ? '' : null } : v)),
                        );
                      }}
                    >
                      {r[k] == null ? '+ ' : '− '}
                      {meterLabel(k, t)}
                    </Button>
                  ))}
                </div>
              ))}
              <div className="flex flex-wrap items-center gap-2">
                {!(showRequestFee || referenceFee !== '0' || exceptions.has('fee')) && (
                  <Button type="button" variant="outline" size="sm" disabled={busy} onClick={() => setShowRequestFee(true)}>
                    {t('+ Per-request fee', '+ 按次固定费用')}
                  </Button>
                )}
                {!fixedSource && draft.length < 33 && (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={busy}
                    onClick={() => {
                      setConfirmed(false);
                      setDraft([...draft, { rowKey: crypto.randomUUID(), minimum_input_tokens: '', prompt_rate: '', completion_rate: '' }]);
                    }}
                  >
                    {t('+ Context tier', '+ 长上下文阶梯')}
                  </Button>
                )}
              </div>
            </div>
          </details>
        )}
        {supported && converting && (
          <>
            <div className="flex items-center gap-2 text-sm">
              <Label htmlFor="settlement-rate">
                {t('Agreed rate', '约定汇率')} · 1 {inputCurrency} =
              </Label>
              <Input
                className="w-32"
                id="settlement-rate"
                inputMode="decimal"
                value={factor}
                disabled={busy}
                onChange={(e) => {
                  setFactor(e.target.value);
                  setConfirmed(false);
                }}
              />
              <span>{currency}</span>
            </div>
            <p className="text-xs text-muted-foreground">
              {t(
                'Use only for a fixed settlement agreement. No live exchange rate is applied.',
                '仅适用于双方约定固定汇率的采购。平台不会自动更新汇率。',
              )}
            </p>
            {factor && fx <= 0n && (
              <p role="alert">
                {t(
                  'Enter a positive rate with up to 9 decimal places.',
                  '汇率须大于零，最多 9 位小数。',
                )}
              </p>
            )}
          </>
        )}
        {(!sale || checkingSale || saleError) && (
          <div className="flex items-center gap-1.5 text-xs text-muted-foreground" role="status">
            {checkingSale && <IconLoader2 className="size-3.5 animate-spin" aria-hidden="true" />}
            <span>
              {checkingSale ? t('Checking the standard selling price…', '正在核对标准售价…')
                : saleError ? t('Could not refresh the standard price.', '未能更新标准售价。')
                : t('No confirmed standard selling price to compare.', '未取得可核对的标准售价。')}
            </span>
          </div>
        )}
        {sale && (
          <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-xs text-muted-foreground tabular-nums">
            <span className="font-medium text-foreground/80">{t('Standard price', '标准售价')}</span>
            <span>{fields.flatMap(k => sale[k] == null ? [] : [`${meterLabel(k,t)} ${money(sale[k],sale.currency)}`]).join(' · ')}</span>
            {sale.context_tiers?.map(tier => <span key={tier.minimum_input_tokens}>
              ({t(`≥${tier.minimum_input_tokens}`, `≥${tier.minimum_input_tokens}`)}: {fields.flatMap(k => tier[k] == null ? [] : [`${meterLabel(k,t)} ${money(tier[k],sale.currency)}`]).join(' · ')})
            </span>)}
            {sale.request_fee_nanos != null && sale.request_fee_nanos !== '0' && <span>{t('Req', '次')} {money(sale.request_fee_nanos,sale.currency)}</span>}
          </div>
        )}
        {aboveSale.length > 0 && <p role="alert" className="text-sm text-destructive">
          {t('Cost exceeds the standard selling price. Check these rates before saving.', '采购成本高于标准售价，请调整后再保存。')} {aboveSale.join(t(', ', '、'))}
        </p>}
        {(aboveSale.length > 0 || saleError) && (
          <div className="flex flex-wrap gap-3">
            <Button size="sm" variant="link" className="h-auto p-0" asChild>
              <Link to={`/admin/pricing?model=${encodeURIComponent(retailAlias)}&publish=text`}
                onClick={() => {returningFromPricing.current = true;}} target="_blank" rel="noopener noreferrer">
                {t('Review selling price in new tab', '在新标签页核对售价')}
              </Link>
            </Button>
            <Button size="sm" variant="link" className="h-auto p-0" disabled={checkingSale || busy} onClick={() => setSaleRefresh(n=>n+1)}>
              {t('Refresh selling price','刷新售价')}
            </Button>
          </div>
        )}
        {ordered && (!converting || fx > 0n) && <CostDifference costs={rates} model={m} currency={currency} />}
        {!ordered && (
          <p role="alert">
            {t('Use increasing positive token thresholds.', '请输入逐档递增的正整数 Token 门槛。')}
          </p>
        )}
        {(fee == null && mode === 'detail' || fee != null && fee > 1000000000000000n) && (
          <p role="alert">{t('Enter a fee from 0 to 1,000,000 with up to nine decimal places.', '请求费须在 0 至 1,000,000 之间，最多保留 9 位小数。')}</p>
        )}
        {overflow && <p role="alert">{t('Unit price is too high.', '单价超出允许范围。')}</p>}
        {converting && supported && (
          <Label className="flex items-start gap-2 leading-5">
            <Checkbox
              checked={confirmed}
              disabled={
                busy || fx <= 0n || overflow || !rates.every((r) => r.prompt_rate && r.completion_rate)
              }
              onCheckedChange={(value) => setConfirmed(value === true)}
            />
            {t(
              `I confirm these fixed ${currency} costs for verification and provider payables.`,
              `确认按以上 ${currency} 固定成本验证并计算供应商应付金额。`,
            )}
          </Label>
        )}
        {!editing && currency && supported && (
          <p className="text-xs text-muted-foreground">
            {row.sharedOwner ? t(
              `Verify cap ${currency} 0.002. Shared price on ${row.sharedOwner.label} stays unchanged.`,
              `验证上限 ${currency} 0.002，不改动 ${row.sharedOwner.label} 的共享报价。`,
            ) : t(
              `Verify cap ${currency} 0.002. Publishing fills missing selling prices at cost; existing prices stay unchanged.`,
              `验证上限 ${currency} 0.002。发布时仅按成本补齐缺失售价，已有售价不变。`,
            )}
          </p>
        )}
        {missing.length > 0 && (
          <p role="status" className="text-sm">
            {t('Usage was missing for ', '上游未返回以下用量：')}
            {missing.map((k) => meterLabel(k, t)).join(' / ')}
            {t(
              '. Remove a separate rate only if standard input or output rates apply.',
              '。仅在确认按普通输入或输出计价时，才移除对应单价。',
            )}
          </p>
        )}
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <Button variant="outline" onClick={onClose} disabled={busy}>
            {t('Cancel', '取消')}
          </Button>
          {!editing && !row.sharedOwner && (
            <Button variant="outline" disabled={!valid || busy} onClick={() => void save(true)}>
              {t('Verify and publish at cost', '验证并按成本价发布')}
            </Button>
          )}
          <Button disabled={!valid || busy} onClick={() => void save()}>
            {busy
              ? t('Saving…', '保存中…')
              : editing
                ? offer.active ? t('Save cost', '保存成本') : t('Save and review', '保存并核对')
                : row.sharedOwner ? t('Save cost and verify', '保存成本并验证') : t('Verify only', '仅验证')}
          </Button>
        </DialogFooter>
        </>}
      </DialogContent>
    </Dialog>
  );
}

function readOnboarding(token: string, key: string, signal: AbortSignal) {
  return request<{ data: ProviderCredentialOnboardingState }>(
    token,
    `${api}/connections/${encodeURIComponent(key)}/onboarding`,
    'GET',
    undefined,
    signal,
  );
}

// Configured routes can predate key discovery. Keep their quotes visible
// without turning configuration or a price alone into proof of availability.
async function configuredModels(token: string, providerId: string, signal: AbortSignal) {
  const connections = await request<{ data: ProviderConnection[] }>(
    token,
    `${api}/connections?supplier=${encodeURIComponent(providerId)}`,
    'GET',
    undefined,
    signal,
  );
  const scoped = connections.data.filter(
    (c) =>
      (c.provider ?? c.supplier)?.id === providerId &&
      c.access_scope !== 'personal' &&
      !c.identity?.retired_at,
  );
  const groups = await Promise.all(
    scoped.map(async (c) => {
      const response = await request<{ data: ProviderModel[] }>(
        token,
        `${api}/connections/${encodeURIComponent(c.id)}/models`,
        'GET',
        undefined,
        signal,
      );
      return response.data.filter((m) => m.vendor_id === c.id && !m.owner_funded).map((m) => ({ c, m }));
    }),
  );
  return { keys: scoped, entries: groups.flat() };
}

export default function ModelCosts({ token, providerId, path, catalog }: Props) {
  const { refreshModels } = useDashboardContext();
  const { t } = useLocale();
  const [params, setParams] = useSearchParams();
  const navigate = useNavigate();
  const location = useLocation();
  const comparison = location.state?.comparison;
  const { currency: platform } = usePlatformCurrency();
  const focusKey = params.get('key');
  const scopedKey = params.has('scope') ? focusKey : null;
  const resumedKey = useRef<string | null>(null);
  const snapshotKey = `${api}/${providerId}#model-costs`;
  const initialSnapshot = token ? peekQuery<{ keys: ProviderConnection[]; entries: { c: ProviderConnection; m: ProviderModel }[]; routes: Row[] }>(token, snapshotKey) : undefined;
  const [keys, setKeys] = useState<ProviderConnection[]>(() => initialSnapshot?.keys ?? []);
  const [entries, setEntries] = useState<{ c: ProviderConnection; m: ProviderModel }[]>(() => initialSnapshot?.entries ?? []);
  const [batchCosts,setBatchCosts]=useState(false);
  const [adding, setAdding] = useState(false);
  const [editor, setEditor] = useState<ModelEditorTarget | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const [job, setJob] = useState<{ lookup?: boolean; id: string; key: string; models: string[] } | null>(
    null,
  );
  // Post-action highlight & optional batch filter — never hijacks the page title
  // or replaces the provider directory with a single-model receipt page.
  type Selection = { lookup?: boolean; key: string; models: string[]; failed?: boolean };
  const batch: Selection | undefined = location.state?.providerSelection;
  const restored = batch?.key && Array.isArray(batch.models) && batch.models.length > 1 &&
    batch.models.every(id => typeof id === 'string') && location.state?.providerPath === path
    ? batch : null;
  const [recentAction, setRecentAction] = useState<Selection | null>(null);
  const [batchFilterOnly, setBatchFilterOnly] = useState(false);
  const recent = restored ?? recentAction;
  const filterToBatch = Boolean(recent && recent.models.length > 1 && batchFilterOnly);
  function clearRecent() {
    setRecentAction(null);
    setBatchFilterOnly(false);
    setNotice('');
    if (restored) {
      setParams(scopedKey ? { key: scopedKey, scope: '1' } : {}, { replace: true });
    }
  }
  function keepSelection(key: string, models: string[], lookup: boolean) {
    const label = keys.find(c => c.id === key)?.identity?.short_label;
    const parent = recent?.key === key && models.every(id => recent.models.includes(id)) ? recent : null;
    const providerSelection = parent ?? { key, models, lookup };
    if (providerSelection.models.length < 2) {
      setBatchFilterOnly(false);
      setQuery('', scopedKey !== label);
      return;
    }
    changeQuery('');
    setView('all');
    setExpanded(true);
    lookupReview.current = null;
    setRecentAction(null);
    setBatchFilterOnly(true);
    // An already tracked job owns polling. A reload will resume from this key.
    resumedKey.current = key;
    setParams(label ? { key: label, scope: '1' } : {}, {
      replace: true,
      state: { providerSelection, providerPath: path },
    });
  }
  const lookupReview = useRef<string | null>(null);
  const [rows, setRows] = useState<Row[] | null>(() => initialSnapshot?.routes ?? null);
  const [query, changeQuery] = useState(params.get('q') ?? '');
  function setQuery(value: string, clearScope = false) {
    lookupReview.current = null;
    setBatchFilterOnly(false);
    changeQuery(value);
    if (restored || params.has('q') || params.has('key') || params.has('add') || (clearScope && params.has('scope'))) {
      setParams(scopedKey && !clearScope ? { key: scopedKey, scope: '1' } : {}, { replace: true });
    }
  }
  const [edit, setEdit] = useState<Row | null>(null);
  const changedSource = useRef<{ key: string; alias: string; upstream: string; offerId: string } | null>(null);
  const reviewRevision = useRef<{revision: string; offerId: string; key: string; alias: string} | null>(null);
  const [reviewRow, setReviewRow] = useState<Row | null>(null);
  const resumeOffer = reviewRow?.offer;
  async function enableOffer() {
    if (!resumeOffer || busy) return;
    setBusy(true);
    setError('');
    try {
      await request(token, `${api}/${providerId}/offers/${resumeOffer.id}/authorization`, 'PUT', {
        rate_revision: resumeOffer.revision,
      });
      setReviewRow(null);
      saved(t('Price enabled. Check model availability below.', '报价已启用，请查看模型可用状态。'));
    } catch {
      setError(
        t(
          'Could not enable this price. Check the key and current rates.',
          '未能启用报价，请核对密钥和当前价格。',
        ),
      );
    } finally {
      setBusy(false);
    }
  }
  const [health, setHealth] = useState<Row | null>(null);
  const [verify, setVerify] = useState<Candidate | null>(null);
  const [preview, setPreview] = useState<{ target: Candidate; failed?: boolean; model?: ProviderCatalogModel }>();
  const endpoint = keys.find(c => c.id === verify?.vendor_id)?.api_base;
  const lookup = verify?.unpricedImport && endpointCurrency(endpoint) && !endpoint?.startsWith('https://openrouter.ai/') ? verify : null;
  useEffect(() => {
    if (!lookup) return;
    const controller = new AbortController();
    request<{ data: ProviderCatalogModel[] }>(
      token, `${api}/connections/${encodeURIComponent(lookup.vendor_id)}/catalog`, 'GET', undefined, controller.signal,
    ).then(({data}) => {
      if (controller.signal.aborted) return;
      const matches = data.filter(m => m.id === lookup.upstream_model);
      if (matches.length !== 1) {
        setPreview({ target: lookup, model: undefined });
        return;
      }
      const matched = matches[0];
      const direct = matched.public_text_price;
      if (direct?.bands.length) {
        const quote = quoteFromPreview(direct);
        setVerify(null);
        setPreview(undefined);
        setEdit({
          model: {
            ...lookup,
            pricing_status: 'verified_official',
            pricing_details: {
              ...quote,
              public_reference: quote,
              openrouter: matched.openrouter_text_price ? quoteFromPreview(matched.openrouter_text_price) : undefined,
            },
          },
        });
        return;
      }
      setVerify(null);
      setPreview(undefined);
      setEdit({
        model: lookup,
        referenceOnly: matched.openrouter_text_price ? matched : undefined,
      });
    }).catch(() => {
      if (!controller.signal.aborted) setPreview({target: lookup, failed: true});
    });
    return () => controller.abort();
  }, [token, lookup]);
  const lookingUp = !!lookup && preview?.target !== lookup;
  const previewModel = lookup && preview?.target === lookup ? preview.model : undefined;
  const publicPrice = previewModel?.public_text_price;
  const { probeCurrency, capLabel, capNanos, resetBudget, budgetFields } = useProbeBudget(
    keys.find((k) => k.id === verify?.vendor_id)?.api_base,
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [revision, setRevision] = useState(0);
  const [notice, setNotice] = useState('');
  const checking = !!job;
  const [expanded, setExpanded] = useState(false);
  const [view, setView] = useState<'all' | 'review' | 'quoted' | 'ready' | 'off'>(params.get('status') === 'review' ? 'review' : 'all');
  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(''), 5500);
    return () => window.clearTimeout(timer);
  }, [notice]);
  function reload() {
    resumedKey.current = null;
    setRevision((n) => n + 1);
  }
  useEffect(() => {
    const controller = new AbortController();
    const cached = token ? peekQuery<{ keys: ProviderConnection[]; entries: { c: ProviderConnection; m: ProviderModel }[]; routes: Row[] }>(token, snapshotKey) : undefined;
    if (cached && revision === 0 && !isQueryInvalidated(token, snapshotKey) && isQueryFresh(token, snapshotKey, 20_000)) {
      setKeys(cached.keys);
      setEntries(cached.entries);
      setRows(cached.routes);
      if (!scopedKey) return () => controller.abort();
    }
    const get = <T,>(suffix: string) =>
      request<T>(token, `${api}/${providerId}${suffix}`, 'GET', undefined, controller.signal);
    async function load() {
      try {
        const [result, offers, inventory, published, retail] = await Promise.all([
          get<{ data: Agreement[]; discovered_candidates: Candidate[] }>('/agreements'),
          providerOffers(token, providerId, controller.signal),
          configuredModels(token, providerId, controller.signal).catch(() => null),
          loadPublicCatalogModels({ signal: controller.signal, force: revision > 0 })
            .then(({ models }) => models.filter((m) => m.callable === true).map((m) => m.id))
            .catch(() => null),
          fetchAllStandardTextPrices(token, controller.signal).catch(() => null),
        ]);
        if (controller.signal.aborted) return;
        // Discovery may commit mappings before prices are available. A direct
        // link can arrive mid-job or just after the initial inventory read.
        const target = scopedKey && inventory?.keys.find((c) => c.identity?.short_label === scopedKey);
        if (!target) resumedKey.current = null;
        if (target && resumedKey.current !== target.id) {
          const progress = await readOnboarding(token, target.id, controller.signal);
          if (controller.signal.aborted) return;
          resumedKey.current = target.id;
          const latest = progress.data.latest_job;
          if (
            latest &&
            latest.job_kind !== 'rotate_candidate' &&
            ['running', 'queued'].includes(latest.status)
          ) {
            setKeys(inventory?.keys ?? []);
            setRows(null);
            setJob({ key: target.id, id: latest.id, models: [] });
            return;
          }
          // The job may have finished between the concurrent inventory reads.
          const statuses = new Map(
            result.discovered_candidates
              .filter((r) => r.vendor_id === target.id)
              .map((r) => [r.model_alias, r]),
          );
          if (
            progress.data.models.some((m) => {
              const current = statuses.get(m.model_alias);
              return current?.probe_status !== m.probe_status || current.pricing_status !== m.pricing_status;
            })
          ) {
            setRevision((n) => n + 1);
            return;
          }
        }
        // Purchase offers belong to the mapped route. A second key can have
        // its own discovery and agreement for the same alias.
        const publishedIds = new Map(inventory?.entries.map(({ c, m }) => [
          `${c.id}/${m.alias}`, publishedModelId(m, published),
        ]));
        const owner = new Map(inventory?.entries.map(({ c, m }) => [m.alias, c.id]));
        const next: Row[] = result.discovered_candidates.map((model) => ({
          model,
          callableId: publishedIds.get(`${model.vendor_id}/${model.model_alias}`),
          offer: owner.get(model.model_alias) === model.vendor_id ? offers.get(model.model_alias) : undefined,
          editableRevision: result.data.find(
            (a) =>
              a.id === model.pricing_details?.agreement_id &&
              a.scope_kind === 'model' &&
              a.basis_kind === 'custom_net' &&
              a.status === 'active' &&
              a.vendor_id === model.vendor_id &&
              !a.effective_until &&
              a.model_aliases.length === 1 &&
              a.model_aliases[0] === model.model_alias &&
              a.terms_json.every((t) => t.term_kind === 'fixed_fee'),
          )?.revision,
        }));
        const discovered = new Set(
          next.map(({ model }) => JSON.stringify([model.vendor_id, model.model_alias])),
        );
        if (inventory) {
          if (controller.signal.aborted) return;
          setKeys(inventory.keys);
          setEntries(inventory.entries);
          for (const { c, m } of inventory.entries) {
            if (discovered.has(JSON.stringify([c.id, m.alias]))) continue;
            const offer = offers.get(m.alias);
            const enabled = c.enabled && c.has_credential && !c.identity?.paused_at;
            const isolated = !!m.upstream_isolated || !!offer?.upstream_isolated;
            const unpricedImport = awaitingInitialPrice(c, m, !!offer);
            next.push({
              callableId: publishedIds.get(`${c.id}/${m.alias}`),
              model: {
                configuredOnly: true,
                unpricedImport,
                vendor_id: c.id,
                vendor_revision: c.revision,
                short_label: c.identity?.short_label,
                key_last4: c.identity?.key_last4 ?? undefined,
                model_alias: m.alias,
                upstream_model: m.upstream_model,
                probe_status: 'not_run',
                pricing_status: offer ? 'configured' : 'missing_agreement',
                callable_ready: !!offer?.active && offer.route_ready && publishedRoute(c, m, published),
                pricing_details: null,
                health_isolated: isolated,
                operator_disabled: !unpricedImport && !(m.configured_enabled ?? m.enabled),
                vendor_enabled: enabled,
              },
              offer,
            });
          }
        } else {
          setKeys([]);
          setEntries([]);
        }
        if (controller.signal.aborted) return;
        // Both discovered and manually configured rows use the same current
        // tariff. Do not infer a selling price from an enabled purchase offer.
        const mappings = new Map(inventory?.entries.map(({ c, m }) => [`${c.id}/${m.alias}`, m]));
        for (const row of next) {
          const { model } = row;
          // Pooled credentials share the owner's saved mapping. Keep this
          // revision with the row, even if inventory refreshes during review.
          const saved = mappings.get(`${owner.get(model.model_alias)}/${model.model_alias}`);
          if (saved && saved.upstream_model === model.upstream_model) row.reviewedModelRevision = saved.revision;
          const mappedModel = mappings.get(`${model.vendor_id}/${model.model_alias}`);
          const alias = mappedModel ? sellingAlias(mappedModel, row.callableId) : model.model_alias;
          const record = retail?.get(alias);
          row.model = {
            ...model,
            selling_alias: alias,
            sale_unavailable: !retail || !inventory,
            selling_price: inventory && record?.schedule.kind === 'text'
              ? { ...record.schedule, currency: record.currency } : undefined,
          };
        }
        // A mapped route has one purchase offer. Other keys may discover the
        // same alias without independently verifying or owning that price.
        const mapped = new Map(
          next
            .filter((r) => owner.get(r.model.model_alias) === r.model.vendor_id)
            .map((r) => [r.model.model_alias, r]),
        );
        const routes = next.filter((row) => {
          const primary = mapped.get(row.model.model_alias);
          if (!primary || primary === row) return true;
          if (primary.model.short_label) {
            row.sharedOwner = {
              label: primary.model.short_label,
              upstream: primary.model.upstream_model,
              published: !!primary.offer?.active,
            };
          }
          primary.alsoDiscovered ??= [];
          primary.alsoDiscovered.push(row);
          return false;
        });
        setRows(routes);
        if (inventory && published && retail && token) {
          primeQuery(token, snapshotKey, { keys: inventory.keys, entries: inventory.entries, routes });
        }
        if (changedSource.current) {
          const { key, alias, upstream, offerId } = changedSource.current;
          changedSource.current = null;
          const match = next.find(r => r.model.vendor_id === key && r.model.model_alias === alias && r.offer?.id === offerId && r.model.upstream_model === upstream);
          if (match?.offer && !match.offer.active) {
            setReviewRow(match);
            setNotice(t('Model saved. The price stays paused until confirmed.', '模型已保存。确认启用报价前，此来源仍会停用。'));
          } else if (!match) {
            setNotice(t('Model saved. Check the latest price and availability.', '模型已保存，请核对最新报价及可用状态。'));
          }
        }
        if (reviewRevision.current) {
          const {revision, offerId, key, alias} = reviewRevision.current;
          const match = next.find(r => r.offer?.revision === revision && r.offer.id === offerId &&
            r.model.vendor_id === key && r.model.model_alias === alias && !r.offer.active);
          reviewRevision.current = null;
          if (match) setReviewRow(match);
          else setNotice(t('The price changed. Check the latest offer before enabling.', '报价已有变化，请刷新核对后再启用。'));
        }
        setError(
          !inventory
            ? t(
                'Configured models could not be loaded. Refresh to retry.',
                '已配置的模型读取失败，请刷新重试。',
              )
            : !published && next.some((r) => r.model.configuredOnly)
              ? t(
                  'Could not check the public catalog. Refresh to retry.',
                  '暂时无法核对公开目录，刷新后重试。',
                )
              : '',
        );
      } catch {
        if (!controller.signal.aborted) {
          setError(t('Could not load model prices. Try refreshing.', '模型价格读取失败，请刷新。'));
        }
      }
    }
    void load();
    return () => controller.abort();
  }, [token, providerId, revision, scopedKey, snapshotKey, t]);
  const saved = useCallback(
    (text: string) => {
      invalidateForMutation(token, api, 'POST');
      void refreshModels(true).catch(() => {
        /* Workspace catalog errors are surfaced by the catalog. */
      });
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      setEdit(null);
      setVerify(null);
      setNotice(text);
      setRevision((n) => n + 1);
    },
    [token, refreshModels],
  );
  const eligible = keys
    .filter((c) => c.enabled && c.has_credential && !c.identity?.paused_at)
    .sort(
      (a, b) => Number(b.identity?.short_label === focusKey) - Number(a.identity?.short_label === focusKey),
    );
  const autoAdd =
    params.get('add') === '1' && eligible.some((c) => !focusKey || c.identity?.short_label === focusKey);
  function cancelAdd() {
    if (params.has('compare')) {
      const back = new URLSearchParams({source:'upstream', q: params.get('compare') ?? ''});
      navigate(`/admin/routing?${back}`, { replace:true, state: { comparison } });
    } else closeAdd();
  }
  function closeAdd() {
    setAdding(false);
    if (params.has('add')) setQuery('');
  }
  useEffect(() => {
    if (!job) return;
    const controller = new AbortController();
    let timer: number | undefined;
    let attempts = 0;
    async function poll() {
      if (!job) return;
      try {
        const { data } = await readOnboarding(token, job.key, controller.signal);
        if (controller.signal.aborted) return;
        const state = [data.latest_job, ...(data.recent_jobs ?? [])].find((j) => j?.id === job.id);
        if (state && !['running', 'queued'].includes(state.status)) {
          setJob(null);
          const failed = state.status === 'failed' || state.status === 'cancelled';
          lookupReview.current = job.lookup && job.models.length === 1 && !failed
            ? job.models[0] : null;
          setRecentAction(job.models.length > 0 ? { lookup: job.lookup, key: job.key, models: job.models, failed } : null);
          if (job.models.length > 1) setBatchFilterOnly(true);
          saved(
            failed
              ? t(
                  'Verification did not finish. Refresh the catalog or check the key.',
                  '验证未完成，请刷新上游目录或检查密钥。',
                )
              : job.lookup
                ? t(
                    job.models.length === 1
                      ? `Price lookup finished for ${job.models[0]}. Review the cost before verification.`
                      : `Price lookup finished for ${job.models.length} models. Review costs before verification.`,
                    job.models.length === 1
                      ? `已查到 ${job.models[0]} 的报价，请核对成本后再验证。`
                      : `已查完 ${job.models.length} 个模型的报价，请核对成本后再验证。`,
                  )
                : job.models.length === 1
                  ? state.ready_count > 0
                    ? t(`${job.models[0]} is verified and ready to use.`, `${job.models[0]} 已验证并启用，现可调用。`)
                    : state.verified_count > 0
                      ? t(`${job.models[0]} passed verification. Publish a selling price to enable calls.`, `${job.models[0]} 已通过验证，发布售价后即可调用。`)
                      : t(`${job.models[0]} was checked and still needs attention.`, `${job.models[0]} 检查完成，仍有待处理项。`)
                  : t(
                      `${state.discovered_count} processed · ${state.verified_count} verified · ${state.ready_count} ready.`,
                      `已处理 ${state.discovered_count} 个模型：${state.verified_count} 个通过验证，${state.ready_count} 个可调用。`,
                    ),
          );
          return;
        }
      } catch {
        if (controller.signal.aborted) return;
      }
      if (++attempts >= 100) {
        setJob(null);
        saved(
          t(
            'Verification may still be running. Refresh to check progress.',
            '验证可能仍在进行，请刷新查看进度。',
          ),
        );
        return;
      }
      timer = window.setTimeout(() => void poll(), Math.min(8000, 1000 + attempts * 500));
    }
    void poll();
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [job, token, t, saved, restored]);
  async function start(
    key: string,
    rev: number,
    models: string[],
    publish = true,
    limit: ProbeLimit = { probeCurrency, capNanos },
    lookup = false,
  ) {
    const { data } = await request<{ data: VendorOnboardingJob }>(
      token,
      `${api}/connections/${key}/verify`,
      'POST',
      {
        expected_revision: rev,
        upstream_models: models,
        probe_budget_authorized: !lookup,
        probe_budget_currency: limit.probeCurrency,
        probe_budget_cap_nanos: limit.capNanos,
        auto_publish_standard_price: publish,
        retail_publication_consent: publish,
        idempotency_key: crypto.randomUUID(),
      },
    );
    setAdding(false);
    setVerify(null);
    setError('');
    setNotice('');
    keepSelection(key, models, lookup);
    setExpanded(true);
    setView('all');
    setJob({ key, id: data.id, models, lookup });
  }
  function openEditor(target: ModelEditorTarget) {
    opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    closeAdd();
    setEditor(target);
  }
  async function saveMapping(input: ModelWrite, nameOnly = false) {
    if (!editor || busy) return;
    setBusy(true);
    try {
      const endpoint = `${api}/connections/${editor.connectionId}/models`;
      try {
        await request(token, endpoint, 'POST', input);
      } catch (error) {
        if (!nameOnly || !editor.model || !(error instanceof VendorRequestError) || error.status !== 409) throw error;
        // A refresh may have replaced the metadata while the dialog was open.
        // Carry only the typed name forward, never replay the stale write.
        const latest = await request<{data: ProviderModel[]}>(token, endpoint);
        const match = latest.data.find(m => m.vendor_id === editor.connectionId && m.alias === input.alias &&
          m.upstream_model === input.upstream_model && m.revision !== input.expected_revision);
        if (!match) throw error;
        setEditor(current => current === editor ? {
          ...editor, model: match, renameDraft: input.capabilities.catalog?.name ?? '',
        } : current);
        return;
      }
      if (editor.model && editor.activeOfferId && input.enabled && input.upstream_model === editor.model.upstream_model) {
        changedSource.current = { key: editor.connectionId, alias: editor.model.alias, upstream: input.upstream_model, offerId: editor.activeOfferId };
      }
      setEditor(null);
      setView('all');
      const label = keys.find(key => key.id === editor.connectionId)?.identity?.short_label;
      if (restored) changeQuery('');
      else if (label) {
        changeQuery('');
        setRecentAction(null);
        setBatchFilterOnly(false);
        const next = new URLSearchParams({ scope: '1', key: label, model: input.alias });
        if (params.get('from') === 'keys') next.set('from', 'keys');
        setParams(next);
      } else setQuery('');
      setExpanded(true);
      saved(editor.model && editor.model.upstream_model !== input.upstream_model
        ? t('Upstream model changed. Review the new price and verify availability.', '已更换实际型号。请核对新型号的报价并验证可用性。')
        : t('Model saved.', '模型已保存。'));
    } finally {
      setBusy(false);
    }
  }
  const minimumBudget = verify?.pricing_details?.probe_bound_nanos ?? verify?.pricing_details?.purchase_request_fee_nanos ?? '0';
  const wrongUnit = !!verify?.pricing_details?.currency && verify.pricing_details.currency !== probeCurrency;
  const belowBound = BigInt(minimumBudget) > BigInt(capNanos);
  const invalidLimit = !verify?.unpricedImport && (wrongUnit || belowBound);
  async function run() {
    if (!verify || busy || invalidLimit) return;
    setBusy(true);
    setError('');
    try {
      if (verify.unpricedImport) {
        await start(
          verify.vendor_id,
          verify.vendor_revision,
          [verify.upstream_model],
          false,
          { probeCurrency, capNanos: 0 },
          true,
        );
      } else {
        await start(verify.vendor_id, verify.vendor_revision, [verify.upstream_model]);
      }
    } catch (e) {
      setError(
        e instanceof VendorRequestError
          ? e.message
          : t('Verification could not start. Refresh to check progress.', '验证未能启动，请刷新查看进度。'),
      );
    } finally {
      setBusy(false);
    }
  }
  // Select the actual row before deriving status, rates or mutation targets.
  // Single-model post-action feedback NEVER hides the rest of the provider's models.
  const scope = focusKey && (params.has('q') || params.has('scope')) ? focusKey : null;
  const exactAlias = !filterToBatch && scopedKey && !autoAdd ? params.get('model') : null;
  const highlightedIds = new Set(
    recentAction ? recentAction.models.map(id => `${recentAction.key}/${id}`) : [],
  );
  const inventoryRows = rows?.flatMap(row => {
    if (!filterToBatch && !scope) return [row];
    return [row, ...(row.alsoDiscovered ?? [])].filter(({ model }) =>
      filterToBatch && recent ? model.vendor_id === recent.key && recent.models.includes(model.upstream_model)
        : (!exactAlias || model.model_alias === exactAlias) && (model.short_label ?? keys.find(c => c.id === model.vendor_id)?.identity?.short_label) === scope,
    ).map((item): Row => ({ ...item, alsoDiscovered: undefined }));
  }).sort((a,b) =>
    Number(highlightedIds.has(`${b.model.vendor_id}/${b.model.upstream_model}`)) - Number(highlightedIds.has(`${a.model.vendor_id}/${a.model.upstream_model}`)) ||
    Number(b.model.callable_ready) - Number(a.model.callable_ready) ||
    Number(!!b.offer?.active) - Number(!!a.offer?.active) ||
    Number(!!b.offer) - Number(!!a.offer) ||
    Number(quotedForReview(b)) - Number(quotedForReview(a)));
  useEffect(() => {
    if (params.get('review') !== 'paused' || !exactAlias || !scopedKey || !inventoryRows ||
        job || edit || verify || health || reviewRow || editor || autoAdd || adding || busy) return;
    const next = new URLSearchParams(params);
    next.delete('review');
    next.set('from', 'keys');
    setParams(next, {replace: true});
    const row = inventoryRows.length === 1 ? inventoryRows[0] : undefined;
    if (row?.offer && !row.offer.active && !row.sharedOwner && !row.model.callable_ready &&
        entries.some(({m}) => m.vendor_id === row.model.vendor_id && m.alias === exactAlias && m.configured_enabled !== false) &&
        keys.some(c => c.id === row.model.vendor_id && c.identity?.short_label === scopedKey && c.enabled)) {
      setReviewRow(row);
    }
  }, [params, setParams, exactAlias, scopedKey, inventoryRows, keys, entries, job, edit, verify, health, reviewRow, editor, autoAdd, adding, busy]);
  useEffect(() => {
    if (!lookupReview.current || !recentAction?.lookup || !inventoryRows) return;
    const target = lookupReview.current;
    lookupReview.current = null;
    if (job || edit || verify || health || reviewRow || editor || autoAdd || adding || busy) return;
    const matches = inventoryRows.filter(row => row.model.upstream_model === target && row.model.vendor_id === recentAction.key);
    if (matches.length !== 1) return;
    const [row] = matches;
    const details = row.model.pricing_details;
    if (quotedForReview(row) && !row.model.paused_at && details?.public_reference && !details.agreement_id &&
        !details.activation_held_reason && !details.missing_meters?.length && !requiresRequestPricing(details)) {
      setEdit(row);
    }
  }, [recentAction, inventoryRows, job, edit, verify, health, reviewRow, editor, autoAdd, adding, busy]);
  const ready = inventoryRows?.filter((r) => r.model.callable_ready).length ?? 0;
  const bySource = new Map(entries.map(entry => [`${entry.c.id}/${entry.m.alias}`, entry]));
  const off = new Set(inventoryRows?.filter(({model, offer, sharedOwner}) =>
    !model.callable_ready && !!offer && !sharedOwner &&
    bySource.get(`${model.vendor_id}/${model.model_alias}`)?.m.configured_enabled === false));
  const quoted = inventoryRows?.filter(row => !row.model.callable_ready && !off.has(row) && quotedForReview(row)).length ?? 0;
  const attention = (inventoryRows?.length ?? 0) - ready - off.size - quoted;
  const filtered = (inventoryRows || []).filter(row => {
    const m = row.model;
    return (view === 'all' || (view === 'off' ? off.has(row) : !off.has(row) &&
      (view === 'quoted' ? !m.callable_ready && quotedForReview(row) : view === 'review' ? !m.callable_ready && !quotedForReview(row) : m.callable_ready))) &&
      [
        m.model_alias,
        m.upstream_model,
        m.short_label,
        bySource.get(`${m.vendor_id}/${m.model_alias}`)?.m.capabilities.catalog?.name,
      ].some((v) => v?.toLowerCase().includes(query.trim().toLowerCase()));
  });

  const singleUpdatedRow = recentAction && recentAction.models.length === 1 && rows
    ? rows.flatMap(r => [r, ...(r.alsoDiscovered ?? [])]).find(
        r => r.model.vendor_id === recentAction.key && r.model.upstream_model === recentAction.models[0],
      ) ?? null
    : null;
  const singleUpdatedTryHref = singleUpdatedRow?.model.callable_ready
    ? `${catalog + (catalog.includes('?') ? '&' : '?')}q=${encodeURIComponent(
        singleUpdatedRow.callableId ||
        bySource.get(`${singleUpdatedRow.model.vendor_id}/${singleUpdatedRow.model.model_alias}`)?.m.public_model_id ||
        singleUpdatedRow.model.upstream_model,
      )}`
    : null;
  const visibleCurrencies = new Set(
    filtered.flatMap(row => {
      const currency = row.offer?.currency || row.model.pricing_details?.currency;
      return currency ? [currency] : [];
    }),
  );
  const commonCurrency = visibleCurrencies.size === 1 ? [...visibleCurrencies][0] : '';
  const showSearch = !exactAlias && ((inventoryRows?.length ?? 0) > 3 || Boolean(query));
  const showFilters = !exactAlias && ((inventoryRows?.length ?? 0) > 3 || view !== 'all');
  const scopedKeyLabel = focusKey && keys.find(c => c.identity?.short_label === focusKey)?.identity?.short_label;
  const hasScopeChip = Boolean((focusKey && params.has('scope') && keys.length > 1) || filterToBatch || exactAlias);

  return (
    <section className="space-y-4">
      <PageHeader
        title={t('Models and costs', '模型与成本')}
        action={
          <div className="flex items-center gap-1.5">
            <Button
              size="icon-sm"
              variant="ghost"
              onClick={reload}
              disabled={rows === null || checking}
              aria-label={t('Refresh', '刷新')}
              title={t('Refresh', '刷新')}
            >
              <IconRefresh size={16} className={rows === null || checking ? 'animate-spin' : undefined} aria-hidden="true" />
            </Button>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  size="icon-sm"
                  variant="ghost"
                  aria-label={t('More pricing options', '更多定价选项')}
                  title={t('More pricing options', '更多定价选项')}
                >
                  <IconDots size={16} aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem disabled={!filtered.length || checking || busy} onSelect={()=>setBatchCosts(true)}>
                  {t('Review cost changes','批量更新成本')}
                </DropdownMenuItem>
                <DropdownMenuItem asChild>
                  <Link to={`${path}/models?view=text`}>{t('Procurement agreements', '采购约定')}</Link>
                </DropdownMenuItem>
                <DropdownMenuItem asChild>
                  <Link to={`${path}/models?view=media`}>{t('Media pricing', '媒体定价')}</Link>
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
            {!eligible.length && rows && (
              <Button size="sm" asChild>
                <Link to={`${path}/keys`}>{t('Check API keys', '检查密钥')}</Link>
              </Button>
            )}
            {eligible.length > 0 && (
              <Button size="sm" disabled={!!job} onClick={() => setAdding(true)}>
                <IconPlus size={15} aria-hidden="true" />
                <span>{t('Add models', '添加模型')}</span>
              </Button>
            )}
          </div>
        }
      />
      {(notice || (recent && recent.models.length > 1)) && (
        <div
          role="status"
          className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-muted/60 px-3.5 py-2.5 text-sm"
        >
          <span className="min-w-0 flex-1 text-foreground">
            {notice || t(
              `${recent?.models.length ?? 0} models from the last selection.`,
              `上次选择了 ${recent?.models.length ?? 0} 个模型。`,
            )}
          </span>
          <div className="flex shrink-0 flex-wrap items-center gap-1.5">
            {singleUpdatedTryHref && (
              <Button asChild size="sm" variant="outline">
                <Link to={singleUpdatedTryHref}>{t('Try', '试用')}</Link>
              </Button>
            )}
            {recent && recent.models.length > 1 && (
              <Button
                size="sm"
                variant="outline"
                onClick={() => setBatchFilterOnly(v => !v)}
              >
                {filterToBatch ? t('Show all models', '显示全部') : t(`Only recent (${recent.models.length})`, `仅看本次（${recent.models.length}）`)}
              </Button>
            )}
            <Button
              size="icon-sm"
              variant="ghost"
              aria-label={t('Dismiss', '关闭提示')}
              onClick={clearRecent}
            >
              <X className="size-4" aria-hidden="true" />
            </Button>
          </div>
        </div>
      )}
      {batchCosts && <BatchCosts key={providerId} token={token} providerId={providerId} rows={filtered} close={()=>setBatchCosts(false)} refresh={reload}/>}
      {rows !== null && !platform && !edit && !adding && !autoAdd && !verify && <PricingCurrencyNotice />}
      {job && rows !== null && (
        <div role="status" className="flex flex-wrap items-center gap-2 rounded-lg bg-muted/50 px-3.5 py-2.5 text-sm">
          <IconLoader2 className="size-4 shrink-0 animate-spin text-muted-foreground" aria-hidden="true" />
          <span className="break-all">
            {job.lookup
              ? t('Looking up prices…', '正在查找报价…')
              : job.models.length
                ? t(`Checking ${job.models.slice(0, 3).join(', ')}…`, `正在验证 ${job.models.slice(0, 3).join('、')}…`)
                : t(
                    'Checking the key and model prices. This list updates automatically.',
                    '正在核查密钥和模型报价，完成后列表会自动更新。',
                  )}
          </span>
        </div>
      )}
      {error && !verify && !resumeOffer && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
      {rows === null && !error ? (
        <div className="space-y-4">
          <TableSkeleton
            headers={[
              t('Model', '模型'),
              t('Purchase (/ 1M tokens)', '采购成本（/ 百万）'),
              t('Selling (/ 1M tokens)', '标准售价（/ 百万）'),
              t('Actions', '操作'),
            ]}
            columnClassNames={['pl-0 pr-3', 'px-3', 'px-3', 'pl-3 pr-2 text-right']}
            rows={5}
            label={job ? t('Checking the key and model prices…', '正在核查密钥与模型报价…') : t('Loading models…', '正在读取模型…')}
          />
        </div>
      ) : null}
      {!!rows?.length && (
        <>
          {(showFilters || showSearch || hasScopeChip || keys.length > 1) && (
            <div className="flex flex-wrap items-center justify-between gap-2.5">
              <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                {showFilters && (
                  (['all', 'ready', 'quoted', 'review', 'off'] as const)
                    .filter(v => view === v || ((v !== 'quoted' || quoted > 0) && (v !== 'review' || attention > 0) && (v !== 'off' || off.size > 0)))
                    .map((v) => (
                      <Button
                        key={v}
                        size="sm"
                        variant="outline"
                        aria-pressed={v === view}
                        onClick={() => {
                          setView(v);
                          setExpanded(false);
                        }}
                      >
                        {v === 'all'
                          ? t(`All ${inventoryRows?.length ?? 0}`, `全部 ${inventoryRows?.length ?? 0}`)
                          : v === 'ready'
                            ? t(`Available ${ready}`, `可调用 ${ready}`)
                            : v === 'quoted'
                              ? t(`Needs price review ${quoted}`, `待核价 ${quoted}`)
                              : v === 'review'
                                ? t(`Needs setup ${attention}`, `待处理 ${attention}`)
                                : t(`Disabled ${off.size}`, `已停用 ${off.size}`)}
                      </Button>
                    ))
                )}
                {hasScopeChip && (
                  <div className="inline-flex items-center gap-1 rounded-md bg-muted/70 py-1 pl-2.5 pr-1 text-xs font-medium text-foreground">
                    <span>
                      {filterToBatch && recent
                        ? t(`Recent ${recent.models.length}`, `本次 ${recent.models.length} 个`)
                        : exactAlias
                          ? `${scopedKeyLabel ?? focusKey} · ${exactAlias}`
                          : scopedKeyLabel ?? focusKey}
                    </span>
                    <Button
                      size="icon-sm"
                      variant="ghost"
                      className="size-6"
                      aria-label={t('Clear scope filter', '清除筛选')}
                      onClick={() => {
                        setBatchFilterOnly(false);
                        setQuery('', true);
                        setView('all');
                        setExpanded(false);
                      }}
                    >
                      <X className="size-3.5" aria-hidden="true" />
                    </Button>
                  </div>
                )}
                {exactAlias && params.get('from') === 'keys' && (
                  <Button size="sm" variant="ghost" asChild>
                    <Link to={`${path}/keys`}>{t('Keys', '返回密钥')}</Link>
                  </Button>
                )}
              </div>
              <div className="flex w-full flex-wrap items-center gap-2 sm:w-auto sm:flex-nowrap">
                {keys.length > 1 && (
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button size="sm" variant="outline" className="shrink-0">
                        <span>{focusKey ? (scopedKeyLabel ?? focusKey) : t('All keys', '全部密钥')}</span>
                        <ChevronDown className="size-3.5" aria-hidden="true" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end">
                      <DropdownMenuRadioGroup
                        value={focusKey ?? ''}
                        onValueChange={label => {
                          setExpanded(false);
                          if (!label) {
                            setQuery('', true);
                          } else {
                            setParams({ scope: '1', key: label }, { replace: true });
                          }
                        }}
                      >
                        <DropdownMenuRadioItem value="">
                          {t('All keys', '全部密钥')}
                        </DropdownMenuRadioItem>
                        {keys.flatMap(c => {
                          const label = c.identity?.short_label;
                          if (!label) return [];
                          return [
                            <DropdownMenuRadioItem key={c.id} value={label}>
                              {label}{c.identity?.key_last4 ? ` · ••••${c.identity.key_last4}` : ''}
                            </DropdownMenuRadioItem>,
                          ];
                        })}
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
                )}
                {showSearch && (
                  <Input
                    type="search"
                    className="min-w-0 flex-1 sm:w-60 sm:flex-none"
                    aria-label={t('Search models', '搜索模型')}
                    placeholder={t('Search models', '搜索模型')}
                    value={query}
                    onChange={(e) => {
                      if (recent && filterToBatch) changeQuery(e.target.value);
                      else setQuery(e.target.value);
                      setExpanded(false);
                    }}
                  />
                )}
              </div>
            </div>
          )}
          <div className="hidden items-center gap-4 border-b pb-2 text-xs font-medium text-muted-foreground lg:grid lg:grid-cols-[minmax(0,1.35fr)_minmax(0,1fr)_minmax(0,1fr)_16rem]">
            <span>{t('Model', '模型')}</span>
            <span>{commonCurrency ? t(`Purchase (${commonCurrency} / 1M)`, `采购成本（${commonCurrency} / 百万）`) : t('Purchase (/ 1M tokens)', '采购成本（/ 百万）')}</span>
            <span>{commonCurrency ? t(`Selling (${commonCurrency} / 1M)`, `标准售价（${commonCurrency} / 百万）`) : t('Selling (/ 1M tokens)', '标准售价（/ 百万）')}</span>
            <span className="text-right">{t('Actions', '操作')}</span>
          </div>
          <div className="divide-y divide-border/70 border-b border-border/70">
            {filtered.slice(0, expanded ? undefined : 50).map((row) => {
              const { model: m, offer } = row;
              const mapping = bySource.get(`${m.vendor_id}/${m.model_alias}`);
              const displayName = mapping?.m.capabilities.catalog?.name?.trim();
              const isHighlighted = highlightedIds.has(`${m.vendor_id}/${m.upstream_model}`);
              const rates = schedule(row);
              const cost = rates[0];
              const q = m.pricing_details;
              const fixedFee = String(offer?.purchase_request_fee_nanos ?? q?.purchase_request_fee_nanos ?? '0');
              const requestPrice = !cost && q && requiresRequestPricing(q) ? q : null;
              const currency = offer?.currency || q?.currency;
              const reference = q?.openrouter;
              const ref = schedule({
                model: { ...m, pricing_status: 'verified_official', pricing_details: reference ?? null },
              })[0];
              const baseline = q?.public_reference;
              const listed = schedule({
                model: { ...m, pricing_status: 'verified_official', pricing_details: baseline ?? null },
              })[0];
              const source = q?.public_reference?.source_rules;
              const router = source?.source?.startsWith('https://openrouter.ai/');
              const blocked = q?.activation_held_reason;
              const issue = m.health_issue ?? mapping?.m.health_issue ?? offer?.health_issue;
              const sourceOff = off.has(row);
              const paused = m.paused_at || !m.vendor_enabled || m.operator_disabled;
              const manual = blocked === 'manual_retail_pending';
              const missing = q?.missing_meters ?? [];
              const canCorrect =
                missing.length > 0 &&
                !offer &&
                rates.length === 1 &&
                (!q?.agreement_id || row.editableRevision != null);
              const settle =
                !offer &&
                !!cost &&
                !!currency &&
                !!platform &&
                currency !== platform &&
                (!q?.agreement_id || row.editableRevision != null);
              const evidence = q?.settlement_quote ?? q?.agreement_reference?.settlement_quote;
              const needsReview = !!blocked && !manual && blocked !== 'vendor_paused_or_retired';
              const canEdit = !!cost && (!row.sharedOwner || row.sharedOwner.published) && (offer
                ? offer.rate_kind !== 'media' && offer.active
                : (row.editableRevision != null || !!baseline && !q?.agreement_id) && !settle && !missing.length && !paused);
              const pending = ['running', 'queued', 'pending'].includes(m.probe_status);
              const state = row.sharedOwner && !row.sharedOwner.published
                ? t('Shared model not active', '共享模型未启用')
                : m.callable_ready
                ? m.configuredOnly
                  ? t('Callable model', '可调用')
                  : t('Ready', '可用')
                : sourceOff
                  ? t('Source disabled', '此来源已停用')
                : requestPrice
                  ? t('Billed separately', '按次计费')
                : m.unpricedImport
                  ? t('Needs pricing', '待核价')
                  : paused
                    ? t('Disabled', '已停用')
                    : m.health_isolated
                      ? isolationReason(issue, t)
                      : m.configuredOnly && offer?.active
                        ? offer.route_ready
                          ? t('Route connected', '渠道已连通')
                          : t('Verify availability', '待核实可用性')
                        : settle
                          ? t(
                              `Confirm ${currency} to ${platform}`,
                              `待确认 ${currency} → ${platform}`,
                            )
                          : missing.length > 0
                            ? t('Missing usage: ', '缺失用量：') +
                              missing
                                .map((k) => meterLabel(k, t))
                                .join(' / ')
                            : q?.probe_skip_reason === 'verification_budget_exhausted'
                              ? t('Verification limit too low', '验证上限不足')
                            : blocked === 'below_cost_retail_conflict'
                              ? t('Selling price below cost', '售价低于成本')
                              : q?.probe_skip_reason === 'verification_currency_mismatch'
                                ? t('Use quoted currency', '请按报价币种验证')
                                : q?.probe_skip_reason === 'review_extra_meters'
                                  ? t('Review extra fees', '待核对额外费用')
                                : !cost && !needsReview
                                  ? ref
                                    ? t('Confirm direct rate', '待确认直连价')
                                    : t('No confirmed price', '缺少报价')
                                  : m.probe_status === 'skipped_no_budget' && cost && !q?.probe_skip_reason
                                    ? t('Price found · unverified', '已有报价 · 待验证')
                                    : m.probe_status === 'skipped_no_budget'
                                      ? t('Check limit or currency', '核对限额或币种')
                                      : q?.probe_skip_reason
                                        ? t(
                                            'Cannot bound verification cost',
                                            '无法确认费用上限',
                                          )
                                        : needsReview
                                          ? t('Check selling price', '核对售价与币种')
                                          : manual
                                            ? t('Verified · unpublished', '已验证 · 待发布售价')
                                            : pending
                                              ? t('Verifying…', '验证中…')
                                              : m.probe_status === 'capability_unconfirmed'
                                                ? t(
                                                    'No usable reply',
                                                    '未收到有效回答',
                                                  )
                                                : t('Verification needed', '待验证');

              const sale = m.selling_price;
              const sameAsSale = Boolean(
                cost && sale && currency && sale.currency === currency &&
                !sale.context_tiers?.length && rates.length === 1 &&
                (sale.minimum_charge_nanos ?? '0') === '0' &&
                fields.every(key => (cost[key] ?? null) === (sale[key] ?? null)) &&
                String(fixedFee) === String(sale.request_fee_nanos ?? '0'),
              );
              const refMatchesCost = Boolean(
                cost && ref && currency && reference?.currency === currency &&
                cost.prompt_rate === ref.prompt_rate &&
                cost.completion_rate === ref.completion_rate,
              );
              const refExceedsCost = Boolean(
                cost && ref && currency && reference?.currency === currency &&
                ((cost.prompt_rate && ref.prompt_rate && /^\d+$/.test(cost.prompt_rate) && /^\d+$/.test(ref.prompt_rate) && BigInt(cost.prompt_rate) > BigInt(ref.prompt_rate)) ||
                  (cost.completion_rate && ref.completion_rate && /^\d+$/.test(cost.completion_rate) && /^\d+$/.test(ref.completion_rate) && BigInt(cost.completion_rate) > BigInt(ref.completion_rate))),
              );
              const hasDetailPopover = Boolean(
                ref || listed || router || source?.nano_ceiling || source?.write_ceiling || evidence ||
                (cost && fields.slice(2).some(k => cost[k] != null)),
              );
              const showCurrencyInline = Boolean(currency && currency !== commonCurrency);
              const saleCurrencyInline = Boolean(sale?.currency && sale.currency !== commonCurrency);
              const extraCostNotes = [
                cost && m.pricing_status === 'verified_official' && !router ? t('List quote', '公开价') : null,
                fixedFee !== '0' && currency ? `${t('Fee', '固定费')} ${money(fixedFee, currency)}` : null,
                rates.length > 1 ? t(`${rates.length} tiers`, `${rates.length} 档`) : null,
                ...(cost ? fields.slice(2).flatMap(k => cost[k] == null || !currency ? [] : [`${meterLabel(k, t)} ${money(cost[k], currency)}`]) : []),
              ].filter(Boolean) as string[];
              const tryHref = `${catalog + (catalog.includes('?') ? '&' : '?')}q=${encodeURIComponent(row.callableId || mapping?.m.public_model_id || m.upstream_model)}`;
              const showStateAction = !sourceOff && !requestPrice && !m.callable_ready &&
                (!row.sharedOwner || (row.sharedOwner.published && (!canEdit || m.health_isolated))) &&
                (!m.operator_disabled || (offer && !offer.active));
              const secondaryEditModel = mapping && (m.callable_ready || showStateAction || canEdit || m.unpricedImport);

              const openRowPrimary = () => {
                if (m.callable_ready) {
                  void navigate(tryHref);
                  return;
                }
                if (showStateAction) {
                  if (offer && !offer.active) {
                    setError('');
                    setReviewRow(row);
                  } else if (paused || (m.health_isolated && issue === 'credential_cooling_down')) {
                    void navigate(`${path}/keys`);
                  } else if (m.health_isolated) {
                    if (!job) setHealth(row);
                  } else if (settle || canCorrect || !cost) {
                    if (!job) setEdit(row);
                  } else if (offer?.rate_kind === 'media' || needsReview) {
                    void navigate(`${path}/models?view=${offer?.rate_kind === 'media' ? 'media' : 'text'}&q=${encodeURIComponent(m.model_alias)}`);
                  } else if (!pending && !job) {
                    resetBudget(currency);
                    setVerify(m);
                    setError('');
                  }
                  return;
                }
                if (m.unpricedImport && !job) {
                  resetBudget();
                  setPreview(undefined);
                  setVerify(m);
                  setError('');
                  return;
                }
                if (canEdit) setEdit(row);
              };
              const rowInteractive =
                m.callable_ready ||
                Boolean(showStateAction && (!pending || !!(offer && !offer.active) || paused || offer?.rate_kind === 'media' || needsReview)) ||
                Boolean(m.unpricedImport && !job) ||
                canEdit;

              return (
                <article
                  key={m.vendor_id + m.model_alias}
                  data-highlighted={isHighlighted ? 'true' : undefined}
                  onClick={
                    rowInteractive
                      ? (event) => {
                          if (shouldIgnoreRowNavigation(event)) return;
                          openRowPrimary();
                        }
                      : undefined
                  }
                  className={`grid min-w-0 items-center gap-x-4 gap-y-2.5 rounded-md px-2 -mx-2 py-3.5 transition-colors lg:grid-cols-[minmax(0,1.35fr)_minmax(0,1fr)_minmax(0,1fr)_16rem] ${
                    rowInteractive ? 'cursor-pointer hover:bg-muted/40' : ''
                  } ${isHighlighted ? 'bg-primary/6' : ''}`}
                >
                  <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
                      <h3 className="break-all text-sm font-semibold text-foreground">{displayName || m.upstream_model}</h3>
                      <span
                        className={`inline-flex items-center gap-1 text-xs ${
                          m.callable_ready
                            ? 'text-emerald-700 dark:text-emerald-400'
                            : m.health_isolated || blocked === 'below_cost_retail_conflict'
                              ? 'text-amber-700 dark:text-amber-400'
                              : 'text-muted-foreground'
                        }`}
                      >
                        {m.callable_ready && <IconCheck size={13} aria-hidden="true" />}
                        {state}
                      </span>
                    </div>
                    {m.selling_alias && m.selling_alias !== m.upstream_model && m.selling_alias !== displayName && (
                      <p className="break-all text-xs text-muted-foreground">{t('API model ID', '调用 ID')} · {m.selling_alias}</p>
                    )}
                    {displayName && displayName !== m.upstream_model && (
                      <p className="break-all text-xs text-muted-foreground">{m.upstream_model}</p>
                    )}
                    {!focusKey && new Set(filtered.map(r => r.model.vendor_id)).size > 1 && (m.short_label || m.key_last4) && (
                      <p className="text-xs text-muted-foreground tabular-nums">
                        {m.short_label} {m.key_last4 ? `••••${m.key_last4}` : ''}
                      </p>
                    )}
                    {row.sharedOwner && (
                      <p className="text-xs text-muted-foreground">
                        {row.sharedOwner.published ? t('Shared price by ', '共享报价：') : t('Enable first on ', '请先启用：')}
                        <Link className="underline underline-offset-2"
                          to={`?scope=1&key=${encodeURIComponent(row.sharedOwner.label)}&q=${encodeURIComponent(row.sharedOwner.upstream)}`}
                          onClick={() => { changeQuery(row.sharedOwner?.upstream ?? ''); setBatchFilterOnly(false); setView('all'); }}>
                          {row.sharedOwner.label}
                        </Link>
                      </p>
                    )}
                    {!!row.alsoDiscovered?.length && (
                      <p className="text-xs text-muted-foreground break-words">
                        {t('Also on', '其他密钥')}{' '}
                        {row.alsoDiscovered.map(({ model: other }) => other.short_label && (
                          <Link key={other.vendor_id} className="mr-2 underline underline-offset-2"
                            onClick={() => { changeQuery(other.upstream_model); setView('all'); setExpanded(false); }}
                            to={`?scope=1&key=${encodeURIComponent(other.short_label)}&q=${encodeURIComponent(other.upstream_model)}`}>
                            {other.short_label}
                          </Link>
                        ))}
                      </p>
                    )}
                  </div>
                  <div className="min-w-0 space-y-1 text-sm">
                    <span className="block text-xs text-muted-foreground lg:hidden">
                      {commonCurrency ? t(`Purchase (${commonCurrency} / 1M)`, `采购成本（${commonCurrency} / 百万）`) : t('Purchase', '采购成本')}
                    </span>
                    {requestPrice ? (
                      <RequestQuote price={requestPrice} />
                    ) : cost?.prompt_rate && cost.completion_rate && currency ? (
                      <>
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="font-medium tabular-nums text-foreground">
                            {money(cost.prompt_rate, currency)} / {money(cost.completion_rate, currency)}
                            {showCurrencyInline ? ` ${currency}` : ''}
                          </span>
                          {hasDetailPopover && (
                            <Popover>
                              <PopoverTrigger asChild>
                                <Button
                                  type="button"
                                  variant="ghost"
                                  size="icon-sm"
                                  className="size-6 text-muted-foreground"
                                  aria-label={t(`Price details for ${m.upstream_model}`, `${m.upstream_model} 的报价明细与来源`)}
                                >
                                  <Info className="size-3.5" aria-hidden="true" />
                                </Button>
                              </PopoverTrigger>
                              <PopoverContent align="start" className="w-72 space-y-2 text-xs">
                                <p className="font-medium text-foreground">
                                  {t('Quote provenance', '报价明细与来源')} · {currency} / {t('1M tokens', '百万 Token')}
                                </p>
                                <p className="tabular-nums text-muted-foreground">
                                  {t('Input', '输入')} {money(cost.prompt_rate, currency)} · {t('Output', '输出')} {money(cost.completion_rate, currency)}
                                </p>
                                {fields.slice(2).map(k => cost[k] == null ? null : (
                                  <p key={k} className="tabular-nums text-muted-foreground">
                                    {meterLabel(k, t)} {money(cost[k], currency)}
                                  </p>
                                ))}
                                {fixedFee !== '0' && (
                                  <p className="tabular-nums text-muted-foreground">
                                    {t('Per request', '每次请求')} {money(fixedFee, currency)}
                                  </p>
                                )}
                                {evidence && evidence.currency !== currency && (
                                  <p className="text-muted-foreground">
                                    {t('Agreed rate', '约定汇率')} · 1 {evidence.currency} = {evidence.rate} {currency}
                                  </p>
                                )}
                                {ref?.prompt_rate && ref.completion_rate && reference?.currency && (
                                  <p className="tabular-nums text-muted-foreground">
                                    {t('OpenRouter reference', 'OpenRouter 参考价')} · {money(ref.prompt_rate, reference.currency)} / {money(ref.completion_rate, reference.currency)} {reference.currency}
                                  </p>
                                )}
                                {listed?.prompt_rate && listed.completion_rate && baseline?.currency && !router && (
                                  <p className="tabular-nums text-muted-foreground">
                                    {t('Public price', '公开报价')} · {money(listed.prompt_rate, baseline.currency)} / {money(listed.completion_rate, baseline.currency)} {baseline.currency} {source?.snapshot_date}
                                  </p>
                                )}
                                {router && <ExtraMeterNotice price={baseline} />}
                                {source?.write_ceiling && (
                                  <p className="text-muted-foreground">
                                    {t('Cache writes use the 1-hour ceiling.', '缓存写入按 1 小时上限估算。')}
                                  </p>
                                )}
                              </PopoverContent>
                            </Popover>
                          )}
                        </div>
                        {extraCostNotes.length > 0 && (
                          <p className="text-xs text-muted-foreground tabular-nums">
                            {extraCostNotes.join(' · ')}
                          </p>
                        )}
                      </>
                    ) : (
                      <p className="text-xs text-muted-foreground">
                        {row.sharedOwner && !row.sharedOwner.published
                          ? t('Confirm after shared model activates', '共享模型启用后确认')
                          : m.unpricedImport
                            ? t('No confirmed quote yet', '尚未核价')
                            : t('No cost set', '未填写成本')}
                      </p>
                    )}
                    {evidence && evidence.currency !== currency && (
                      <p className="text-xs text-muted-foreground tabular-nums">
                        1 {evidence.currency} = {evidence.rate} {currency}
                      </p>
                    )}
                    {ref?.prompt_rate && ref.completion_rate && reference?.currency && (!cost || (refExceedsCost && !refMatchesCost)) && (
                      <p className="text-xs text-muted-foreground tabular-nums break-words">
                        {t('OpenRouter ref', 'OpenRouter 参考')} · {money(ref.prompt_rate, reference.currency)} / {money(ref.completion_rate, reference.currency)}
                        {reference.currency !== commonCurrency ? ` ${reference.currency}` : ''}
                      </p>
                    )}
                    <CostDifference costs={rates} model={m} currency={currency} />
                  </div>
                  <div className="min-w-0 space-y-1 text-sm">
                    <span className="block text-xs text-muted-foreground lg:hidden">
                      {commonCurrency ? t(`Selling (${commonCurrency} / 1M)`, `标准售价（${commonCurrency} / 百万）`) : t('Selling', '标准售价')}
                    </span>
                    {sale?.prompt_rate && sale.completion_rate ? (
                      <div className="space-y-0.5">
                        <p className="tabular-nums text-foreground">
                          {money(sale.prompt_rate, sale.currency)} / {money(sale.completion_rate, sale.currency)}
                          {saleCurrencyInline ? ` ${sale.currency}` : ''}
                          {sameAsSale && (
                            <span className="ml-2 text-xs text-muted-foreground">
                              {t('at cost', '按成本')}
                            </span>
                          )}
                        </p>
                        {!!sale.context_tiers?.length && <p className="text-xs text-muted-foreground">
                          {t('Context tiers apply', '按上下文分档')}
                        </p>}
                        {sale.minimum_charge_nanos && sale.minimum_charge_nanos !== '0' && (
                          <p className="text-xs text-muted-foreground tabular-nums">
                            {t('Minimum charge', '最低收费')} {money(sale.minimum_charge_nanos, sale.currency)}
                          </p>
                        )}
                        {sale.request_fee_nanos && sale.request_fee_nanos !== '0' && (
                          <p className="text-xs text-muted-foreground tabular-nums">
                            {t('Per request', '每次请求')} {money(sale.request_fee_nanos, sale.currency)}
                          </p>
                        )}
                      </div>
                    ) : (
                      <p className="text-xs text-muted-foreground">
                        {offer?.rate_kind === 'media' ? t('See media rates', '请查看媒体报价')
                          : m.sale_unavailable ? t('Selling price unavailable. Refresh to retry.', '售价暂时无法读取，请刷新重试。')
                          : t('No standard token price', '未发布标准 Token 售价')}
                      </p>
                    )}
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5 lg:flex-nowrap lg:justify-end">
                    {m.callable_ready ? (
                      <Button asChild size="sm" variant="outline">
                        <Link to={tryHref}>{t('Try', '试用')}</Link>
                      </Button>
                    ) : showStateAction ? (
                      offer && !offer.active ? (
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() => {
                            setError('');
                            setReviewRow(row);
                          }}
                        >
                          {t('Enable price', '启用报价')}
                        </Button>
                      ) : paused || (m.health_isolated && issue === 'credential_cooling_down') ? (
                        <Button size="sm" variant="outline" asChild>
                          <Link to={`${path}/keys`}>{t('Check connection', '检查连接')}</Link>
                        </Button>
                      ) : m.health_isolated ? (
                        <Button size="sm" variant="outline" disabled={!!job} onClick={() => setHealth(row)}>
                          {t('Check connection', '检查连接')}
                        </Button>
                      ) : settle ? (
                        <Button size="sm" variant="outline" disabled={!!job} onClick={() => setEdit(row)}>
                          {t('Confirm settlement', '确认结算')}
                        </Button>
                      ) : canCorrect ? (
                        <Button size="sm" variant="outline" disabled={!!job} onClick={() => setEdit(row)}>
                          {t('Review meters', '核对计费项')}
                        </Button>
                      ) : offer?.rate_kind === 'media' || needsReview ? (
                        <Button size="sm" variant="outline" asChild>
                          <Link
                            to={`${path}/models?view=${offer?.rate_kind === 'media' ? 'media' : 'text'}&q=${encodeURIComponent(m.model_alias)}`}
                          >
                            {t('Review rates', '核对价格')}
                          </Link>
                        </Button>
                      ) : !cost ? (
                        <Button size="sm" variant="outline" disabled={!!job} onClick={() => setEdit(row)}>
                          {t('Enter cost', '填写成本')}
                        </Button>
                      ) : (
                        <Button
                          size="sm"
                          variant="outline"
                          disabled={pending || !!job}
                          onClick={() => {
                            resetBudget(currency);
                            setVerify(m);
                            setError('');
                          }}
                        >
                          {manual ? t('Publish price', '发布售价') : t('Verify and enable', '验证并启用')}
                        </Button>
                      )
                    ) : m.unpricedImport ? (
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={!!job}
                        onClick={() => {
                          resetBudget();
                          setPreview(undefined);
                          setVerify(m);
                          setError('');
                        }}
                      >
                        {t('Look up rates', '查找报价')}
                      </Button>
                    ) : null}
                    {canEdit && !m.callable_ready && !secondaryEditModel && (
                      <Button variant="ghost" size="sm" onClick={() => setEdit(row)}>
                        {t('Adjust cost', '调整成本')}
                      </Button>
                    )}
                    {secondaryEditModel && (
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button
                            size="icon-sm"
                            variant="ghost"
                            aria-label={t(`More actions for ${m.upstream_model}`, `${m.upstream_model} 的更多操作`)}
                          >
                            <IconDots size={16} aria-hidden="true" />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end">
                          {canEdit && (
                            <DropdownMenuItem onSelect={() => setEdit(row)}>
                              {t('Adjust cost', '调整成本')}
                            </DropdownMenuItem>
                          )}
                          <DropdownMenuItem
                            disabled={!!job}
                            onSelect={() => openEditor({ connectionId: m.vendor_id, model: mapping.m, callableId: row.callableId, activeOfferId: offer?.active && !row.sharedOwner ? offer.id : undefined })}
                          >
                            {sourceOff ? t('Review disabled source', '查看停用来源') : t('Edit model', '编辑模型')}
                          </DropdownMenuItem>
                          {m.unpricedImport && showStateAction && (
                            <DropdownMenuItem
                              disabled={!!job}
                              onSelect={() => {
                                resetBudget();
                                setPreview(undefined);
                                setVerify(m);
                                setError('');
                              }}
                            >
                              {t('Look up rates', '查找报价')}
                            </DropdownMenuItem>
                          )}
                          {canEdit && (
                            <>
                              <DropdownMenuSeparator />
                              <DropdownMenuItem asChild>
                                <Link to={`${path}/models?view=text&q=${encodeURIComponent(m.model_alias)}`}>
                                  {t('Procurement agreements', '采购约定')}
                                </Link>
                              </DropdownMenuItem>
                            </>
                          )}
                        </DropdownMenuContent>
                      </DropdownMenu>
                    )}
                    {!secondaryEditModel && mapping && (
                      <Button
                        variant="ghost"
                        size="sm"
                        disabled={!!job}
                        onClick={() => openEditor({ connectionId: m.vendor_id, model: mapping.m, callableId: row.callableId, activeOfferId: offer?.active && !row.sharedOwner ? offer.id : undefined })}
                      >
                        {sourceOff ? t('Review disabled source', '查看停用来源') : t('Edit model', '编辑模型')}
                      </Button>
                    )}
                  </div>
                </article>
              );
            })}
          </div>
          {filterToBatch && !filtered.length && (!!query || view !== 'all') && (
            <Empty className="min-h-32 py-8">
              <EmptyHeader>
                <EmptyTitle>{t('No matches in this selection', '本次选择中没有符合条件的模型')}</EmptyTitle>
              </EmptyHeader>
              <Button variant="outline" size="sm" onClick={() => { changeQuery(''); setView('all'); }}>
                {t('Clear filters', '清空筛选')}
              </Button>
            </Empty>
          )}
          {filterToBatch && !filtered.length && !query && view === 'all' && (
            <div className="flex justify-center py-6">
              <Button variant="outline" size="sm" onClick={reload}>
                {t('Refresh models', '重新读取模型')}
              </Button>
            </div>
          )}
          {!filterToBatch && !filtered.length && (
            <Empty className="min-h-36 py-8">
              <EmptyHeader>
                <EmptyTitle>
                  {!query && view === 'review'
                    ? t('No models need attention', '没有待处理的模型')
                    : exactAlias
                      ? t('Selected model not found on this key', '此密钥下未找到该模型')
                      : t('No matching models', '未找到匹配的模型')}
                </EmptyTitle>
              </EmptyHeader>
              <div className="flex flex-wrap items-center justify-center gap-2">
                {(query || view !== 'all') && (
                  <Button variant="outline" size="sm" onClick={() => { setQuery(''); setView('all'); }}>
                    {t('Clear filters', '清空筛选')}
                  </Button>
                )}
                {query && eligible.length > 0 && (
                  <Button variant="outline" size="sm" onClick={() => setAdding(true)}>
                    {t('Search upstream', '在上游目录查找')}
                  </Button>
                )}
              </div>
            </Empty>
          )}
          {filtered.length > 50 && !expanded && (
            <Button variant="outline" size="sm" onClick={() => setExpanded(true)}>
              {t('Show all', '显示全部')}
            </Button>
          )}
        </>
      )}
      {rows && !rows.length && !checking && !error && (
        <Empty className="min-h-52 py-12">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <IconCpu size={18} aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle>{t('No models added yet', '尚未添加模型')}</EmptyTitle>
            <EmptyDescription>
              {eligible.length > 0
                ? t('Pick models from the connected API key to review pricing and enable them.', '从已连接的密钥中选择模型，核对报价后即可启用。')
                : t('Check the API key status first, then add models from its catalog.', '请先检查密钥状态，再从上游目录添加模型。')}
            </EmptyDescription>
          </EmptyHeader>
          {eligible.length > 0 ? (
            <Button size="sm" onClick={() => setAdding(true)}>
              <IconPlus size={15} aria-hidden="true" />
              <span>{t('Add models', '添加模型')}</span>
            </Button>
          ) : (
            <Button size="sm" asChild>
              <Link to={`${path}/keys`}>{t('Check API keys', '检查密钥')}</Link>
            </Button>
          )}
        </Empty>
      )}
      {(adding || autoAdd) && eligible.length > 0 && (
        <AddChannelModels
          token={token}
          initialQuery={query}
          requestedModel={autoAdd && focusKey ? (params.get('q') ?? undefined) : undefined}
          connections={eligible}
          existing={(rows ?? []).flatMap((r) => [r.model, ...(r.alsoDiscovered ?? []).map(other => other.model)])}
          onClose={cancelAdd}
          onManual={(id) => openEditor({ connectionId: id, model: null })}
          onAdd={(c, models, publish, limit, lookup) => start(c.id, c.revision, models, publish, limit, lookup)}
        />
      )}
      {editor && (
        <ProviderModelEditorDialog
          token={token}
          canManage
          busy={busy}
          connections={keys}
          editor={editor}
          openerRef={opener}
          onClose={() => setEditor(null)}
          onChangeConnection={(id) => setEditor({ connectionId: id, model: null })}
          onSave={saveMapping}
          onProtocolsQualified={(model) => {
            setEditor(current => current === editor ? { ...editor, model, renameDraft: undefined } : current);
            reload();
          }}
          onAccessChanged={reload}
        />
      )}
      {health && (
        <Dialog open onOpenChange={(open) => { if (!open) setHealth(null); }}>
          <DialogContent>
            <DialogHeader>
              <DialogTitle>{t('Check model access', '检查模型访问权限')}</DialogTitle>
              <DialogDescription className="break-all">
                {health.model.short_label} · {health.model.upstream_model}
              </DialogDescription>
            </DialogHeader>
            <ConnectionModelHealth
              token={token}
              vendorId={health.model.vendor_id}
              apiBase={keys.find((c) => c.id === health.model.vendor_id)?.api_base}
              expectedRevision={health.model.vendor_revision}
              expectedModelRevision={health.reviewedModelRevision}
              modelAlias={health.model.model_alias}
              quoteCurrency={health.offer?.currency ?? health.model.pricing_details?.currency}
              onChanged={() => {
                setHealth(null);
                setRevision((n) => n + 1);
                setNotice(t('Health status refreshed.', '健康状态已刷新。'));
              }}
            />
          </DialogContent>
        </Dialog>
      )}
      {resumeOffer && (
        <Dialog
          open
          onOpenChange={(open) => {
            if (!open && !busy) {
              setReviewRow(null);
              setError('');
            }
          }}
        >
          <DialogContent>
            <DialogHeader>
              <DialogTitle>{t('Enable this purchase price?', '启用此采购报价？')}</DialogTitle>
              <DialogDescription className="break-words">
                {reviewRow?.model.short_label} · {(reviewRow && bySource.get(`${reviewRow.model.vendor_id}/${reviewRow.model.model_alias}`)?.m.capabilities.catalog?.name?.trim()) || reviewRow?.model.upstream_model || resumeOffer.model_alias}
              </DialogDescription>
            </DialogHeader>
            {resumeOffer.rate_kind !== 'media' && (
              <div className="space-y-2 border-y border-border/60 py-3 text-sm tabular-nums">
                {resumeOffer.purchase_request_fee_nanos && resumeOffer.purchase_request_fee_nanos !== '0' && (
                  <p>{t('Per request', '每次请求')} {money(resumeOffer.purchase_request_fee_nanos,resumeOffer.currency)}</p>
                )}
                {([resumeOffer, ...(resumeOffer.context_tiers ?? [])] as Rates[]).map((r) => (
                  <div key={r.minimum_input_tokens ?? 'base'} className="space-y-1">
                    <p className="text-xs text-muted-foreground">
                      {r.minimum_input_tokens
                        ? t(
                            `From ${r.minimum_input_tokens} tokens`,
                            `输入达到 ${r.minimum_input_tokens} Token`,
                          )
                        : `${resumeOffer.currency} / ${t('1M tokens', '百万 Token')}`}
                    </p>
                    <p className="font-medium text-foreground">
                      {fields.flatMap((f) =>
                        r[f] == null || !/^\d+$/.test(r[f])
                          ? []
                          : [`${meterLabel(f, t)} ${money(r[f], resumeOffer.currency)}`]
                      ).join(' · ')}
                    </p>
                  </div>
                ))}
              </div>
            )}
            <p>
              {t(
                'Confirm these rates apply to the current key. Customer prices stay unchanged.',
                '请确认当前密钥适用此报价。启用后客户售价不变。',
              )}
            </p>
            {error && <p role="alert">{error}</p>}
            <DialogFooter>
              <Button
                variant="outline"
                disabled={busy}
                onClick={() => {
                  setReviewRow(null);
                  setError('');
                }}
              >
                {t('Cancel', '取消')}
              </Button>
              {resumeOffer.rate_kind !== 'media' && (
                <Button
                  variant="outline"
                  disabled={busy}
                  onClick={() => {
                    setError('');
                    setEdit(reviewRow);
                    setReviewRow(null);
                  }}
                >
                  {t('Adjust cost', '调整成本')}
                </Button>
              )}
              <Button disabled={busy} onClick={() => void enableOffer()}>
                {t('Enable price', '确认启用')}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}
      {edit && (
        <EditCost path={path}
          row={edit}
          endpoint={keys.find((key) => key.id === edit.model.vendor_id)?.api_base}
          token={token}
          providerId={providerId}
          onClose={() => setEdit(null)}
          onSaved={(jobId, pausedRevision) => {
            reviewRevision.current = pausedRevision && edit.offer ? {
              revision: pausedRevision, offerId: edit.offer.id, key: edit.model.vendor_id, alias: edit.model.model_alias,
            } : null;
            if (jobId) {
              setEdit(null);
              setNotice('');
              if (restored) keepSelection(edit.model.vendor_id, [edit.model.upstream_model], false);
              setJob({ id: jobId, key: edit.model.vendor_id, models: [edit.model.upstream_model] });
              return;
            }
            saved(
              edit.offer
                ? edit.offer.active
                  ? t('Cost updated. Selling price unchanged.', '采购成本已更新，售价不变。')
                  : t('Cost saved. The offer stays paused until confirmed.', '新报价已保存，确认启用前仍保持停用。')
                : t('Cost saved. Start verification to continue.', '成本已保存，请继续验证。'),
            );
          }}
        />
      )}
      {verify && (
        <Dialog
          open
          onOpenChange={(value) => {
            if (!value && !busy) {
              setVerify(null);
              setError('');
            }
          }}
        >
          <DialogContent>
            <DialogHeader>
              <DialogTitle>
                {verify.unpricedImport
                  ? t('Look up rates', '查找报价')
                  : t(`Verify and enable ${verify.upstream_model}`, `验证并启用 ${verify.upstream_model}`)}
              </DialogTitle>
              <DialogDescription>
                {verify.unpricedImport
                  ? t(
                      'Free price lookup — no calls or prices published.',
                      '免费查价，不调用、不发布售价。',
                    )
                  : t(
                      `Cap ${capLabel}. Missing selling prices publish at cost.`,
                      `上限 ${capLabel}。无售价时按成本发布，已有售价不变。`,
                    )}
              </DialogDescription>
            </DialogHeader>
            {verify.unpricedImport && <p className="text-sm break-all">{verify.upstream_model}</p>}
            <ExtraMeterNotice price={verify.pricing_details?.public_reference ?? verify.pricing_details} />
            {lookingUp ? (
              <ListRowsSkeleton rows={2} label={t('Reading provider prices…', '正在读取渠道报价…')} />
            ) : previewModel && (publicPrice || previewModel.openrouter_text_price) ? (
              <PublicQuote model={previewModel} imported />
            ) : lookup ? (
              <p className="text-sm" role="status">
                {preview?.failed
                  ? t('Could not read provider prices. Retry or enter your agreed rates.', '渠道报价读取失败。可重试或按协议填写采购成本。')
                  : previewModel
                    ? t('No complete provider quote. Enter the rates agreed with this provider.', '未查到完整的渠道报价。请按此渠道的价单填写采购成本。')
                    : t('No unique match for this version. Check the exact model before entering rates.', '无法唯一匹配这个版本，请核实型号后填写采购成本。')}
              </p>
            ) : verify.unpricedImport && (
              <p className="text-sm">
                {t(
                  'If no reliable quote is found, enter your cost before verification. The model stays off until confirmed.',
                  '找不到可靠报价时，模型保持未启用，待你填写成本后再验证。',
                )}
              </p>
            )}
            {!verify.unpricedImport && budgetFields(busy)}
            {!verify.unpricedImport && belowBound && !wrongUnit && (
              <p className="text-sm" role="status">
                {BigInt(minimumBudget) > 100000000n
                  ? t('This check exceeds the maximum verification budget. No request will be sent.', '本次验证超过允许的最高额度，不会发起调用。')
                  : t(`Choose a limit of at least ${probeCurrency} ${decimal(String(minimumBudget))}. No call has been made.`,
                    `验证上限至少需要 ${probeCurrency} ${decimal(String(minimumBudget))}，尚未发起调用。`)}
              </p>
            )}
            {verify.pricing_details?.currency && verify.pricing_details.currency !== probeCurrency && (
              <p className="text-sm text-amber-700 dark:text-amber-400">
                {t(
                  `Switch verification currency to ${verify.pricing_details.currency} to match this quote.`,
                  `请将验证币种改为报价币种 ${verify.pricing_details.currency}。`,
                )}
              </p>
            )}
            {error && (
              <p role="alert" className="text-sm text-destructive">
                {error}
              </p>
            )}
            <DialogFooter>
              <Button variant="outline" disabled={busy} onClick={() => setVerify(null)}>
                {t('Cancel', '取消')}
              </Button>
              {publicPrice?.bands.length ? (
                <Button disabled={busy} onClick={() => {
                  const quote = quoteFromPreview(publicPrice);
                  setVerify(null);
                  setEdit({model: {...verify, pricing_status:'verified_official',
                    pricing_details: {...quote, public_reference: quote,
                      openrouter: previewModel?.openrouter_text_price ? quoteFromPreview(previewModel.openrouter_text_price) : undefined,
                    },
                  }});
                }}>
                  {t('Review cost', '核对采购成本')}
                </Button>
              ) : lookup ? (
                <>
                  {preview?.failed && !lookingUp && (
                    <Button variant="outline" disabled={busy} onClick={() => setVerify({ ...lookup })}>
                      {t('Retry lookup', '重新查价')}
                    </Button>
                  )}
                  <Button disabled={busy} variant={lookingUp ? "outline" : "default"} onClick={() => {
                    setVerify(null);
                    setEdit({model: lookup, referenceOnly: previewModel?.openrouter_text_price ? previewModel : undefined});
                  }}>
                    {lookingUp ? t('Enter agreed rates now', '直接填协议价') : t('Enter cost', '填写成本')}
                  </Button>
                </>
              ) : (
              <Button disabled={busy || invalidLimit} onClick={() => void run()}>
                {verify.unpricedImport
                  ? t('Look up rates', '查找报价')
                  : t('Verify and publish', '验证并发布')}
              </Button>
              )}
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}
    </section>
  );
}
