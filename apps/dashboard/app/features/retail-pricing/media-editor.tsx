import { useLocale as useUILocale } from '@/shell/ui-locale';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { IconChevronDown } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Checkbox } from '@/components/ui/checkbox';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { ProviderRequestError, request, writeMayHaveCommitted } from '@/features/providers/api';
import { compactMediaAmount, mediaAmountUnits, mediaQuantity, mediaQuantityInput, mediaPriceExample } from '@/lib/media-price';
import { registeredRetailModelChoices, type RetailModelChoice } from './api';
import { areMediaSchedulesEquivalent, blockInputEnterSubmit } from './text-diff';
import { money } from '@/lib/money';
import { Link } from 'react-router';
import type { RetailPriceRecord, RetailPublicationResult, RetailSchedule, RetailStandardPublication } from '@niu-io/sdk/admin';

type MediaSchedule = Extract<RetailSchedule, { kind: 'media' }>;
/** Explicit media dimensions and metering; price configuration is not qualification. */
export function MediaStandardEditor({ token, previous, initialModel = '', open = true, onCloseAutoFocus, onClose, onSaved }: { token: string; previous: RetailPriceRecord | null; initialModel?: string; open?: boolean; onCloseAutoFocus?: (event: Event) => void; onClose: (pending: boolean, conflict?: boolean) => void; onSaved: () => void }) {
  const { t: uiT, format: uiF } = useUILocale();
  const [activePrevious, setActivePrevious] = useState<RetailPriceRecord | null>(previous);
  const original = activePrevious?.schedule.kind === 'media' ? activePrevious.schedule : undefined;
  const [model, setModel] = useState(previous?.model_alias ?? initialModel);
  const {currency:platformCurrency}=usePlatformCurrency();
  const currency=activePrevious?.currency ?? previous?.currency ?? platformCurrency;
  const [modelsRevision, setModelsRevision] = useState(0);
  const [modelsLoaded, setModelsLoaded] = useState(false);
  const [models, setModels] = useState<RetailModelChoice[]>([]), [modelsError, setModelsError] = useState(''), [query, setQuery] = useState('');
  const [channel, setChannel] = useState(original?.dimensions.channel ?? ''), [resolution, setResolution] = useState(original?.dimensions.resolution ?? ''), [reference, setReference] = useState(original?.dimensions.reference_video ?? false);
  const [meter, setMeter] = useState(original?.meter ?? '');
  const [price, setPrice] = useState(original ? compactMediaAmount(original.amount_units, original.decimal_places) : ''), [per, setPer] = useState(original ? mediaQuantityInput(original.per_quantity) : '1'), [minimum, setMinimum] = useState(original ? mediaQuantityInput(original.minimum_quantity) : '0');
  const rounding: MediaSchedule['rounding'] = original?.rounding ?? 'HalfEven';
  const fraction = /^\d+(?:\.(\d+))?$/.exec(price.trim())?.[1]?.replace(/0+$/, '') ?? '';
  const places = Math.min(9, Math.max(original?.decimal_places ?? 9, fraction.length));
  const [reason, setReason] = useState(''), [busy, setBusy] = useState(false), [error, setError] = useState('');
  const [conflictNotice, setConflictNotice] = useState('');
  const [equivalentDone, setEquivalentDone] = useState(false);
  const [conflictChecking, setConflictChecking] = useState(false);
  const [attempt, setAttempt] = useState<RetailStandardPublication | null>(null); const key = useRef(crypto.randomUUID());
  useEffect(() => {
    if (previous) return;
    const controller = new AbortController();
    setModelsLoaded(false); setModelsError('');
    void registeredRetailModelChoices(token, controller.signal).then(choices => {
      if (controller.signal.aborted) return;
      const mediaChoices = choices.filter(choice => choice.media);
      setModels(mediaChoices);
      if (initialModel) {
        const matched = mediaChoices.find(item => item.model_alias === initialModel)?.media;
        if (matched) {
          setChannel(current => current || matched.channel);
          setMeter(current => current || matched.meter);
          setResolution(current => current || (matched.resolutions.length === 1 ? matched.resolutions[0] : ''));
        }
      }
    }).catch(failure => { if (!controller.signal.aborted) setModelsError(failure instanceof Error ? failure.message : 'Registered models unavailable.'); }).finally(()=>{if(!controller.signal.aborted)setModelsLoaded(true);});
    return () => controller.abort();
  }, [token, previous, modelsRevision]);
  const selected = models.find(item => item.model_alias === model)?.media;
  const showFields = Boolean(previous || selected);
  const unitLabel = meter === 'video_tokens' ? uiT("video tokens") : meter === 'seconds' ? uiT("seconds") : meter;
  const exampleQuantity = meter === 'seconds' ? '10' : '1000000';
  let example = '';
  try { if (meter && price) example = mediaPriceExample(price, places, per, minimum, exampleQuantity, rounding); } catch { /* Invalid draft fields have no price example. */ }
  const conflict = conflictChecking;
  const locked = busy || !!attempt || conflict, identityLocked = locked || !!activePrevious;
  async function refreshMediaAfterConflict(submitted: MediaSchedule) {
    setConflictChecking(true);
    try {
      const page = await request<{ data: RetailPriceRecord[] }>(token, '/api/v1/admin/pricing/standard-prices?limit=100', 'GET');
      const latest = (page.data ?? []).find(row =>
        row.model_alias === model &&
        row.currency === currency &&
        row.schedule.kind === 'media' &&
        row.schedule.dimensions.channel === submitted.dimensions.channel &&
        row.schedule.dimensions.resolution === submitted.dimensions.resolution &&
        row.schedule.dimensions.reference_video === submitted.dimensions.reference_video &&
        row.schedule.meter === submitted.meter,
      );
      if (latest && latest.schedule.kind === 'media') {
        setActivePrevious(latest);
        setAttempt(null);
        key.current = crypto.randomUUID();
        if (areMediaSchedulesEquivalent(latest.schedule, submitted)) {
          setEquivalentDone(true);
          setConflictNotice(uiF('Active media price v{0} already matches your draft. No new publication is needed.', [latest.version]));
          setError('');
          return;
        }
        setConflictNotice(uiF('Media price was updated to v{0} in another window. Your draft has been preserved; review and click Publish to apply v{1}.', [latest.version, (BigInt(latest.version) + 1n).toString()]));
        setError('');
        return;
      }
      setError(uiT('Another price update occurred. Reload prices or retry checking current price.', '检测到其他更新，请刷新当前价格后再试。'));
    } catch {
      setError(uiT('Could not load the latest active media price. Your draft has been kept.', '暂时无法读取最新媒体价格，你的草稿已保留。'));
    } finally {
      setConflictChecking(false);
    }
  }
  async function publish(event: FormEvent) {
    event.preventDefault(); if (busy || conflict || confirmDiscard) return;
    if (equivalentDone) return;
    let input = attempt;
    if (!input) {
      try {
        if (!activePrevious && (!selected || !selected.resolutions.includes(resolution) || (reference && !selected.reference_video) || channel !== selected.channel || meter !== selected.meter)) throw new Error('Choose a supported media specification.');
        const note = reason.trim();
        if (!model || !/^[A-Z]{3}$/.test(currency) || !channel.trim() || !resolution.trim() || !meter.trim() || [...note].length > 500 || /[\u0000-\u001f\u007f-\u009f]/.test(note)) throw new Error('Complete the model, currency, exact media dimensions and meter; the optional note must be a single line.');
        const schedule: MediaSchedule = { kind: 'media', dimensions: { model, channel: channel.trim(), resolution: resolution.trim(), reference_video: reference }, meter: meter.trim(), decimal_places: places, amount_units: mediaAmountUnits(price, places), per_quantity: mediaQuantity(per, false), minimum_quantity: mediaQuantity(minimum, true), rounding };
        input = { model_alias: model, currency, schedule, expected_version: activePrevious?.version ?? '0', idempotency_key: key.current, reason: note };
      } catch (failure) { setError(failure instanceof Error ? uiT(failure.message) : uiT('Invalid media selling terms.', '媒体售价条款无效。')); return; }
    }
    setAttempt(input); setBusy(true); setError('');
    try {
      const result = await request<{ data: RetailPublicationResult }>(token, '/api/v1/admin/pricing/standard-prices', 'POST', input);
      if (!result.data?.price_id || !result.data.revision || typeof result.data.version !== 'string' || !/^\d+$/.test(result.data.version) || BigInt(result.data.version) !== BigInt(input.expected_version) + 1n) throw new Error('Publication response could not be confirmed.');
      onSaved();
    } catch (failure) {
      const uncertain = writeMayHaveCommitted(failure) || !(failure instanceof Error) || failure.message === 'Publication response could not be confirmed.';
      if (!uncertain && failure instanceof ProviderRequestError && failure.status === 409 && input.schedule.kind === 'media') {
        await refreshMediaAfterConflict(input.schedule);
        return;
      }
      if (!uncertain) {
        setAttempt(null); key.current = crypto.randomUUID();
      }
      setError((failure instanceof Error ? uiT(failure.message) : uiT('Publication outcome unavailable.', '未能确认发布结果。')) + ' ' + (uncertain ? uiT('Retry this submission to confirm the original outcome before starting another publication.', '请先重试本次提交以确认原结果，再发起新发布。') : uiT('Correct the fields and submit again. Your draft has been preserved.', '请核对修改后重新提交，你的草稿已保留。')));
    } finally { setBusy(false); }
  }
  const [dirty, setDirty] = useState(false);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  function requestClose() {
    if (busy || conflictChecking) return;
    if (equivalentDone) { onSaved(); return; }
    const hadConflict = Boolean(conflictNotice);
    if (dirty && !attempt && !hadConflict) setConfirmDiscard(true);
    else onClose(!!attempt && !hadConflict, hadConflict);
  }
  return <Dialog open={open} onOpenChange={value => { if (!value) requestClose(); }}><DialogContent aria-describedby={undefined} onCloseAutoFocus={onCloseAutoFocus} className="w-[calc(100vw-2rem)] sm:max-w-3xl"><DialogHeader><DialogTitle>{activePrevious ? uiT("Revise media standard price") : uiT("Publish media standard price")}</DialogTitle></DialogHeader><form onChange={() => { setDirty(true); if (equivalentDone) setEquivalentDone(false); }} onKeyDown={blockInputEnterSubmit} className="space-y-4" onSubmit={event => void publish(event)}>
    {(previous || !modelsLoaded || models.length > 0) && <div className="space-y-2"><Label>{uiT("Model")}</Label>{previous ? <p className="break-words">{model}</p> : <DropdownMenu><DropdownMenuTrigger asChild><Button type="button" variant="outline" disabled={locked || !modelsLoaded || !!modelsError} aria-label={uiT("Media standard model")}>{model || (modelsLoaded ? uiT("Choose media model") : uiT("Loading media models…"))}<IconChevronDown size={16} /></Button></DropdownMenuTrigger><DropdownMenuContent align="start" className="max-h-80 max-w-[calc(100vw-2rem)] overflow-y-auto"><Input aria-label={uiT("Filter registered media models")} placeholder={uiT("Filter models")} value={query} onChange={event => setQuery(event.target.value)} onKeyDown={event => { if (event.key.length === 1 || event.key === 'Backspace' || event.key === 'Delete') event.stopPropagation(); }} /><DropdownMenuRadioGroup value={model} onValueChange={value => { const choice=models.find(item=>item.model_alias===value)?.media; setModel(value);setChannel(choice?.channel ?? '');setMeter(choice?.meter ?? '');setResolution(choice?.resolutions.length===1?choice.resolutions[0]:'');setReference(false);setError(''); }}>{models.filter(item => item.model_alias.toLowerCase().includes(query.trim().toLowerCase())).map(item => <DropdownMenuRadioItem key={item.model_alias} value={item.model_alias}>{item.model_alias}</DropdownMenuRadioItem>)}</DropdownMenuRadioGroup>{!models.length && <p className="p-2 text-sm">{uiT("No configured media models available.")}</p>}</DropdownMenuContent></DropdownMenu>}</div>}
    {modelsError && <Alert variant="destructive"><AlertDescription>{uiT(modelsError)}</AlertDescription></Alert>}
    {!previous && modelsLoaded && !models.length && !modelsError && <Alert><AlertDescription>{uiT("No configured media models available.")}{" "}<Link className="underline" to="/admin/providers" aria-label={uiT("Configure a Provider model (opens in a new tab)")} target="_blank" rel="noopener noreferrer">{uiT("Configure model", "配置模型")}</Link></AlertDescription></Alert>}
    {!previous && <Button type="button" variant="outline" disabled={!modelsLoaded || locked} onClick={() => setModelsRevision(value => value + 1)}>{uiT("Refresh model choices")}</Button>}
    {showFields && <>
    <div className="space-y-2"><Label>{uiT("Resolution")}</Label>{previous ? <p>{resolution}</p> : <DropdownMenu><DropdownMenuTrigger asChild><Button type="button" variant="outline" disabled={!selected || identityLocked} aria-label={uiT("Media resolution")}>{resolution || uiT("Choose resolution")}<IconChevronDown size={16}/></Button></DropdownMenuTrigger><DropdownMenuContent align="start"><DropdownMenuRadioGroup value={resolution} onValueChange={setResolution}>{selected?.resolutions.map(value=><DropdownMenuRadioItem key={value} value={value}>{value}</DropdownMenuRadioItem>)}</DropdownMenuRadioGroup></DropdownMenuContent></DropdownMenu>}</div>

    {(previous || selected?.reference_video) && <div className="flex items-center gap-2"><Checkbox id="media-reference" checked={reference} disabled={identityLocked} onCheckedChange={value => setReference(value === true)} /><Label htmlFor="media-reference">{uiT("With reference video")}</Label></div>}
    <div className="grid gap-4 sm:grid-cols-2"><div className="space-y-2"><Label htmlFor="media-price">{uiT("Selling price in")}{" "}{currency}</Label><Input id="media-price" inputMode="decimal" value={price} disabled={locked} onChange={event => { setPrice(event.target.value); setError(''); }} /></div><div className="space-y-2"><Label htmlFor="media-per">{uiT("Billing quantity", "计费数量")}{unitLabel && ` (${unitLabel})`}</Label><Input id="media-per" value={per} disabled={locked} onChange={event => { setPer(event.target.value); setError(''); }} /></div><div className="space-y-2"><Label htmlFor="media-minimum">{uiT("Minimum quantity")}{unitLabel && ` (${unitLabel})`}</Label><Input id="media-minimum" value={minimum} disabled={locked} onChange={event => { setMinimum(event.target.value); setError(''); }} /></div></div>
    {example && <p className="text-sm" role="status">{uiT("Example charge for")}{" "}{meter === 'seconds' ? uiT("10 seconds") : `1,000,000 ${unitLabel}`}:  {money((BigInt(mediaAmountUnits(example, places)) * 10n ** BigInt(9 - places)).toString(), currency)}{uiT(". Includes the minimum quantity and rounding; excludes promotions.")}</p>}
    {original && places > original.decimal_places && <p className="text-sm text-muted-foreground">{uiT("The extra decimal places increase the precision used when calculating charges. The existing rounding rule is retained.")}</p>}
    <div className="space-y-2"><Label htmlFor="media-reason">{uiT("Note (optional)")}</Label><Input id="media-reason" maxLength={500} value={reason} disabled={locked} onChange={event => { setReason(event.target.value); setError(''); }} /></div>
    </>}
    {conflictNotice && <Alert variant={equivalentDone ? 'default' : 'destructive'}><AlertDescription>{conflictNotice}</AlertDescription></Alert>}
    {error && <Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>}
    {confirmDiscard ? <DialogFooter key="discard">
      <Button type="button" variant="outline" onClick={() => onClose(false)}>{uiT("Discard changes", "放弃修改")}</Button>
      <Button type="button" autoFocus onClick={() => setConfirmDiscard(false)}>{uiT("Keep editing", "继续编辑")}</Button>
    </DialogFooter> : <DialogFooter key="publish"><Button type="button" variant="outline" onClick={requestClose}>{equivalentDone ? uiT("Done", "完成") : uiT("Close")}</Button>{showFields && !equivalentDone && <Button type="submit" disabled={busy || conflictChecking || !model || (!activePrevious && (!selected || !resolution))}>{busy ? uiT("Publishing…") : attempt ? uiT("Retry exact publication") : uiT("Publish media standard")}</Button>}</DialogFooter>}
  </form></DialogContent></Dialog>;
}
