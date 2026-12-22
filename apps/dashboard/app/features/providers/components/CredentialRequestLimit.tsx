import { readLocale as readUILocale } from '@/shell/ui-locale';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useEffect, useRef, useState } from 'react';
import { IconLoader2 } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogDescription, DialogFooter } from '@/components/ui/dialog';
import KeyPolicyHistory from '@/features/keys/components/KeyPolicyHistory';
import { request, VendorRequestError } from '../api';
import type { VendorRequestRateLimit } from '@niu-io/sdk/admin';

function valid(policy: VendorRequestRateLimit) {
  return typeof policy.revision === 'string' && /^(0|[1-9]\d*)$/.test(policy.revision) &&
    (policy.requests_per_minute === null || Number.isSafeInteger(policy.requests_per_minute) && policy.requests_per_minute >= 0 && policy.requests_per_minute <= 1_000_000);
}
export default function CredentialRequestLimit({ token, vendorId, withinDialog = false }: { token: string; vendorId: string; withinDialog?: boolean }) {
  const { t: uiT } = useUILocale();
  const endpoint = `/api/v1/admin/providers/connections/${encodeURIComponent(vendorId)}/request-rate-limit`;
  const [policy, setPolicy] = useState<VendorRequestRateLimit | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [reload, setReload] = useState(0);
  const [open, setOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [draft, setDraft] = useState('');
  const [saving, setSaving] = useState(false);
  const [conflict, setConflict] = useState(false);
  const [editError, setEditError] = useState('');
  const write = useRef<AbortController | null>(null);
  useEffect(() => {
    const controller = new AbortController();setLoading(true);setError('');setPolicy(null);
    void request<{data: VendorRequestRateLimit}>(token, endpoint, 'GET', undefined, controller.signal)
      .then(({data}) => {if (!controller.signal.aborted) {
        if (!valid(data)) throw new Error('The saved limit could not be read.');
        setPolicy(data);setDraft(data.requests_per_minute === null ? '' : String(data.requests_per_minute));setConflict(false);setEditError('');
      }})
      .catch(cause => {if (!controller.signal.aborted) setError(cause instanceof Error ? cause.message : 'Could not load this limit.');})
      .finally(() => {if (!controller.signal.aborted) setLoading(false);});
    return () => controller.abort();
  }, [token, endpoint, reload]);
  useEffect(() => () => write.current?.abort(), []);
  const trimmed = draft.trim();
  const parsed = !trimmed ? null : /^\d+$/.test(trimmed) && Number.isSafeInteger(Number(trimmed)) && Number(trimmed) <= 1_000_000 ? Number(trimmed) : undefined;
  const changed = policy && parsed !== undefined && parsed !== policy.requests_per_minute;
  async function save() {
    if (!policy || !changed || saving || loading || error || conflict || parsed === undefined) return;
    const controller = new AbortController();write.current = controller;setSaving(true);setEditError('');
    try {
      const {data} = await request<{data: VendorRequestRateLimit}>(token, endpoint, 'PUT', {requests_per_minute: parsed, expected_revision: policy.revision}, controller.signal);
      if (controller.signal.aborted) return;
      if (!valid(data)) throw new Error('The saved limit could not be read. Reload before trying again.');
      setPolicy(data);setOpen(false);setReload(value => value + 1);
    } catch(cause) {if (!controller.signal.aborted) {
      const stale = cause instanceof VendorRequestError && cause.status === 409;
      setConflict(stale);setEditError(stale ? 'This limit changed. Reload the saved limit before trying again.' : cause instanceof Error ? cause.message : 'Could not save this limit.');
    }} finally {if (!controller.signal.aborted) setSaving(false);}
  }
  const editorForm = (
    <form className="grid gap-4" onSubmit={event => {event.preventDefault();void save();}}>
      <div className="grid gap-2">
        <Label htmlFor="credential-request-limit">{uiT("Limit")}</Label>
        <Input id="credential-request-limit" inputMode="numeric" placeholder={uiT("Unlimited")} value={draft} disabled={saving || conflict || loading || Boolean(error)} onChange={event => setDraft(event.target.value)} />
        <p className="text-sm text-muted-foreground">{uiT("Leave blank for unlimited. Zero blocks new requests. Maximum 1,000,000.")}</p>
      </div>
      {parsed === undefined && <p role="alert" className="text-sm text-destructive">{uiT("Enter a whole number from 0 to 1,000,000, or leave blank.")}</p>}
      {editError && <p role="alert" className="text-sm text-destructive">{uiT(editError)}</p>}
      {error && !withinDialog && <p role="alert" className="text-sm text-destructive">{uiT(error)}</p>}
      {withinDialog ? (
        <div className="flex flex-wrap justify-end gap-2">
          <Button type="button" variant="outline" disabled={saving} onClick={() => setOpen(false)}>{uiT("Cancel")}</Button>
          {conflict || error ? <Button type="button" disabled={loading} onClick={() => setReload(value => value + 1)}>{uiT("Reload limit")}</Button> : <Button type="submit" disabled={!changed || saving || loading}>{uiT("Save limit")}</Button>}
        </div>
      ) : (
        <DialogFooter>
          <Button type="button" variant="outline" disabled={saving} onClick={() => setOpen(false)}>{uiT("Cancel")}</Button>
          {conflict || error ? <Button type="button" disabled={loading} onClick={() => setReload(value => value + 1)}>{uiT("Reload limit")}</Button> : <Button type="submit" disabled={!changed || saving || loading}>{uiT("Save limit")}</Button>}
        </DialogFooter>
      )}
    </form>
  );
  return <div className="pt-1">
    <div className="flex flex-wrap items-center justify-between gap-3"><div><h3 className="text-sm font-medium">{uiT("Requests per minute")}</h3>{loading ? <div className="mt-1 flex items-center gap-1.5 text-xs text-muted-foreground" role="status"><IconLoader2 size={13} className="animate-spin" aria-hidden="true" /><span>{uiT("Checking limit…", "正在读取限额…")}</span></div> : <p className="mt-1 text-sm text-muted-foreground">{error || !policy ? uiT("Unavailable") : policy.requests_per_minute === null ? uiT("Unlimited") : policy.requests_per_minute === 0 ? uiT("0 · New requests blocked") : policy.requests_per_minute.toLocaleString(readUILocale())}</p>}</div><div className="flex flex-wrap items-center gap-1">{withinDialog ? <KeyPolicyHistory withinDialog triggerOnly inlineOpen={historyOpen} onInlineOpenChange={setHistoryOpen} token={token} endpoint={endpoint} label={uiT("Requests per minute")} field="requests_per_minute" /> : <KeyPolicyHistory token={token} endpoint={endpoint} label={uiT("Requests per minute")} field="requests_per_minute" />}{policy && !loading && !error && !open && <Button size="sm" variant="outline" onClick={() => {setDraft(policy.requests_per_minute === null ? '' : String(policy.requests_per_minute));if (!conflict) setEditError('');setOpen(true);}}>{uiT("Edit limit")}</Button>}{error && <Button size="sm" variant="outline" onClick={() => setReload(value => value + 1)}>{uiT("Retry limit")}</Button>}</div></div>
    {withinDialog && (
      <KeyPolicyHistory withinDialog contentOnly inlineOpen={historyOpen} onInlineOpenChange={setHistoryOpen} token={token} endpoint={endpoint} label={uiT("Requests per minute")} field="requests_per_minute" />
    )}
    {error && <p role="alert" className="mt-2 text-sm text-destructive">{uiT(error)}</p>}
    {withinDialog ? (
      open && (
        <div className="mt-3 space-y-3 border-t border-border/60 pt-3">
          {editorForm}
        </div>
      )
    ) : (
      <Dialog open={open} onOpenChange={next => {if (!saving) setOpen(next);}}><DialogContent><DialogHeader><DialogTitle>{uiT("Requests per minute")}</DialogTitle><DialogDescription>{uiT("Shared across all workspaces.", "跨所有工作空间共享。")}</DialogDescription></DialogHeader>{editorForm}</DialogContent></Dialog>
    )}
  </div>;
}
