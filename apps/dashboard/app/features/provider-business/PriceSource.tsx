import { useEffect, useRef, useState } from 'react';
import { Check, ChevronDown } from 'lucide-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import {
  DropdownMenu,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuItem,
} from '@/components/ui/dropdown-menu';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { request } from '@/features/providers/api';
import { useLocale } from '@/shell/ui-locale';
import { decimal } from './RateDifference';

import type { ProviderPriceSource as Result, ReferenceRate as Rate } from '@niu-io/sdk/admin';
type Source = NonNullable<Result['data']>;
type Snapshot = Source['quotes'][string];
type Rule = Source['adjustments'][string];
type Props = { token: string; providerId: string };
const google = 'https://aistudio.google.com/docs/pricing';
function publicUrl(link: string, kind: 'api' | 'doc') {
  try {
    const u = new URL(link);
    return (
      u.protocol === 'https:' &&
      !u.username &&
      !u.password &&
      !u.port &&
      !u.search &&
      !/\s/.test(link) &&
      link.length <= 2048 &&
      (!u.hash ||
        (kind === 'doc' && link.startsWith(`${google}#`) && /^#[a-zA-Z0-9_.-]{1,128}$/.test(u.hash)))
    );
  } catch {
    return false;
  }
}
const endpoint = (id: string) => `/api/v1/admin/providers/${encodeURIComponent(id)}/prices`;
function discounted(amount: string, bps: number) {
  const [whole, fraction = ''] = amount.split('.');
  return decimal(((BigInt(whole + fraction.padEnd(9, '0')) * BigInt(bps) + 9999n) / 10000n).toString());
}

const MULTIMODAL_MODEL_RE =
  /transcribe|live|audio|image|banana|tts|speech|video|realtime|whisper|sora|veo|imagen|seedance|hailuo|flux|dall-?e/i;
const MULTIMODAL_METER_RE = /(?:^|_)(?:image|audio|video|speech)(?:$|_)/i;
const MULTIMODAL_UNIT_RE = /\b(?:image|second|minute|hour|video|frame|character)s?\b/i;
const REQUEST_FEE_METER_RE = /^(?:requests?|request_fee)$/i;
const ZERO_AMOUNT_RE = /^0+(?:\.0+)?$/;

function fixedRate(rate: Omit<Rate, 'paragraph'>, rule?: Rule) {
  return rule?.fixed.find(
    (r) =>
      r.tier === rate.tier &&
      r.unit === rate.unit &&
      r.meter === rate.meter &&
      r.condition === rate.condition,
  )?.amount;
}
export function currentRule(source: Source, id: string) {
  const rule = Object.hasOwn(source.adjustments ?? {}, id) ? source.adjustments[id] : undefined;
  return (rule?.currency ?? 'USD') === (source.quotes[id]?.currency ?? 'USD') ? rule : undefined;
}
export function hasStaleOverride(source: Source, snapshot: Snapshot, id: string): boolean {
  const rule = Object.hasOwn(source.adjustments ?? {}, id) ? source.adjustments[id] : undefined;
  if (!rule) return false;
  if ((rule.currency ?? 'USD') !== (snapshot.currency ?? 'USD')) return true;
  return rule.fixed.some(
    (f) => !snapshot.quote.rates.some((r) => fixedRate(r, { bps: null, fixed: [f] }) !== undefined),
  );
}
export function hasRequestFeeRate(snapshot: Snapshot): boolean {
  return snapshot.quote.rates.some(
    (r) =>
      (REQUEST_FEE_METER_RE.test(r.meter) || /\brequest\b/i.test(r.unit)) &&
      !ZERO_AMOUNT_RE.test(r.amount.trim()),
  );
}
export function isMultimodalQuote(id: string, snapshot: Snapshot, alias?: string): boolean {
  if (snapshot.quote.images.length > 0) return true;
  if (MULTIMODAL_MODEL_RE.test(id) || (alias ? MULTIMODAL_MODEL_RE.test(alias) : false)) return true;
  return snapshot.quote.rates.some(
    (r) => MULTIMODAL_METER_RE.test(r.meter) || MULTIMODAL_UNIT_RE.test(r.unit),
  );
}
export function cost(rate: Rate, source: Source, id: string) {
  const rule = currentRule(source, id);
  return fixedRate(rate, rule) ?? discounted(rate.amount, rule?.bps ?? source.bps);
}
function Review({ snapshot, source }: { snapshot: Snapshot; source: Source }) {
  const { t } = useLocale();
  const { rates, images, model } = snapshot.quote;
  const rule = currentRule(source, model);
  const bps = rule?.bps ?? source.bps;
  const imageRates = rates.filter(
    (r) => r.meter === 'image_output' && r.unit === '1M tokens' && r.tier === 'Standard',
  );
  const names: Record<string, string> = {
    input: t('Input', '输入'),
    text_output: t('Text output', '文本输出'),
    image_output: t('Image output', '图片输出'),
  };
  return (
    <div className="min-w-0 space-y-3 text-sm">
      <div className="grid grid-cols-[1fr_auto_auto] items-baseline gap-x-3 gap-y-2 tabular-nums">
        <span className="text-muted-foreground">{snapshot.currency ?? 'USD'}</span>
        <span>{t('List', '公开价')}</span>
        <span>{bps / 100}%</span>
        {rates.map((r) => (
          <div className="contents" key={JSON.stringify(r)}>
            <div className="min-w-0 break-words">
              {r.tier} · {names[r.meter] ?? r.meter}
              <p className="text-xs text-muted-foreground">
                {[r.unit, r.condition].filter(Boolean).join(' · ')}
              </p>
            </div>
            <span className="text-right">{r.amount}</span>
            <span className="text-right font-medium">
              {fixedRate(r, rule) && (
                <span className="mr-1 text-xs text-muted-foreground">{t('Fixed', '固定')}</span>
              )}
              {cost(r, source, model)}
            </span>
          </div>
        ))}
      </div>
      {hasStaleOverride(source, snapshot, model) && (
        <p role="alert" className="text-sm text-destructive">
          {t(
            'Some fixed prices or currencies no longer match the current quote. Review before use.',
            '部分固定价或币种与最新计费项不匹配，请重新核对后再使用。',
          )}
        </p>
      )}
      {images.length > 0 && (
        <p className="text-xs text-muted-foreground">
          {t('Tokens per image', '每张图片 Token 数')} ·{' '}
          {images.map((i) => `${i.resolution} × ${i.tokens}`).join(' / ')}
          {imageRates.length === 1 && (snapshot.currency ?? 'USD') === 'USD' && (
            <span className="mt-1 block">
              {t('Estimated Standard image output only', '仅预估标准图片输出费用')} ·{' '}
              {images
                .map((i) => {
                  const [whole, fraction = ''] = cost(imageRates[0], source, model).split('.');
                  const nanos =
                    (BigInt(whole + fraction.padEnd(9, '0')) * BigInt(i.tokens) + 999999n) / 1000000n;
                  return `${i.resolution} $${decimal(nanos.toString())}`;
                })
                .join(' / ')}
            </span>
          )}
        </p>
      )}
      <details>
        <summary className="cursor-pointer text-xs">
          {t('Source evidence and conditions', '报价依据与适用条件')}
        </summary>
        <div className="mt-2 space-y-2 break-words text-xs text-muted-foreground">
          {snapshot.paragraphs
            .filter(
              (p) =>
                snapshot.currency || p.includes('$') || p.includes('SVG_LAYERING') || p.includes('requests'),
            )
            .map((p, i) => (
              <p key={JSON.stringify([p,i])}>{p}</p>
            ))}
          <a className="underline" target="_blank" rel="noreferrer" href={snapshot.source}>
            {t('View source', '查看报价来源')}
          </a>{' '}
          · {snapshot.extractor}
        </div>
      </details>
    </div>
  );
}

export function PriceReference({
  token,
  providerId,
  model,
  modelAlias,
  apply,
  showMissing,
}: {
  model: string;
  modelAlias?: string;
  showMissing?: boolean;
  apply?: (input: string, output: string, cache?: string) => void;
} & Props) {
  const { t } = useLocale();
  const [source, setSource] = useState<Source | null>(null);
  useEffect(() => {
    const c = new AbortController();
    void request<Result>(token, endpoint(providerId), 'GET', undefined, c.signal)
      .then((r) => {
        if (!c.signal.aborted) setSource(r.data);
      })
      .catch(() => { if (!c.signal.aborted) setSource(null); });
    return () => c.abort();
  }, [providerId, token]);
  const id = model.replace(/^models\//, '');
  const snapshot = source && Object.hasOwn(source.quotes, id) ? source.quotes[id] : null;
  if (!source || !snapshot)
    return showMissing ? (
      <p className="text-sm text-muted-foreground">
        {t(
          'Check the price source in Provider settings for this exact model.',
          '请在供应商设置中核对此型号的价格来源。',
        )}
      </p>
    ) : null;
  const rates = snapshot.quote.rates.filter((r) => r.tier === 'Standard');
  const input = rates.find((r) => r.meter === 'input');
  const output = rates.find((r) => r.meter === 'text_output');
  const cache = rates.find((r) => ['cache', 'context_caching', 'cached_input'].includes(r.meter));
  const staleOverride = hasStaleOverride(source, snapshot, id);
  const requestFee = hasRequestFeeRate(snapshot);
  const multimodal = isMultimodalQuote(id, snapshot, modelAlias);
  const compatible =
    !snapshot.incomplete &&
    !staleOverride &&
    !requestFee &&
    !multimodal &&
    (snapshot.currency ?? 'USD') === 'USD' &&
    rates.length > 0 &&
    rates.every(
      (r) =>
        r.unit === '1M tokens' &&
        ((r === input && !r.condition) ||
          (r === output && /^(including thinking tokens)?$/i.test(r.condition)) ||
          (r === cache && (!r.condition || r.condition.startsWith('Implicit caching only')))),
    );
  const stale = source.failures.includes(id) || !['ready', 'partial'].includes(source.status);
  return (
    <div className="min-w-0 space-y-2 rounded-lg border p-3">
      <p className="text-sm font-medium">{t('Public reference price', '公开参考价')}</p>
      <Review snapshot={snapshot} source={source} />
      {stale ? (
        <p className="text-sm">{t('Previous quote. Sync before using.', '上次报价，请同步后再使用。')}</p>
      ) : staleOverride ? (
        <p role="alert" className="text-xs text-destructive">
          {t(
            'Fixed price overrides no longer match this quote. Update them in Provider settings before filling.',
            '固定价覆盖已与最新报价不匹配，请先在供应商设置中更新后再填入。',
          )}
        </p>
      ) : requestFee ? (
        <p className="text-xs text-muted-foreground">
          {t(
            'This quote includes a per-request fee. Review and enter rates manually.',
            '该报价包含按次请求费，请核对后手动填写。',
          )}
        </p>
      ) : apply && input && output && compatible ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() =>
            apply(
              cost(input, source, id),
              cost(output, source, id),
              cache ? cost(cache, source, id) : undefined,
            )
          }
        >
          {t('Fill draft at this percentage', '按此比例填入草稿')}
        </Button>
      ) : (
        <p className="text-xs text-muted-foreground">
          {t(
            'Check each meter separately. Image, audio, video or conditional rates cannot be auto-filled.',
            '请逐项核对，多模态或带条件的报价不支持自动填入。',
          )}
        </p>
      )}
    </div>
  );
}

const POLL_RETRY_DELAYS_MS = [4000, 8000, 15000] as const;

export default function PriceSource({ token, providerId }: Props) {
  const { t } = useLocale();
  const [result, setResult] = useState<Result>();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [pollState, setPollState] = useState<'idle' | 'retrying' | 'paused'>('idle');
  const [reload, setReload] = useState(0);
  const [kind, setKind] = useState<'api' | 'doc'>('api');
  const [link, setLink] = useState('');
  const [daily, setDaily] = useState(false);
  const [percent, setPercent] = useState('100');
  const [selected, setSelected] = useState<Snapshot | null>(null);
  const [amounts, setAmounts] = useState<string[]>([]);
  function editModel(snapshot: Snapshot) {
    const rule = result?.data ? currentRule(result.data, snapshot.quote.model) : undefined;
    setAmounts(snapshot.quote.rates.map((r) => fixedRate(r, rule) ?? ''));
    setPercent(rule?.bps ? String(rule.bps / 100) : '');
    setError(false);
    setSelected(snapshot);
  }
  const [query, setQuery] = useState(() =>
    typeof window === 'undefined' ? '' : (new URLSearchParams(window.location.search).get('price') ?? ''),
  );
  const data = result?.data;
  const pending = data?.status === 'queued' || data?.status === 'running';
  const statusRef = useRef<Source['status'] | undefined>(data?.status);
  statusRef.current = data?.status;
  useEffect(() => {
    const c = new AbortController();
    setPollState('idle');
    if (reload) setError(false);
    let timer: number | undefined;
    let activePending = statusRef.current === 'queued' || statusRef.current === 'running';
    let retryCount = 0;
    async function read() {
      try {
        const r = await request<Result>(token, endpoint(providerId), 'GET', undefined, c.signal);
        if (c.signal.aborted) return;
        retryCount = 0;
        setPollState('idle');
        setError(false);
        setResult(r);
        statusRef.current = r.data?.status;
        activePending = r.data?.status === 'queued' || r.data?.status === 'running';
        if (activePending) timer = window.setTimeout(read, 4000);
      } catch {
        if (c.signal.aborted) return;
        if (activePending) {
          if (retryCount < POLL_RETRY_DELAYS_MS.length) {
            const delay = POLL_RETRY_DELAYS_MS[retryCount];
            retryCount += 1;
            setPollState('retrying');
            timer = window.setTimeout(read, delay);
          } else {
            setPollState('paused');
          }
        } else {
          setError(true);
        }
      }
    }
    void read();
    return () => {
      c.abort();
      window.clearTimeout(timer);
    };
  }, [providerId, token, reload]);
  const bps = Math.round(Number(percent) * 100);
  const valid = /^\d{1,3}(\.\d{1,2})?$/.test(percent) && bps > 0 && bps <= 10000 && publicUrl(link, kind);
  const needsKey = (type: string, location: string) =>
    type === 'doc' && !result?.native_documents?.includes(location) && !result?.configured;
  const noKey = needsKey(kind, link);
  async function saveModel() {
    if (!selected || !data) return;
    setBusy(true);
    setError(false);
    try {
      const next = await request<Result>(token, endpoint(providerId), 'POST', {
        revision: data.revision,
        model: selected.quote.model,
        digest: selected.digest,
        bps: percent ? bps : null,
        amounts: amounts.map((a) => a || null),
      });
      setResult(next);
      setSelected(null);
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }
  async function save(sync: boolean) {
    setBusy(true);
    setError(false);
    try {
      const next = await request<Result>(token, endpoint(providerId), 'POST', {
        kind: open ? kind : data?.kind,
        url: open ? link : data?.url,
        daily: open ? daily : data?.daily,
        bps: open ? bps : data?.bps,
        revision: data?.revision ?? 0,
        sync,
      });
      statusRef.current = next.data?.status;
      setResult(next);
      setPollState('idle');
      if (open && link !== data?.url) setQuery('');
      setOpen(false);
      setReload((v) => v + 1);
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }
  const quotes = Object.values(data?.quotes ?? {});
  const matches = quotes.filter(
    (q) => quotes.length === 1 || q.quote.model.toLowerCase().includes(query.trim().toLowerCase()),
  );
  const message = (
    <p role="alert" className="text-sm text-destructive">
      {t('Unable to update prices. Refresh and check the source.', '报价更新失败，请刷新并检查来源。')}
    </p>
  );
  return (
    <section className="min-w-0 space-y-3 border-t pt-5" aria-label={t('Public prices', '公开报价')}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-sm font-medium">{t('Public prices', '公开报价')}</h2>
        <div className="flex flex-wrap gap-2">
          {data && (
            <Button
              variant="outline"
              size="sm"
              disabled={pending || busy || needsKey(data.kind, data.url)}
              onClick={() => void save(true)}
            >
              {pending ? t('Syncing…', '同步中…') : t('Sync now', '立即同步')}
            </Button>
          )}
          <Button
            size="sm"
            variant="outline"
            disabled={pending || busy || !result}
            onClick={() => {
              setError(false);
              setKind(data?.kind ?? result?.suggested?.kind ?? 'api');
              setLink(data?.url ?? result?.suggested?.url ?? '');
              setPercent(String((data?.bps ?? 10000) / 100));
              setDaily(data?.daily ?? false);
              setOpen(true);
            }}
          >
            {data ? t('Edit source', '编辑来源') : t('Add price source', '添加价格来源')}
          </Button>
        </div>
      </div>
      {pollState !== 'idle' && pending && !open && !selected && (
        <Alert variant={pollState === 'paused' ? 'destructive' : 'default'}>
          <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
            <span>
              {pollState === 'retrying'
                ? t(
                    'Status check interrupted. Retrying automatically…',
                    '同步状态检查中断，正在自动重试…',
                  )
                : t(
                    'Automatic status checks paused after repeated errors. Sync may still be running.',
                    '多次检查状态失败，已暂停自动轮询。同步可能仍在进行中。',
                  )}
            </span>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => {
                setPollState('idle');
                setReload((v) => v + 1);
              }}
            >
              {pollState === 'paused' ? t('Resume checking', '恢复检查') : t('Check now', '立即检查')}
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {error && !open && !selected && (
        <div className="space-y-2">
          {message}
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              setError(false);
              setReload((v) => v + 1);
            }}
          >
            {t('Refresh', '刷新')}
          </Button>
        </div>
      )}
      {data && needsKey(data.kind, data.url) && (
        <p className="text-sm">
          {t('Configure the platform extraction key to sync prices.', '请配置平台提取密钥后再同步。')}
        </p>
      )}
      <p className="text-sm text-muted-foreground">
        {t(
          'Reference prices are for review. Syncing preserves purchase costs and selling prices.',
          '公开报价仅供核对，同步保留已有采购成本和售价。',
        )}
      </p>
      {data && (
        <>
          <p className="break-all text-sm">
            {data.kind === 'api' ? 'API' : t('Document', '文档')} ·{' '}
            <a href={data.url} className="underline" target="_blank" rel="noreferrer">
              {data.url}
            </a>
          </p>
          <p className="text-sm">
            {data.daily ? t('Daily', '每日同步') : t('Manual', '手动同步')} ·{' '}
            {t('Purchase percentage', '采购比例')} {data.bps / 100}% · {t('Models', '模型数')} {quotes.length}{' '}
            {data.checked && ` · ${new Date(data.checked).toLocaleString()}`}
          </p>
          {data.status === 'idle' && (
            <p role="status">
              {t(
                'Sync to review the selected source. Previous prices cannot be applied.',
                '请同步所选来源。旧报价暂不可用。',
              )}
            </p>
          )}
          {data.status === 'failed' && (
            <p role="alert" className="text-sm text-destructive">
              {(
                {
                  ratios: t(
                    'The feed only supplies multipliers. Provide a monetary price list.',
                    '来源仅提供倍率，请改用有明确金额的价目表。',
                  ),
                  currency: t('The currency is missing or ambiguous.', '报价缺少明确的币种。'),
                  destination: t(
                    'Cannot connect to this public address. Check the host and DNS.',
                    '无法连接此公开地址，请检查域名和 DNS。',
                  ),
                  unreadable: t(
                    'Use a direct public link without login or redirects.',
                    '请使用无需登录、不跳转的公开直链。',
                  ),
                  key: t('Document extraction needs a platform key.', '文档提取需要平台密钥。'),
                  storage: t('Could not save the price snapshot.', '未能保存报价快照。'),
                  size: t('The price list exceeds the sync limit.', '价目表超出同步大小限制。'),
                } as Record<string, string>
              )[data.issue ?? ''] ??
                t(
                  'No reliable rates found. Check the format and units.',
                  '未读到可靠报价，请检查格式和单位。',
                )}{' '}
              {quotes.length > 0 && t('Previous quotes are for review only.', '旧报价仅供核对。')}
            </p>
          )}
          {quotes.some((q) => q.incomplete) && (
            <p className="text-sm text-muted-foreground">
              {t(
                'Some rates or conditions need review. Check the original source before using estimates.',
                '部分计费项或条件需要核对，请对照原文确认后使用预估成本。',
              )}
            </p>
          )}
          {data.failures.length > 0 && (
            <p className="break-words text-sm text-destructive">
              {t('Unverified. Any prior prices are stale.', '以下模型未通过核对，旧报价已过期。')}{' '}
              {data.failures.join(', ')}
            </p>
          )}
          {quotes.length > 1 && (
            <Input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              aria-label={t('Find a model', '搜索模型')}
              placeholder={t('Find a model', '搜索模型')}
            />
          )}
          {quotes.length > 1 && !matches.length && (
            <p className="text-sm">{t('No matching quote', '未找到匹配报价')}</p>
          )}
          {matches.map((s) => (
            <details
              open={(matches.length === 1 && !!query) || undefined}
              key={s.quote.model}
              className="border-t py-2"
            >
              <summary className="cursor-pointer break-all py-1 text-sm font-medium">{s.quote.model}</summary>
              <Review snapshot={s} source={data} />
              <Button
                className="mt-3"
                variant="outline"
                size="sm"
                disabled={
                  busy ||
                  pending ||
                  !['ready', 'partial'].includes(data.status) ||
                  data.failures.includes(s.quote.model)
                }
                onClick={() => editModel(s)}
              >
                {t('Adjust model estimate', '调整模型预估成本')}
              </Button>
            </details>
          ))}
        </>
      )}
      <Dialog
        open={!!selected}
        onOpenChange={(v) => {
          if (!v && !busy) setSelected(null);
        }}
      >
        <DialogContent className="sm:max-w-xl">
          <DialogHeader>
            <DialogTitle>{t('Adjust model estimate', '调整模型预估成本')}</DialogTitle>
            <DialogDescription>
              {selected?.quote.model} ·{' '}
              {t(
                'Leave blank to follow the Provider. Fixed amounts in the source currency take priority. Live costs stay unchanged.',
                '留空跟随渠道比例。原币固定金额优先，不改变生效中的成本。',
              )}
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-2">
            <Label htmlFor="model-percent">{t('Purchase percentage (%)', '采购比例（%）')}</Label>
            <Input
              id="model-percent"
              inputMode="decimal"
              value={percent}
              placeholder={String((data?.bps ?? 10000) / 100)}
              onChange={(e) => setPercent(e.target.value)}
            />
          </div>
          {selected?.quote.rates.map((r, i) => (
            <div key={JSON.stringify(r)} className="grid grid-cols-[1fr_7rem] items-center gap-3">
              <Label className="block min-w-0 break-words" htmlFor={`fixed-${i}`}>
                {r.tier} · {r.meter.replaceAll('_', ' ')}
                <span className="block text-xs font-normal text-muted-foreground">
                  {[selected.currency ?? 'USD', r.unit, r.condition].filter(Boolean).join(' · ')}
                </span>
              </Label>
              <Input
                id={`fixed-${i}`}
                inputMode="decimal"
                value={amounts[i]}
                placeholder={discounted(
                  r.amount,
                  percent && Number.isInteger(bps) && bps > 0 && bps <= 10000 ? bps : (data?.bps ?? 10000),
                )}
                onChange={(e) => setAmounts((a) => a.map((x, j) => (i === j ? e.target.value : x)))}
              />
            </div>
          ))}
          {error && message}
          <DialogFooter>
            <Button
              variant="outline"
              disabled={busy}
              onClick={() => {
                setPercent('');
                setAmounts(amounts.map(() => ''));
              }}
            >
              {t('Reset to Provider', '恢复渠道比例')}
            </Button>
            <Button
              disabled={
                busy ||
                (!!percent && (!/^\d{1,3}(\.\d{1,2})?$/.test(percent) || bps < 1 || bps > 10000)) ||
                amounts.some((a) => a && (!/^\d{1,10}(\.\d{1,9})?$/.test(a) || Number(a) <= 0))
              }
              onClick={() => void saveModel()}
            >
              {t('Save estimate', '保存预估成本')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      <Dialog
        open={open}
        onOpenChange={(v) => {
          if (!busy) setOpen(v);
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t('Price source', '价格来源')}</DialogTitle>
            <DialogDescription>
              {kind === 'api'
                ? t(
                    'Enter a public JSON price feed. No Provider credentials are sent.',
                    '填写公开 JSON 报价接口。系统不会发送渠道密钥。',
                  )
                : t(
                    'Use a public pricing page or Markdown table. The platform pays for any model extraction.',
                    '填写公开价格页或 Markdown 表格链接，模型提取费用由平台承担。',
                  )}
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-2">
            <Label htmlFor="price-kind">{t('Source type', '来源类型')}</Label>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button id="price-kind" variant="outline" className="w-full justify-between">
                  {kind === 'api' ? 'API' : t('Document', '文档')}
                  <ChevronDown />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start" className="w-[var(--radix-dropdown-menu-trigger-width)]">
                {(['api', 'doc'] as const).map((type) => (
                  <DropdownMenuItem
                    key={type}
                    onSelect={() => {
                      if (type === kind) return;
                      setKind(type);
                      setLink(
                        data?.kind === type
                          ? data.url
                          : result?.suggested?.kind === type
                            ? result.suggested.url
                            : '',
                      );
                    }}
                  >
                    {type === 'api' ? 'API' : t('Document', '文档')}
                    {kind === type && <Check className="ml-auto" />}
                  </DropdownMenuItem>
                ))}
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
          <div className="grid gap-2">
            <Label htmlFor="price-url">{t('Pricing URL', '价格链接')}</Label>
            <Input
              id="price-url"
              placeholder="https://…"
              value={link}
              onChange={(e) => setLink(e.target.value.trim())}
            />
          </div>
          <div className="grid gap-2">
            <Label htmlFor="price-percent">
              {t('Purchase percentage of list price (%)', '采购价占公开价的比例（%）')}
            </Label>
            <Input
              id="price-percent"
              inputMode="decimal"
              value={percent}
              onChange={(e) => setPercent(e.target.value)}
            />
          </div>
          <Label>
            <Checkbox
              disabled={noKey && !daily}
              checked={daily}
              onCheckedChange={(v) => setDaily(v === true)}
            />
            {t('Check daily for price changes', '每日检查报价变化')}
          </Label>
          {noKey && (
            <p className="text-sm">
              {t(
                'Configure the platform extraction key before syncing this document.',
                '请先配置平台提取密钥，再同步这份文档。',
              )}
            </p>
          )}
          {data && (link !== data.url || kind !== data.kind) && (
            <p className="text-sm">
              {t(
                'Changing the source clears previous estimates and overrides. Active offers stay unchanged.',
                '更换来源会清空旧预估和单项覆盖，生效报价保持不变。',
              )}
            </p>
          )}
          {!valid && link && (
            <p role="alert">
              {t(
                'Use public HTTPS without credentials or query parameters and a percentage from 0.01 to 100.',
                '请使用不含凭据和查询参数的公开 HTTPS 链接，比例为 0.01 至 100。',
              )}
            </p>
          )}
          {error && message}
          <DialogFooter>
            <Button
              variant="outline"
              disabled={!valid || busy || (noKey && daily)}
              onClick={() => void save(false)}
            >
              {t('Save', '保存')}
            </Button>
            <Button disabled={noKey || !valid || busy} onClick={() => void save(true)}>
              {t('Save and sync', '保存并同步')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
