import type { ProviderPriceEvidence } from '@niu-io/sdk/admin';
import { useProbeBudget, type ProbeLimit } from '@/features/providers/use-probe-budget';
import { useEffect, useState } from 'react';
import { IconChevronDown, IconRefresh } from '@tabler/icons-react';
import { ListRowsSkeleton } from '@/components/PageSkeletons';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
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
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useLocale } from '@/shell/ui-locale';
import {
  request,
  VendorRequestError,
  type ProviderCatalogModel,
  type ProviderConnection,
} from '@/features/providers/api';

import { extraMeters, requiresRequestPricing, type AdapterModelPrice } from './upstream-pricing';

import { RateDifference } from './RateDifference';

type Price = ProviderPriceEvidence['prices'][number];

// OpenRouter's advertised amounts are decimal USD per token. Shift the
// decimal point as text so even very small cache prices remain visible.
function perMillion(raw: unknown) {
  if (typeof raw !== 'string' || !/^\d+(?:\.\d+)?$/.test(raw)) return null;
  const [whole, part = ''] = raw.split('.');
  const units = BigInt(whole + part.slice(0, 6).padEnd(6, '0')).toString();
  const fraction = part.slice(6).replace(/0+$/, '');
  return fraction ? `${units}.${fraction}` : units;
}

function tokenPrices(p?: AdapterModelPrice) {
  const priceFor = (meter: string, condition = '') =>
    perMillion(
      p?.rates?.find(
        r => r.meter === meter && r.currency === 'USD' && r.unit === 'token' &&
          r.per_units === 1 && (r.condition ?? '') === condition,
      )?.amount,
    );
  return { priceFor, input: priceFor('input_tokens'), output: priceFor('output_tokens') };
}

function timedRates(price?: AdapterModelPrice) {
  return Array.isArray(price?.source_rules) && price.source_rules.some(rule =>
    rule && ['utc_days', 'utc_start', 'utc_end'].some(field => Object.hasOwn(rule, field)));
}

function clockTime(value: unknown) {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0 || value > 2400 || value % 100 > 59) return null;
  const clock = String(value).padStart(4, '0');
  return `${clock.slice(0, 2)}:${clock.slice(2)}`;
}

function RateConditions({ price }: { price: Price }) {
  const { t } = useLocale();
  if (!Array.isArray(price.source_rules) || !price.source_rules.length) return null;
  const days = new Map([
    ['monday', t('Mon','周一')], ['tuesday', t('Tue','周二')], ['wednesday', t('Wed','周三')],
    ['thursday', t('Thu','周四')], ['friday', t('Fri','周五')], ['saturday', t('Sat','周六')], ['sunday', t('Sun','周日')],
  ]);
  const groups = new Map<string, string[]>();
  let missing = false;
  for (const rule of price.source_rules) {
    if (!rule || typeof rule !== 'object') { missing = true; continue; }
    const labels: string[] = [];
    if (Number.isSafeInteger(rule.min_prompt_tokens)) {
      labels.push(t(`From ${rule.min_prompt_tokens} input tokens`, `输入 Token ≥ ${rule.min_prompt_tokens}`));
    }
    if (Array.isArray(rule.utc_days)) {
      const names = rule.utc_days.map((day: string) => days.get(day));
      if (!names.length || names.some((name: string | undefined) => !name)) { missing = true; continue; }
      const week = [...days.keys()].slice(0,5);
      labels.push(names.length === 5 && week.every(day=>rule.utc_days.includes(day))
        ? t('Mon–Fri', '周一至周五') : names.join(t(', ', '、')));
    }
    if (rule.utc_start != null || rule.utc_end != null) {
      const from = clockTime(rule.utc_start);
      const to = clockTime(rule.utc_end);
      if (!from || !to || from === to) { missing = true; continue; }
      labels.push(`${from}–${to < from ? t('next day ', '次日') : ''}${to}`);
    }
    const rates = [
      [t('Input','输入'), rule.prompt], [t('Output','输出'), rule.completion],
      [t('Cache read','缓存读'), rule.input_cache_read], [t('Cache write','缓存写'), rule.input_cache_write],
      [t('1h cache write','缓存写入 1 小时'), rule.input_cache_write_1h],
    ].flatMap(([label, value]) => {
      if (value == null) return [];
      const amount = perMillion(value);
      if (amount == null) { missing = true; return []; }
      return [`${label} ${amount}`];
    });
    if (rule.audio != null || rule.input_audio_cache != null || rule.image != null || rule.request != null) missing = true;
    if (!labels.length || !rates.length) { missing = true; continue; }
    const key = rates.join(' · ');
    groups.set(key, [...(groups.get(key) ?? []), labels.join(' ')]);
  }
  return (
    <div className="space-y-2 border-l-2 pl-2">
      {timedRates(price) && <p>{t('UTC schedule · check the time before pricing', '按 UTC 时段计费，请按实际时段核价')}</p>}
      {[...groups].map(([rates, labels]) => (
        <div key={rates}>
          <p>{labels.join(' / ')}</p>
          <p className="text-foreground">{rates}</p>
        </div>
      ))}
      {missing && <p>{t('Some fees or conditions are not shown. Check the provider rate card.', '部分费用或条件未列出，请核对渠道价单。')}</p>}
    </div>
  );
}

export function ExtraMeterNotice({price}: {price?: AdapterModelPrice | null}) {
  const { t } = useLocale();
  const meters = extraMeters(price);
  if (!meters.length) return null;
  const labels = new Map([
    ['image', t('image input', '图片输入')],
    ['image_output', t('image output', '图片输出')],
    ['audio', t('audio input', '音频输入')],
    ['audio_output', t('audio output', '音频输出')],
    ['input_audio_cache', t('audio cache', '音频缓存')],
    ['internal_reasoning', t('reasoning', '推理')],
    ['web_search', t('web search', '联网搜索')],
  ]);
  const names = [...new Set(meters.map(m => labels.get(m) ?? t('other charges', '其他费用')))].join(t(', ', '、'));
  return (
    <p className="text-xs text-muted-foreground">
      {t(`Excludes separate charges for ${names}.`, `未包含${names}的单独费用。`)}
    </p>
  );
}

export function RequestQuote({price}: {price: AdapterModelPrice}) {
  const {t} = useLocale();
  const {input, output} = tokenPrices(price);
  const fees = price.rates?.filter(rate =>
    (rate.meter === 'requests' || rate.meter === 'request_fee') &&
    (rate.unit === 'request' || rate.unit === 'song') &&
    rate.per_units === 1 && (!rate.condition || rate.condition === 'paid_standard') &&
    rate.currency === 'USD' && rate.amount && /^\d+(?:\.\d+)?$/.test(rate.amount) && /[1-9]/.test(rate.amount));
  const fee = fees?.length === 1 ? fees[0] : undefined;
  return (
    <div className="space-y-1 text-sm">
      <p className="font-medium">
        {fee ? fee.unit === 'song'
          ? t(`USD ${fee.amount} per song`, `每首歌曲 ${fee.amount} 美元`)
          : t(`USD ${fee.amount} per request`, `每次请求 ${fee.amount} 美元`)
          : t('Request fee requires review', '请求费待核实')}
      </p>
      {input && output && (input !== '0' || output !== '0') && (
        <p>{t('USD per million tokens', '美元／百万 Token')} · {t('Input', '输入')} {input} · {t('Output', '输出')} {output}</p>
      )}
      <p className="text-xs text-muted-foreground">{t('Fixed per-request fee; cannot auto-publish as token-only.', '含按次费用，暂不支持按纯 Token 自动发布。')}</p>
    </div>
  );
}

type Props = {
  initialQuery: string;
  requestedModel?: string;
  token: string;
  connections: ProviderConnection[];
  existing: { vendor_id: string; upstream_model: string }[];
  onManual: (id: string) => void;
  onClose: () => void;
  onAdd: (
    connection: ProviderConnection,
    models: string[],
    publish: boolean,
    limit: ProbeLimit,
    lookup: boolean,
  ) => Promise<void>;
};

export function AddChannelModels({
  initialQuery,
  requestedModel,
  token,
  connections,
  existing,
  onManual,
  onClose,
  onAdd,
}: Props) {
  const { t } = useLocale();
  const [requestKey, setRequestKey] = useState({ id: connections[0]?.id });
  const key = requestKey.id;
  const connection = connections.find((c) => c.id === key);
  const { budgetFields, probeCurrency, capNanos, resetBudget, reviewFirst, reviewNotice } = useProbeBudget(connection?.api_base);
  const [prices, setPrices] = useState<Map<string, Price>>(new Map());
  const [catalog, setCatalog] = useState<ProviderCatalogModel[] | null>(null);
  const [query, setQuery] = useState(initialQuery);
  const [selected, setSelected] = useState<string[]>(() => (requestedModel ? [requestedModel] : []));
  const [confirming, setConfirming] = useState(false);
  const [exact, setExact] = useState(requestedModel);
  const [error, setError] = useState('');
  const [catalogFailed, setCatalogFailed] = useState(false);
  const [publish, setPublish] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const controller = new AbortController();
    setCatalog(null);
    setCatalogFailed(false);
    setPrices(new Map());
    setError('');
    request<{ data: ProviderCatalogModel[]; pricing?: ProviderPriceEvidence | null }>(
      token,
      `/api/v1/admin/providers/connections/${encodeURIComponent(requestKey.id)}/catalog`,
      'GET',
      undefined,
      controller.signal,
    )
      .then(({ data, pricing }) => {
        if (controller.signal.aborted) return;
        const unique = new Map(data.filter((m) => m.id).map((m) => [m.id, m]));
        if (pricing?.source === 'https://openrouter.ai/api/v1/models' && pricing.basis === 'advertised') {
          setPrices(new Map(pricing.prices.map((price) => [price.model, price])));
        }
        setCatalog([...unique.values()]);
      })
      .catch(() => {
        if (!controller.signal.aborted) {
          setCatalogFailed(true);
          setCatalog([]);
          setError(
            t(
              'Cannot read this catalog. Retry without losing your selection.',
              '暂时无法读取上游目录。已保留当前选择，请重试。',
            ),
          );
        }
      });
    return () => controller.abort();
  }, [token, requestKey, t]);
  const added = new Set(existing.filter((m) => m.vendor_id === key).map((m) => m.upstream_model));
  const available = (catalog ?? []).filter((m) => !added.has(m.id));
  const changed = selected.some((id) => !available.some((model) => model.id === id));
  const visible = available.filter((m) =>
    exact
      ? m.id === exact
      : [m.name, m.id].some((v) => v?.toLowerCase().includes(query.trim().toLowerCase())),
  );
  const visibleIds = new Set(visible.map(m=>m.id));
  const hiddenSelectionCount = selected.filter(id=>!visibleIds.has(id)).length;
  const label = (c: ProviderConnection) =>
    [c.identity?.short_label || c.name, c.identity?.key_last4 ? `••••${c.identity.key_last4}` : '']
      .join(' ')
      .trim();
  function quote(id: string) {
    return <ChannelQuote model={available.find(m => m.id === id)} price={prices.get(id)} />;
  }
  const { currency: platform, failed: currencyFailed } = usePlatformCurrency();
  const selectedIds = new Set(selected);
  const selectedRows = available.filter(m => selectedIds.has(m.id));
  function reviewReason(m: ProviderCatalogModel) {
    const price = prices.get(m.id);
    const direct = m.public_text_price;
    if (/:batch$/i.test(m.id)) return t('Batch only · check the billing terms', '批处理型号，需单独核价');
    if (requiresRequestPricing(price)) return t('Review the request fee', '需核对按次计费');
    if (extraMeters(price).length) return t('Review additional fees', '需核对额外费用');
    if (timedRates(price)) return t('Review time bands', '需核对计费时段');
    if (price?.rates?.some(r => r.meter === 'cache_write_tokens' && r.condition === '1h')) {
      return t('Review cache duration', '需核对缓存时长');
    }
    if (!direct) {
      if (m.openrouter_text_price) return t('Reference only · confirm direct cost', '仅有参考价，需补直连成本');
      const { input, output } = tokenPrices(price);
      if (!input || !output) return t('Enter missing costs', '需补采购报价');
    } else if (!direct.bands.length) return t('Enter missing costs', '需补采购报价');
    if (currencyFailed || !platform) return t('Check settlement currency', '需确认结算币种');
    if ((direct?.currency ?? 'USD') !== platform) return t('Review currency conversion', '需核对币种换算');
    if (!direct && reviewFirst) return t('Check the verification currency', '需核对验证币种');
    return '';
  }
  const reasons = new Map(available.map(m => [m.id, reviewReason(m)]));
  const selectedReasons = selectedRows.map(m => reasons.get(m.id) ?? '');
  const sharedReason = selectedReasons.length > 0 && selectedReasons[0] !== '' && selectedReasons.every(r => r === selectedReasons[0])
    ? selectedReasons[0]
    : '';
  const needsReview = selectedRows.filter(m => reasons.get(m.id)).length;
  const priced = selectedRows.length - needsReview;
  const wrongBudget = selectedRows.some(m => (m.public_text_price?.currency ?? 'USD') !== probeCurrency);
  const [review, setReview] = useState(false);
  const picking = !exact && !confirming;
  const lookup = review || needsReview > 0;
  // Removing the last exception must never turn a free review into a paid submission.
  useEffect(() => {
    if (!picking && needsReview > 0) setReview(true);
  }, [picking, needsReview]);
  async function save() {
    if (changed || !connection || busy || !selected.length || !catalog || (!lookup && wrongBudget)) return;
    setBusy(true);
    setError('');
    try {
      await onAdd(connection, selected, !lookup && publish, { probeCurrency, capNanos: lookup ? 0 : capNanos }, lookup);
    } catch (e) {
      setError(
        e instanceof VendorRequestError
          ? e.message
          : t('Could not start verification. Refresh and check the key.', '无法开始验证，请刷新并检查密钥。'),
      );
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent className="sm:max-w-xl max-h-[92dvh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>
            {picking ? t('Add models', '添加模型') : t('Review models and prices', '核对模型与报价')}
          </DialogTitle>
          <DialogDescription>
            {!picking && connection
              ? [(connection.provider ?? connection.supplier)?.name, label(connection)].join(' · ')
              : t(
                  'Choose models from this key’s catalog.',
                  '从当前密钥的上游目录中选择模型。',
                )}
          </DialogDescription>
        </DialogHeader>
        {confirming && !exact ? (
          <div className="flex flex-wrap items-center justify-between gap-2 border-b pb-2 text-sm">
            <span role="status">{t(`${selected.length} selected`, `已选 ${selected.length} 个`)}
              {!changed && selected.length > 1 && t(` · ${priced} priced · ${needsReview} to review`, ` · ${priced} 个可按报价验证 · ${needsReview} 个待核价`)}</span>
            <Button size="sm" variant="link" disabled={busy} onClick={()=>setConfirming(false)}>{t('Change selection','修改选择')}</Button>
          </div>
        ) : exact ? (
          <section className="space-y-2">
            <h3 className="break-all font-semibold">{exact}</h3>
            {!catalog ? (
              <ListRowsSkeleton rows={2} label={t('Checking availability…', '正在检查该密钥能否访问此模型…')} />
            ) : changed && !error ? (
              <p role="alert">
                {t('Already added or no longer listed.', '模型已添加或已下架，请重新选择。')}
              </p>
            ) : null}
            <Button
              size="sm"
              variant="link"
              className="px-0"
              disabled={busy}
              onClick={() => {
                setExact(undefined);
                setQuery(catalogFailed ? exact : '');
                if (changed && catalog && !catalogFailed) setSelected([]);
              }}
            >
              {t('Choose other models', '重新选择模型')}
            </Button>
          </section>
        ) : (
          <>
            <div className="flex items-center justify-between gap-2">
              {connections.length > 1 ? (
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button variant="outline" disabled={busy || !!selected.length} size="sm">
                      {connection && label(connection)}
                      <IconChevronDown size={14} />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent>
                    <DropdownMenuRadioGroup
                      value={key}
                      onValueChange={(v) => {
                        if (v !== key) {
                          setCatalog(null);
                          setPrices(new Map());
                          resetBudget();
                          setRequestKey({ id: v });
                          setSelected([]);
                          setReview(false);
                          setPublish(false);
                          setExact(undefined);
                          setQuery('');
                        }
                      }}
                    >
                      {connections.map((c) => (
                        <DropdownMenuRadioItem key={c.id} value={c.id}>
                          {label(c)}
                        </DropdownMenuRadioItem>
                      ))}
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              ) : (
                <span className="text-sm">{connection && label(connection)}</span>
              )}
              {!catalogFailed && <Button
                size="sm"
                variant="ghost"
                disabled={busy || !catalog}
                onClick={() => setRequestKey({ id: key })}
              >
                <IconRefresh size={15} />
                {t('Refresh catalog', '刷新目录')}
              </Button>}
            </div>
            <div className="space-y-2">
              <Input
                type="search"
                autoFocus
                value={query}
                aria-label={t('Search upstream models', '搜索上游模型')}
                placeholder={t('Search by model name or ID', '搜索模型名称或 ID')}
                onChange={(e) => {
                  setExact(undefined);
                  setQuery(e.target.value);
                }}
              />
              {catalog && (
                <p role="status" className="text-xs text-muted-foreground tabular-nums">
                  {t(
                    `${catalog.length} in catalog · ${available.length} available to add · ${selected.length} selected`,
                    `上游 ${catalog.length} 个 · 可添加 ${available.length} 个 · 已选 ${selected.length} 个`,
                  )}
                  {selected.length >= 450 && ` · ${t('Max 500 per batch', '单批最多 500 个')}`}
                </p>
              )}
              <div className="max-h-[41dvh] overflow-y-auto divide-y border-y">
                {!catalog && (
                  <ListRowsSkeleton rows={5} label={t('Reading model catalog…', '正在读取上游目录…')} className="py-2" />
                )}
                {visible.map((m) => (
                  <Label key={m.id} className="flex cursor-pointer items-center gap-3 py-3 px-1">
                    <Checkbox
                      disabled={busy || (!selected.includes(m.id) && selected.length >= 500)}
                      checked={selected.includes(m.id)}
                      onCheckedChange={(v) =>
                        setSelected((ids) => (v === true ? [...ids, m.id] : ids.filter((id) => id !== m.id)))
                      }
                    />
                    <span className="min-w-0 break-all">
                      {m.name || m.id}
                      {m.name && m.name !== m.id && (
                        <span className="block text-xs text-muted-foreground">{m.id}</span>
                      )}
                      {reasons.get(m.id) && <span className="mt-1 block text-xs text-amber-800 dark:text-amber-300">{reasons.get(m.id)}</span>}
                    </span>
                  </Label>
                ))}
                {catalog && !error && !visible.length && (
                  <p className="py-4 text-sm">
                    {query
                      ? t('No matching models to add.', '没有匹配的可添加模型。')
                      : t('No new models in this catalog.', '当前目录没有可新增的模型。')}
                  </p>
                )}
              </div>
            </div>
          </>
        )}
        {changed && catalog && !exact && !error && (
          <p role="alert" className="text-sm text-destructive">
            {t(
              'The catalog changed. Remove unavailable selections to continue.',
              '目录有变动，请移除已添加或已下架的选项后继续。',
            )}
          </p>
        )}
        {picking && selected.length > 0 && connections.length > 1 && (
          <p className="text-xs text-muted-foreground">{t('Clear the selection to change keys.', '更换密钥前请先清空选择。')}</p>
        )}
        {picking && selected.length > 0 && (
          <div className="flex items-center justify-between gap-2 text-xs">
            <span>{hiddenSelectionCount > 0 && t(`${hiddenSelectionCount} selected outside this search`, `其中 ${hiddenSelectionCount} 个不在当前搜索结果中`)}</span>
            <Button size="sm" variant="ghost" onClick={()=>setSelected([])}>{t('Clear selection','清空选择')}</Button>
          </div>
        )}
        {!picking && catalog && selected.length > 0 && (!exact || !changed) && (
          <div className="space-y-2">
            {sharedReason && (
              <p className="text-xs font-medium text-amber-800 dark:text-amber-300" role="status">
                {sharedReason}
              </p>
            )}
            <div className="max-h-[38dvh] divide-y overflow-y-auto">
              {selected.map((id) => (
                <div key={id} className="py-1.5">
                  {!exact && (
                    <div className="flex items-center justify-between gap-2">
                      <span className="break-all text-sm">{id}</span>
                      <Button
                        variant="ghost"
                        size="sm"
                        disabled={busy}
                        aria-label={t('Remove ', '移除 ') + id}
                        onClick={() => {if (selected.length === 1) setConfirming(false);setSelected((ids) => ids.filter((v) => v !== id));}}
                      >
                        {t('Remove', '移除')}
                      </Button>
                    </div>
                  )}
                  {available.some((m) => m.id === id) ? (
                    <>
                      {!sharedReason && reasons.get(id) && <p className="mb-1 text-xs font-medium text-amber-800 dark:text-amber-300">{reasons.get(id)}</p>}
                      {quote(id)}
                    </>
                  ) : (
                    <p className="text-destructive">{t('No longer available to add', '已添加或已下架')}</p>
                  )}
                </div>
              ))}
            </div>
          </div>
        )}
        {!picking && !changed && catalog && <div className="space-y-2.5 border-t border-border/60 pt-3 text-sm">
          {!needsReview && (
            <Label className="cursor-pointer items-center gap-2 text-xs font-normal">
              <Checkbox checked={review} disabled={busy} onCheckedChange={value => setReview(value === true)} />
              {t('Import free without verifying (set discount or review cost later)', '先免费导入，调整折扣或单价后再验证')}
            </Label>
          )}

          {lookup ? (
            <p className="text-xs text-muted-foreground">
              {(!platform || currencyFailed) ? reviewNotice : needsReview
                ? t(
                    `${needsReview} of ${selected.length} selected need pricing review, so all will import free first (no calls or prices published).`,
                    `已选 ${selected.length} 个中有 ${needsReview} 个待核价，将全部先免费导入（不发起调用、不发布售价）。`,
                  )
                : t('Free import — adjust discounts or rates before verifying.', '免费导入，调整折扣或单价后再验证。')}
            </p>
          ) : <>
            {selected.length > 1 && (
              <p className="text-xs text-muted-foreground">
                {t('Cap is shared across selected models.', '验证上限由所选模型共用。')}
              </p>
            )}
            {budgetFields(busy)}
            {!lookup && wrongBudget && <p role="alert" className="text-xs text-destructive">{t('Switch to the quote currency to verify.', '请选择与渠道报价一致的验证币种。')}</p>}
            <Label className="cursor-pointer items-center gap-2 text-xs font-normal">
              <Checkbox checked={publish} disabled={busy} onCheckedChange={(v) => setPublish(v === true)} />
              {t('Fill missing selling prices at verified cost (0% margin)', '验证通过后按成本补齐缺失售价（0% 加价）')}
            </Label>
          </>}
        </div>}

        {error && (
          <p className="text-sm text-destructive" role="alert">
            {error}
          </p>
        )}
        <DialogFooter>
          {picking && (
            <Button
              size="sm"
              variant="ghost"
              className="sm:mr-auto"
              disabled={busy || !connection}
              onClick={() => onManual(key)}
            >
              {t('Enter model ID', '手动填写模型 ID')}
            </Button>
          )}
          <Button variant="outline" disabled={busy} onClick={onClose}>
            {requestedModel ? t('Back', '返回') : t('Cancel', '取消')}
          </Button>
          {catalogFailed ? (
            <Button disabled={busy || !connection} onClick={() => setRequestKey({ id: key })}>
              <IconRefresh size={15} />
              {t('Retry catalog', '重试读取目录')}
            </Button>
          ) : picking ? <Button disabled={!catalog || !selected.length || busy} onClick={()=>setConfirming(true)}>
            {selected.length ? t(`Review prices (${selected.length})`, `核对报价（${selected.length}）`) : t('Review prices','核对报价')}
          </Button> : <Button
            disabled={changed || !connection || busy || !catalog || !selected.length || (!lookup && wrongBudget)}
            onClick={() => void save()}
          >
            {lookup ? t('Import and review prices', '导入并核价') : publish ? t('Verify and publish at cost', '验证并按成本发布') : t('Add and verify', '添加并验证')}
          </Button>}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function PublicQuote({ model, imported = false }: { model: ProviderCatalogModel; imported?: boolean }) {
  const { t } = useLocale();
  const direct = model.public_text_price?.bands.length ? model.public_text_price : undefined;
  const router = model.openrouter_text_price;
  function bands(list: NonNullable<ProviderCatalogModel['public_text_price']>, reference: boolean) {
      const amount = (n: string) => {
        const v = n.padStart(10, '0');
        return `${v.slice(0, -9)}.${v.slice(-9)}`.replace(/0+$/, '').replace(/\.$/, '');
      };
      return (
        <div className="space-y-1 text-xs text-muted-foreground">
          <p>
            <a href={list.source} target="_blank" rel="noopener noreferrer" className="underline">
              {reference ? t('OpenRouter reference only', 'OpenRouter 参考价，不作为采购成本') : t('Official text rates', '官方文本报价')}
            </a>
            {' · '}{list.currency} / {t('1M tokens before discounts', '百万 Token，折扣前')}
          </p>
          {list.effective_until_epoch != null && (
            <p>
              {t('Scheduled price change on ', '预计调价日期 ')}
              {new Date(list.effective_until_epoch * 1000).toISOString().slice(0, 10)} UTC
            </p>
          )}
          {list.bands.map((band) => (
            <p className="font-medium text-foreground" key={band.minimum_input_tokens}>
              {band.minimum_input_tokens !== '0' && (
                <>{t('Input tokens ≥ ', '输入 Token ≥ ')}{band.minimum_input_tokens} · </>
              )}
              {t('Input', '输入')} {amount(band.prompt_rate)} · {t('Output', '输出')} {amount(band.completion_rate)}
              {band.cached_prompt_rate != null && ` · ${t('Cache read', '缓存读')} ${amount(band.cached_prompt_rate)}`}
              {band.cache_write_prompt_rate != null && ` · ${list.write_ceiling ? t('Cache write up to', '缓存写最高') : t('Cache write', '缓存写')} ${amount(band.cache_write_prompt_rate)}`}
              {band.reasoning_completion_rate != null && ` · ${t('Reasoning', '推理输出')} ${amount(band.reasoning_completion_rate)}`}
            </p>
          ))}
        </div>
      );
  }
  return (
    <div className="space-y-2">
      {direct ? bands(direct, false) : (
        <p className="text-sm">{imported
          ? t('No complete provider quote. Enter the rates agreed with this provider.', '未查到完整的渠道报价。请按此渠道的价单填写采购成本。')
          : t('Missing provider price. Import to enter your agreed rates.', '渠道报价不完整，导入后可填协议价。')}</p>
      )}
      {router && bands(router, true)}
      {direct && router && direct.currency === router.currency && (
        <RateDifference costs={direct.bands} other={router.bands} currency={direct.currency}
          published skipWrite={direct.write_ceiling || router.write_ceiling} />
      )}
      {direct && router && direct.currency !== router.currency && (
        <p className="text-xs text-muted-foreground">{t('Different currencies. No automatic conversion.', '币种不同，未自动换算。')}</p>
      )}
    </div>
  );
}

export function ChannelQuote({model,price:p}: {model?: ProviderCatalogModel; price?: Price}) {
  const { t } = useLocale();
    if (model && (model.public_text_price || model.openrouter_text_price)) return <PublicQuote model={model} />;

    if (p && requiresRequestPricing(p)) return <RequestQuote price={p} />;
    const {priceFor, input, output} = tokenPrices(p);
    if (!p || !input || !output)
      return (
        <p className="text-xs text-muted-foreground">
          {t('No preview. Costs must be confirmed before publication.', '暂无预览，核实成本后才能发布。')}
        </p>
      );
    const read = priceFor('cached_input_tokens'),
      write = priceFor('cache_write_tokens'),
      hourly = priceFor('cache_write_tokens', '1h');
    return (
      <div className="space-y-1 text-xs text-muted-foreground">
        <p>{t('OpenRouter base rates · USD per million tokens', 'OpenRouter 基础报价 · 美元／百万 Token')}</p>
        <p className="font-medium text-foreground">
          {t('Input', '输入')} {input} · {t('Output', '输出')} {output}
          {read && ` · ${t('Cache read', '缓存读')} ${read}`}
          {write && ` · ${t('Cache write', '缓存写')} ${write}`}
          {hourly && ` · ${t('1h cache write', '缓存写入 1 小时')} ${hourly}`}
        </p>
        {hourly && <p>{t('Cache writes depend on retention time. Check the applicable cost before publishing.', '缓存写入按保存时长计费，发布前请核对适用成本。')}</p>}
        <RateConditions price={p} />
        <ExtraMeterNotice price={p} />
      </div>
    );
  }
