import { readLocale as readUILocale } from '@/shell/ui-locale';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { PriceComparison, type PricingHealth } from './pricing-health';
import { useEffect, useRef, useState } from 'react';
import { TableSkeleton } from '@/components/PageSkeletons';
import { DropdownMenu, DropdownMenuTrigger, DropdownMenuContent, DropdownMenuItem } from '@/components/ui/dropdown-menu';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia } from '@/components/ui/empty';
import { IconDots, IconRefresh, IconCurrencyDollar } from '@tabler/icons-react';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { ProviderRequestError, request, writeMayHaveCommitted } from '@/features/providers/api';
import { MediaPromotionChanges, ScheduleRevision, SellingSchedule } from './schedule';
import {
  blockRepeatedButtonActivation,
  preventImplicitPriceFormSubmit,
} from './price-impact';
import type { RetailPriceRecord, RetailPromotionPage, RetailPromotionRetirement, RetailPublicationResult } from '@niu-io/sdk/admin';

type Promotion = RetailPromotionPage['data'][number] & { pricing_health?: PricingHealth };
type Observed = { row: Promotion; asOf: string; version: string };
const at = (seconds: string) => new Date(Number(seconds) * 1000).toLocaleString(readUILocale());
const date = (value: string) => new Date(value).toLocaleString(readUILocale());
const state = (value: Promotion['state']) => value === 'within_period' ? 'Within period' : value === 'scheduled' ? 'Scheduled' : 'Ended';
const endpoint = (price: string) => '/api/v1/admin/pricing/standard-prices/' + encodeURIComponent(price) + '/promotions';

/** Cutoffs are server projections; event pagination never establishes active status. */
export function PromotionsManager({ token, price, onClose, onPublish }: { token: string; price: RetailPriceRecord; onClose: () => void; onPublish: (baseline: RetailPriceRecord) => void }) {
  const { t: uiT } = useUILocale();
  const [rows, setRows] = useState<Observed[]>([]), [cursor, setCursor] = useState<string | null>(null);
  const [loading, setLoading] = useState(true), [error, setError] = useState(''), [failed, setFailed] = useState<string>();
  const [cutoff, setCutoff] = useState<Observed | null>(null), [terms, setTerms] = useState<string | null>(null);
  const [notice, setNotice] = useState(''); const [standard, setStandard] = useState<RetailPriceRecord | null>(null); const active = useRef<AbortController | null>(null);
  async function load(before?: string) {
    active.current?.abort(); const controller = new AbortController(); active.current = controller; setLoading(true); setError(''); setFailed(undefined); let restart = false;
    try {
      const page = await request<RetailPromotionPage>(token, endpoint(price.price_id) + '?limit=50' + (before ? '&before=' + encodeURIComponent(before) : ''), 'GET', undefined, controller.signal);
      if (controller.signal.aborted) return;
      if (page.standard?.price_id !== price.price_id || page.standard.version !== page.current_version || page.price_id !== price.price_id || !Array.isArray(page.data) || !/^\d+$/.test(page.as_of) || page.next_before === before) throw new Error('Promotion page could not be confirmed. Refresh states.');
      const values = page.data.map(row => ({ row, asOf: page.as_of, version: page.current_version }));
      if (before && rows.some(item => item.version !== page.current_version)) { restart = true; throw new Error('Prices changed while loading. Refresh states before another change.'); }
      setRows(current => before ? [...current, ...values.filter(item => !current.some(old => old.row.revision === item.row.revision))] : values); setCursor(page.next_before); setStandard(page.standard);
    } catch (failure) { if (!controller.signal.aborted) { setFailed(restart ? undefined : before); setError(failure instanceof Error ? failure.message : 'Promotion states unavailable.'); } }
    finally { if (!controller.signal.aborted) setLoading(false); }
  }
  useEffect(() => { void load(); return () => active.current?.abort(); }, [token, price.price_id]);
  if (cutoff) return <CutoffEditor token={token} price={price} observed={cutoff} onClose={() => { setCutoff(null); void load(); }} onSaved={() => { setCutoff(null); setNotice('Promotion cutoff saved. Existing request prices are unchanged.'); void load(); }} />;
  const selected = rows.find(item => item.row.revision === terms)?.row;
  return <Dialog open onOpenChange={open => { if (!open) onClose(); }}><DialogContent className="w-[calc(100vw-2rem)] sm:max-w-4xl"><DialogHeader><DialogTitle>{uiT("Promotions")}</DialogTitle><DialogDescription>{price.model_alias} · {price.currency}</DialogDescription></DialogHeader>
    <div className="flex flex-wrap gap-2"><Button variant="ghost" size="icon-sm" aria-label={uiT("Refresh")} title={uiT("Refresh")} disabled={loading} onClick={() => void load()}><IconRefresh size={16} /></Button><Button disabled={loading || !!error || !standard} onClick={() => { if (standard) onPublish(standard); }}>{uiT("Publish promotion")}</Button></div>
    {notice && <p role="status">{notice}</p>}{loading && !rows.length && <TableSkeleton columns={6} rows={3} label={uiT("Loading promotion states…")} />}
    {error && <Alert variant="destructive"><AlertDescription>{error} <Button variant="outline" disabled={loading} onClick={() => void load(failed)}>{uiT("Retry states")}</Button></AlertDescription></Alert>}
    {!loading && !error && !rows.length && <Empty className="min-h-32"><EmptyHeader><EmptyMedia variant="icon"><IconCurrencyDollar size={18} aria-hidden="true" /></EmptyMedia><EmptyDescription>{uiT("No promotions have been published for this price.")}</EmptyDescription></EmptyHeader></Empty>}
    {!!rows.length && <Table className="promotion-states" aria-label={uiT("Promotion states")}><TableHeader><TableRow>{[uiT('Scope'), uiT('State'), uiT('Price checks'), uiT('Period'), uiT('Standard price published', '标准价发布时间'), uiT('Actions')].map(label => <TableHead key={label}>{label}</TableHead>)}</TableRow></TableHeader><TableBody>{rows.map(item => <TableRow key={item.row.revision}><TableCell data-label={uiT('Scope')} className="w-52 min-w-0 sm:min-w-44 max-w-52 whitespace-normal"><p>{item.row.scope === 'global' ? uiT("All customers") : item.row.customer_name || uiT("Customer name unavailable")}</p><p className="text-sm text-muted-foreground break-words">{item.row.reason}</p></TableCell><TableCell data-label={uiT('State')}><Badge variant="outline">{uiT(state(item.row.state))}</Badge></TableCell><TableCell><details><summary className="cursor-pointer">{item.row.pricing_health?.checks.some(check => check.status === 'below_cost') ? <span className="text-destructive">{uiT("Below purchase cost", "低于采购成本")}</span> : uiT("Compare prices", "核对价格")}</summary><PriceComparison summaryShowsLoss sellingLabel={uiT("Promotional price", "促销售价")} modelAlias={price.model_alias} health={item.row.pricing_health} currency={price.currency} /></details></TableCell><TableCell data-label={uiT("Period")} className="whitespace-nowrap"><p>{at(item.row.effective_from)}</p><p>{uiT("Published end:")}{" "}{at(item.row.effective_until)}</p>{item.row.retirement_effective_until !== null && <><p className="text-xs text-muted-foreground">{uiT("Cutoff:")}{" "}{at(item.row.retirement_effective_until)}</p>{BigInt(item.row.retirement_effective_until) <= BigInt(item.row.effective_from) && <p className="text-xs text-muted-foreground">{uiT("Cancelled before start")}</p>}</>}</TableCell><TableCell data-label={uiT("Standard price published", "标准价发布时间")} className="whitespace-nowrap"><p className="text-sm text-muted-foreground">{date(item.row.baseline_published_at)}</p></TableCell><TableCell><div className="flex flex-wrap items-center gap-1"><Button variant="outline" aria-expanded={terms === item.row.revision} aria-controls={terms === item.row.revision ? `promotion-terms-${item.row.revision}` : undefined} onClick={() => setTerms(current => current === item.row.revision ? null : item.row.revision)}>{terms === item.row.revision ? uiT("Hide terms") : uiT("View terms")}</Button>{item.row.retirement_effective_until === null && item.row.state !== 'ended' && <DropdownMenu><DropdownMenuTrigger asChild><Button variant="ghost" size="icon-sm" aria-label={uiT("Actions")}><IconDots /></Button></DropdownMenuTrigger><DropdownMenuContent align="end"><DropdownMenuItem disabled={loading || !!error} onSelect={() => setCutoff(item)}>{uiT("End promotion")}</DropdownMenuItem></DropdownMenuContent></DropdownMenu>}</div>{selected?.revision === item.row.revision && <section id={`promotion-terms-${item.row.revision}`} className="mt-3 space-y-4 border-t pt-4">{selected.schedule.kind === 'media' && selected.original_schedule.kind === 'media'
      ? <MediaPromotionChanges original={selected.original_schedule} result={selected.schedule} currency={price.currency} />
      : <ScheduleRevision prior={selected.original_schedule} schedule={selected.schedule} currency={price.currency} />}
      <details><summary className="cursor-pointer text-sm">{uiT("Original standard")}</summary>
        <SellingSchedule schedule={selected.original_schedule} currency={price.currency} /></details></section>}</TableCell></TableRow>)}</TableBody></Table>}

    <DialogFooter className="sm:justify-between"><div>{cursor && <Button type="button" variant="outline" size="sm" disabled={loading || !!error} onClick={() => void load(cursor)}>{uiT("Older promotions")}</Button>}</div><Button type="button" variant="outline" onClick={onClose}>{uiT("Close")}</Button></DialogFooter>
  </DialogContent></Dialog>;
}
function CutoffEditor({ token, price, observed, onClose, onSaved }: { token: string; price: RetailPriceRecord; observed: Observed; onClose: () => void; onSaved: () => void }) {
  const { t: uiT } = useUILocale();
  const [until, setUntil] = useState(() => { const value = new Date(Number(observed.asOf) * 1000); value.setMinutes(value.getMinutes() - value.getTimezoneOffset()); return value.toISOString().slice(0, 19); });
  const [reason, setReason] = useState(''), [busy, setBusy] = useState(false), [error, setError] = useState(''), [conflict, setConflict] = useState(false);
  const [attempt, setAttempt] = useState<RetailPromotionRetirement | null>(null); const key = useRef(crypto.randomUUID()); const publishingRef = useRef(false); const locked = busy || !!attempt || conflict;
  async function save() {
    if (publishingRef.current || busy || conflict) return;
    let input = attempt;
    if (!input) {
      try {
        const seconds = Math.floor(Date.parse(until) / 1000), note = reason.trim();
        if (!Number.isSafeInteger(seconds) || seconds < 0 || BigInt(seconds) > BigInt(observed.row.effective_until)) throw new Error('Choose a valid cutoff no later than the original published end.');
        if (!note || [...note].length > 500 || /[\u0000-\u001f\u007f-\u009f]/.test(note)) throw new Error('Enter a single-line reason of up to 500 characters.');
        input = { effective_until: String(seconds), expected_version: observed.version, idempotency_key: key.current, reason: note };
      } catch (failure) { setError(failure instanceof Error ? failure.message : 'Invalid cutoff.'); return; }
    }
    publishingRef.current = true;
    setAttempt(input); setBusy(true); setError('');
    try {
      const result = await request<{ data: RetailPublicationResult }>(token, endpoint(price.price_id) + '/' + encodeURIComponent(observed.row.revision) + '/retire', 'POST', input);
      if (result.data?.price_id !== price.price_id || !result.data.revision || BigInt(result.data.version) !== BigInt(input.expected_version) + 1n) throw new Error('Cutoff response could not be confirmed.');
      onSaved();
    } catch (failure) {
      const uncertain = writeMayHaveCommitted(failure);
      if (!uncertain && failure instanceof ProviderRequestError && failure.status === 409) {
        setAttempt(null);
        key.current = crypto.randomUUID();
        setConflict(true);
        setError(
          uiT(
            'The promotion state changed while editing. Your cutoff was not saved.',
            '促销状态已变更，本次截止设置尚未保存。',
          ),
        );
      } else {
        if (!uncertain) {
          setAttempt(null);
          key.current = crypto.randomUUID();
        }
        setError(
          uncertain
            ? uiT(
                'Could not confirm whether this cutoff was saved. Keep this form open to retry the original request.',
                '暂时无法确认本次截止设置是否已保存，请保留窗口以重试原请求。',
              )
            : uiT(
                'Could not save this cutoff. Check the values and try again; your draft has been preserved.',
                '暂时无法保存本次截止设置。请核对填写内容后重试，已保留你的修改。',
              ),
        );
      }
    }
    finally { publishingRef.current = false; setBusy(false); }
  }
  return <Dialog open onOpenChange={open => { if (!open && !busy && (!attempt || conflict)) onClose(); }}><DialogContent><DialogHeader><DialogTitle>{uiT("Set promotion cutoff")}</DialogTitle><DialogDescription>{price.model_alias} · {price.currency} · {observed.row.scope === 'global' ? uiT("All customers") : observed.row.customer_name || uiT("Customer name unavailable")}{uiT(". Existing request prices remain unchanged.")}</DialogDescription></DialogHeader><form className="space-y-4" onSubmit={event => event.preventDefault()} onKeyDown={preventImplicitPriceFormSubmit}><p className="text-sm text-muted-foreground">{uiT("Original period:")}{" "}{at(observed.row.effective_from)} – {at(observed.row.effective_until)}{uiT(". A cutoff before the start cancels a scheduled promotion. Only one cutoff can be recorded.")}</p><div className="space-y-2"><Label htmlFor="promotion-cutoff">{uiT("Eligibility ends")}</Label><Input id="promotion-cutoff" type="datetime-local" step={1} value={until} disabled={locked} onChange={event => { setUntil(event.target.value); setError(''); }} /><p className="text-sm text-muted-foreground">{uiT("Times use this browser's local timezone.")}</p></div><div className="space-y-2"><Label htmlFor="cutoff-reason">{uiT("Reason")}</Label><Input id="cutoff-reason" maxLength={500} value={reason} disabled={locked} onChange={event => { setReason(event.target.value); setError(''); }} /></div>{error && <Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>}<div className="flex flex-wrap justify-end gap-2"><Button type="button" variant="outline" disabled={busy || (!!attempt && !conflict)} onClick={onClose}>{uiT("Close")}</Button><Button type="button" disabled={busy || conflict} onKeyDown={blockRepeatedButtonActivation} onClick={() => void save()}>{busy ? uiT("Saving…") : attempt ? uiT("Retry exact cutoff") : uiT("Save cutoff")}</Button></div></form></DialogContent></Dialog>;
}
