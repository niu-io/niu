import { Empty, EmptyHeader, EmptyMedia, EmptyDescription } from '@/components/ui/empty';
import { IconCurrencyDollar } from '@tabler/icons-react';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { amountFromNanos, amountToNanos, formatUnitAtoms, money, unitAmountFromAtoms, unitAmountToAtoms } from '@/lib/money';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { ListRowsSkeleton } from '@/components/PageSkeletons';
import { cachedGet, markCachedStale, peekCachedGet, request, VendorRequestError, writeMayHaveCommitted } from '@/features/providers/api';

type SpendingAccount = { currency: string; committed_nanos: string; limit_nanos: string | null; revision: string | null };
type WorkspaceUnitLimit = {
  unit: { definition_revision: string; name: string; display_precision: number; atoms_per_unit: string } | null;
  limit_atoms: string | null;
  revision: string | null;
  definition_revision: string | null;
  committed_atoms: string;
  remaining_atoms: string | null;
  monetary_limit_preserved: boolean;
  credits_admission_blocked_by_monetary_limit: boolean;
};
type UnitLimitHistoryEntry = {
  revision: string;
  expected_revision: string;
  definition_revision: string;
  limit_atoms: string | null;
  recorded_at: string;
  actor_kind: string;
  actor_name: string;
};
function checked(result: {data: SpendingAccount[]}): SpendingAccount[] {
  const exact = (value: unknown): value is string => typeof value === 'string' && /^\d{1,64}$/.test(value);
  if (!Array.isArray(result?.data) || !result.data.every(row => row && /^[A-Z]{3}$/.test(row.currency)
    && exact(row.committed_nanos) && ((row.limit_nanos === null && row.revision === null)
      || (exact(row.limit_nanos) && BigInt(row.limit_nanos) <= 9223372036854775807n && exact(row.revision) && BigInt(row.revision) > 0n && BigInt(row.revision) <= 9223372036854775807n)))
    || new Set(result.data.map(row => row.currency)).size !== result.data.length) throw new Error('Invalid spending response');
  return result.data;
}

export default function WorkspaceSpendingLimits({token, organization: _organization, project, canConfigure, refresh, className}: {
  token: string; organization: string; project: string; canConfigure: boolean; refresh: number; className?: string;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const {currency:platformCurrency, billingMode:platformBillingMode, unit:platformUnit} = usePlatformCurrency();
  const base = `/api/v1/workspaces/${project}/spending-limit`;
  const unitBase = `/api/v1/workspaces/${project}/units/limit`;
  const readCachedAccounts = (tok: string, path: string) => {
    try {
      const cached = peekCachedGet<{ data: SpendingAccount[] }>(tok, path);
      return cached ? checked(cached) : null;
    } catch {
      return null; // A corrupt cache entry is optional; the fetch below reports failures.
    }
  };
  const initialAccounts = readCachedAccounts(token, base);
  const [accounts, setAccounts] = useState<SpendingAccount[] | null>(() => initialAccounts);
  const [unitLimit, setUnitLimit] = useState<WorkspaceUnitLimit | null>(() => peekCachedGet<{ data: WorkspaceUnitLimit }>(token, unitBase)?.data ?? null);
  const [, setUnitHistory] = useState<UnitLimitHistoryEntry[]>(() => {
    const cached = peekCachedGet<{ data: UnitLimitHistoryEntry[] }>(token, `${unitBase}/history?limit=10`);
    return Array.isArray(cached?.data) ? cached.data : [];
  });
  const [editingUnit, setEditingUnit] = useState(false);
  const [unitAmount, setUnitAmount] = useState('');
  const [unitSaving, setUnitSaving] = useState(false);
  const [unitSaveError, setUnitSaveError] = useState('');
  const [unitSaved, setUnitSaved] = useState(false);
  const [reload, setReload] = useState(0);
  const [loading, setLoading] = useState(() => !initialAccounts);
  const [error, setError] = useState(false);
  const [unitReadError, setUnitReadError] = useState(false);
  const [editing, setEditing] = useState<SpendingAccount | null>(null);
  const [amount, setAmount] = useState('');
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState('');
  const [reloadRequired, setReloadRequired] = useState(false);
  const [saved, setSaved] = useState(false);
  const saveController = useRef<AbortController | null>(null);
  const readGeneration = useRef(0);
  const unitTriggerRef = useRef<HTMLButtonElement | null>(null);
  const currencyTriggerRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const closingCurrencyRef = useRef<string | null>(null);
  const loadedScope = useRef(`${token}:${base}`);
  const lastTrigger = useRef({ reload: 0, refresh });
  useEffect(() => () => { saveController.current?.abort(); }, [token, base]);
  useEffect(() => {
    const controller = new AbortController();
    const nextScope = `${token}:${base}`;
    const scopeChanged = loadedScope.current !== nextScope;
    const nextCached = readCachedAccounts(token, base);
    if (scopeChanged) {
      loadedScope.current = nextScope;
      readGeneration.current += 1;
      setAccounts(nextCached);
      setUnitLimit(peekCachedGet<{ data: WorkspaceUnitLimit }>(token, unitBase)?.data ?? null);
      const nextHistory = peekCachedGet<{ data: UnitLimitHistoryEntry[] }>(token, `${unitBase}/history?limit=10`);
      setUnitHistory(Array.isArray(nextHistory?.data) ? nextHistory.data : []);
      setEditing(null); setEditingUnit(false); setSaved(false); setUnitSaved(false); setSaveError(''); setUnitSaveError(''); setReloadRequired(false);
    }
    const force = lastTrigger.current.reload !== reload || lastTrigger.current.refresh !== refresh;
    lastTrigger.current = { reload, refresh };
    const generation = readGeneration.current;
    setLoading(force || nextCached === null); setError(false); setUnitReadError(false);
    const creditsConfigured = platformBillingMode === 'credits' || Boolean(platformUnit);
    void cachedGet<{data: SpendingAccount[]}>(token, base, { signal: controller.signal, force })
      .then(result => {
        if (!controller.signal.aborted && generation === readGeneration.current) {
          setAccounts(checked(result));
          setReloadRequired(false);
        }
      })
      .catch(() => { markCachedStale(token, base); if (!controller.signal.aborted) setError(true); })
      .finally(() => { if (!controller.signal.aborted) setLoading(false); });
    if (creditsConfigured) {
      void cachedGet<{data: WorkspaceUnitLimit}>(token, unitBase, { signal: controller.signal, force })
        .then(result => {
          if (!controller.signal.aborted && generation === readGeneration.current && result?.data) {
            setUnitLimit(result.data);
          }
        })
        .catch(cause => {
          if (controller.signal.aborted) return;
          // 404 means branded credit units are not configured for this workspace.
          if (cause instanceof VendorRequestError && cause.status === 404) return;
          setUnitReadError(true);
        });
      void cachedGet<{data: UnitLimitHistoryEntry[]}>(token, `${unitBase}/history?limit=10`, { signal: controller.signal, force })
        .then(result => {
          if (!controller.signal.aborted && generation === readGeneration.current && Array.isArray(result?.data)) {
            setUnitHistory(result.data);
          }
        })
        .catch(cause => {
          if (controller.signal.aborted) return;
          // 404 means branded credit units are not configured for this workspace.
          if (cause instanceof VendorRequestError && cause.status === 404) return;
          setUnitReadError(true);
        });
    }
    return () => controller.abort();
  }, [token, base, unitBase, reload, refresh, platformBillingMode, platformUnit]);
  function edit(account: SpendingAccount) {
    if (reloadRequired || loading || error || saving) return;
    closingCurrencyRef.current = account.currency;
    setEditing(account); setAmount(account.limit_nanos === null ? '' : amountFromNanos(account.limit_nanos));
    setSaveError(''); setSaved(false);
  }
  async function save(event: FormEvent) {
    event.preventDefault();
    if (!editing || saving || loading || error || !canConfigure || reloadRequired) return;
    let nanos: string;
    try {
      nanos = /^0+(?:\.0{1,9})?$/.test(amount.trim()) ? '0' : amountToNanos(amount);
      if (BigInt(nanos) < BigInt(editing.committed_nanos)) throw new Error('The limit must cover current charges and reserved requests.');
    } catch (reason) { setSaveError(reason instanceof Error ? reason.message : 'Enter a valid amount.'); return; }
    const controller = new AbortController(); saveController.current = controller;
    setSaving(true); setSaveError('');
    try {
      await request(token, `${base}/${editing.currency}`, 'PUT', {limit_nanos: nanos, expected_revision: editing.revision ?? '0'}, controller.signal);
      if (!controller.signal.aborted) { setEditing(null); setSaved(true); setReload(value => value + 1); }
    } catch (reason) {
      if (!controller.signal.aborted) {
        const belowUsed =
          reason instanceof VendorRequestError &&
          (reason.errorType === 'spending_limit_below_committed' || reason.status === 402);
        const stale = !belowUsed && reason instanceof VendorRequestError && reason.status === 409;
        const unconfirmed = writeMayHaveCommitted(reason);
        // A read started before this failure cannot confirm the write outcome.
        if (stale || unconfirmed) readGeneration.current += 1;
        setReloadRequired(stale || unconfirmed);
        setSaveError(
          belowUsed
            ? 'The limit must cover current charges and reserved requests.'
            : stale
              ? 'The limit or reserved spending changed. Reload before editing again.'
              : unconfirmed
                ? 'Could not confirm the saved spending limit. Reload limits before editing again.'
                : 'Could not save the spending limit. Check your access and current spending, then try again.',
        );
      }
    } finally { if (!controller.signal.aborted) setSaving(false); }
  }
  async function saveUnitLimit(limitAtoms: string | null) {
    if (!unitLimit || unitSaving || !canConfigure) return;
    setUnitSaving(true); setUnitSaveError(''); setUnitSaved(false);
    try {
      await request(token, unitBase, 'PUT', {
        limit_atoms: limitAtoms,
        expected_revision: unitLimit.revision ?? '0',
        idempotency_key: crypto.randomUUID(),
      });
      setEditingUnit(false);
      setUnitSaved(true);
      setReload(value => value + 1);
    } catch (reason) {
      setUnitSaveError(reason instanceof Error ? reason.message : 'Could not save the Credits spending limit.');
    } finally {
      setUnitSaving(false);
    }
  }
  function submitUnitLimit(event: FormEvent) {
    event.preventDefault();
    if (!unitLimit) return;
    try {
      const atoms = /^0+(?:\.0{1,9})?$/.test(unitAmount.trim()) ? '0' : unitAmountToAtoms(unitAmount, true);
      if (BigInt(atoms) < BigInt(unitLimit.committed_atoms)) {
        throw new Error('The Credits limit must cover current workspace charges and reserved requests.');
      }
      void saveUnitLimit(atoms);
    } catch (reason) {
      setUnitSaveError(reason instanceof Error ? reason.message : 'Enter a valid Credits amount.');
    }
  }
  const activeUnit = unitLimit?.unit ?? (platformUnit ? { definition_revision: platformUnit.revision, name: platformUnit.name, display_precision: platformUnit.display_precision, atoms_per_unit: platformUnit.atoms_per_unit } : null);
  const activeUnitName = activeUnit?.name ?? uiT("Credits");
  const activeUnitPrecision = activeUnit?.display_precision ?? 2;
  const amountValid = (() => {
    const value = amount.trim();
    if (!value) return false;
    try {
      if (/^0+(?:\.0{1,9})?$/.test(value)) return true;
      amountToNanos(value);
      return true;
    } catch {
      return false;
    }
  })();

  return <section aria-label={uiT("Workspace spending limits")} className={className ?? "mt-8 space-y-4"}>
    <div className="space-y-1"><h2 className="text-base font-semibold">{uiT("Spending limits")}</h2><p className="text-sm text-muted-foreground">{uiT("Lifetime limits include charges and reserved requests.")}</p></div>
    {error && <Alert variant="destructive"><AlertTitle>{uiT("Spending limits unavailable")}</AlertTitle><AlertDescription>{uiT("Could not load this workspace’s spending limits.")}<Button variant="outline" onClick={() => setReload(value => value + 1)}>{uiT("Retry spending limits")}</Button></AlertDescription></Alert>}
    {unitReadError && <Alert variant="destructive"><AlertTitle>{uiT("Credits spending limit unavailable")}</AlertTitle><AlertDescription>{uiT("Could not refresh the Credits spending limit. The last loaded value is still shown.")}<Button variant="outline" onClick={() => setReload(value => value + 1)}>{uiT("Retry Credits limit")}</Button></AlertDescription></Alert>}
    {unitLimit && (activeUnit || platformBillingMode === 'credits' || unitLimit.limit_atoms !== null || BigInt(unitLimit.committed_atoms || '0') > 0n) && (
      <div className="space-y-3 py-2" aria-label={uiT("Workspace Credits spending limit")}>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h3 className="font-medium">{activeUnitName}</h3>
            <p className="text-sm text-muted-foreground">
              {unitLimit.limit_atoms === null
                ? uiF("No workspace {0} limit set ({1} committed).", [activeUnitName, formatUnitAtoms(unitLimit.committed_atoms, activeUnitName, activeUnitPrecision)])
                : uiF("{0} committed of {1}{2}", [formatUnitAtoms(unitLimit.committed_atoms, activeUnitName, activeUnitPrecision), formatUnitAtoms(unitLimit.limit_atoms, activeUnitName, activeUnitPrecision), unitLimit.remaining_atoms !== null ? uiF(" · {0} remaining", [formatUnitAtoms(unitLimit.remaining_atoms, activeUnitName, activeUnitPrecision)]) : ''])}
            </p>
          </div>
          {canConfigure && (
            <Button
              ref={unitTriggerRef}
              type="button"
              variant="outline"
              size="sm"
              disabled={unitSaving}
              onClick={() => {
                setUnitAmount(unitLimit.limit_atoms === null ? '' : unitAmountFromAtoms(unitLimit.limit_atoms, activeUnitPrecision));
                setUnitSaveError('');
                setUnitSaved(false);
                setEditingUnit(true);
              }}
            >
              {unitLimit.limit_atoms === null ? uiF("Set {0} limit", [activeUnitName]) : uiF("Edit {0} limit", [activeUnitName])}
            </Button>
          )}
        </div>
        {unitSaved && <p role="status" className="text-sm text-muted-foreground">{activeUnitName}{" "}{uiT("spending limit saved.")}</p>}
      </div>
    )}
    {!platformCurrency && <p className="text-sm text-muted-foreground">{uiT("Spending limits will be available after the platform currency is configured in Admin.")}</p>}
    {loading && !accounts && <ListRowsSkeleton rows={2} label={uiT("Loading spending limits…")} />}
    {!error && accounts?.length === 0 && !loading && <Empty className="min-h-40"><EmptyHeader><EmptyMedia variant="icon"><IconCurrencyDollar size={18} aria-hidden="true" /></EmptyMedia><EmptyDescription>{uiT("No billing currency is available yet.")}</EmptyDescription></EmptyHeader></Empty>}
    {!error && accounts?.filter(account => account.currency === platformCurrency || account.limit_nanos !== null || BigInt(account.committed_nanos) > 0n).map(account => (
      <div key={account.currency} className="space-y-2 py-2">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h3 className="font-medium">{account.currency}</h3>
            <p className="text-sm text-muted-foreground">
              {account.limit_nanos === null
                ? uiT("No workspace limit set.")
                : uiF("{0} committed of {1}", [money(account.committed_nanos, account.currency), money(account.limit_nanos, account.currency)])}
            </p>
          </div>
          {canConfigure && account.currency === platformCurrency && (
            <Button
              ref={element => {
                currencyTriggerRefs.current[account.currency] = element;
              }}
              type="button"
              variant="outline"
              size="sm"
              disabled={saving || reloadRequired}
              aria-label={uiF("{0} {1} spending limit", [account.limit_nanos === null ? uiT("Add") : uiT("Edit"), account.currency])}
              onClick={() => edit(account)}
            >
              {account.limit_nanos === null ? uiT("Add limit") : uiT("Edit limit")}
            </Button>
          )}
        </div>
      </div>
    ))}
    {saved && <p role="status" className="text-sm text-muted-foreground">{uiT("Spending limit saved.")}</p>}
    <Dialog
      open={editing !== null}
      onOpenChange={open => {
        if (!open && !saving && !reloadRequired) {
          setEditing(null);
          setSaveError('');
        }
      }}
    >
      <DialogContent
        onCloseAutoFocus={event => {
          const currency = closingCurrencyRef.current;
          const trigger = currency ? currencyTriggerRefs.current[currency] : null;
          if (trigger?.isConnected) {
            event.preventDefault();
            trigger.focus();
          }
        }}
      >
        {editing && (
          <>
            <DialogHeader>
              <DialogTitle>
                {uiF("{0} {1} spending limit", [editing.limit_nanos === null ? uiT("Add") : uiT("Edit"), editing.currency])}
              </DialogTitle>
              <DialogDescription>
                {uiT("No periodic reset. A zero limit blocks new paid requests.")}
              {" "}{uiT("Saving a spending limit retains audit history and prevents deleting this workspace, even without requests.")}</DialogDescription>
            </DialogHeader>
            <form onSubmit={save} className="grid gap-4">
              <div className="space-y-2">
                <Label htmlFor="workspace-spending-amount">{uiF("Lifetime limit ({0})", [editing.currency])}</Label>
                <Input
                  autoFocus
                  id="workspace-spending-amount"
                  inputMode="decimal"
                  value={amount}
                  disabled={saving || reloadRequired}
                  onChange={event => setAmount(event.target.value)}
                  aria-describedby="workspace-spending-help"
                  aria-invalid={Boolean(amount.trim()) && !amountValid}
                  required
                />
                {Boolean(amount.trim()) && !amountValid && (
                  <p role="alert" className="text-sm text-destructive">{uiT("Enter a valid amount with up to 9 decimal places.")}</p>
                )}
              </div>
              {saveError && <p role="alert" className="text-sm text-destructive">{uiT(saveError)}</p>}
              <DialogFooter>
                <Button
                  type="button"
                  variant="outline"
                  disabled={saving || reloadRequired}
                  onClick={() => {
                    setEditing(null);
                    setSaveError('');
                  }}
                >
                  {uiT("Cancel")}
                </Button>
                {reloadRequired ? (
                  <Button
                    type="button"
                    disabled={loading}
                    onClick={() => {
                      setEditing(null);
                      setSaveError('');
                      setReload(value => value + 1);
                    }}
                  >
                    {uiT("Reload limits")}
                  </Button>
                ) : (
                  <Button type="submit" disabled={saving || loading || !amountValid}>
                    {saving ? uiT("Saving…") : uiT("Save limit")}
                  </Button>
                )}
              </DialogFooter>
            </form>
          </>
        )}
      </DialogContent>
    </Dialog>
    <Dialog
      open={editingUnit && Boolean(unitLimit)}
      onOpenChange={open => {
        if (!open && !unitSaving) {
          setEditingUnit(false);
          setUnitSaveError('');
        }
      }}
    >
      <DialogContent
        onCloseAutoFocus={event => {
          if (unitTriggerRef.current?.isConnected) {
            event.preventDefault();
            unitTriggerRef.current.focus();
          }
        }}
      >
        {unitLimit && (
          <>
            <DialogHeader>
              <DialogTitle>
                {unitLimit.limit_atoms === null ? uiF("Set {0} limit", [activeUnitName]) : uiF("Edit {0} limit", [activeUnitName])}
              </DialogTitle>
              <DialogDescription>
                {uiT("No periodic reset. A zero limit blocks new paid requests in")}{" "}{activeUnitName}.
              {" "}{uiT("Saving a spending limit retains audit history and prevents deleting this workspace, even without requests.")}</DialogDescription>
            </DialogHeader>
            <form onSubmit={submitUnitLimit} className="grid gap-4">
              <div className="space-y-2">
                <Label htmlFor="workspace-unit-spending-amount">{uiF("Lifetime limit ({0})", [activeUnitName])}</Label>
                <Input
                  autoFocus
                  id="workspace-unit-spending-amount"
                  inputMode="decimal"
                  value={unitAmount}
                  disabled={unitSaving}
                  onChange={event => setUnitAmount(event.target.value)}
                  required
                />
              </div>
              {unitSaveError && <p role="alert" className="text-sm text-destructive">{uiT(unitSaveError)}</p>}
              <DialogFooter>
                {unitLimit.limit_atoms !== null && (
                  <Button
                    type="button"
                    variant="ghost"
                    className="sm:mr-auto"
                    disabled={unitSaving || loading}
                    onClick={() => void saveUnitLimit(null)}
                  >
                    {uiT("Set unlimited")}
                  </Button>
                )}
                <Button
                  type="button"
                  variant="outline"
                  disabled={unitSaving}
                  onClick={() => {
                    setEditingUnit(false);
                    setUnitSaveError('');
                  }}
                >
                  {uiT("Cancel")}
                </Button>
                <Button type="submit" disabled={unitSaving || !unitAmount.trim()}>
                  {unitSaving ? uiT("Saving…") : uiT("Save Credits limit")}
                </Button>
              </DialogFooter>
            </form>
          </>
        )}
      </DialogContent>
    </Dialog>
  </section>;
}
