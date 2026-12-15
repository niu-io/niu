import { useRef, useState, type FormEvent } from 'react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { ProviderRequestError, request, writeMayHaveCommitted } from '@/features/providers/api';
import { blockInputEnterSubmit } from '@/features/retail-pricing/text-diff';
import { amountFromNanos, amountToNanos, formatUnitAmountText, money } from '@/lib/money';
import { notifyFundingChanged } from '@/shell/payment-readiness';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import type { CustomerBalance, IssuedCustomerBalanceGrant, PlatformCustomerCreditSummary, PlatformCustomerReadinessSummary, PlatformCustomerServiceReadiness, PreparedCustomerBalanceGrant } from '@niu-io/sdk/admin';

const PASSWORD_ALPHABET = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%^&*';

export function generateStrongPassword(length = 18): string {
  const bytes = new Uint8Array(length);
  crypto.getRandomValues(bytes);
  let result = '';
  for (let i = 0; i < length; i += 1) {
    result += PASSWORD_ALPHABET[bytes[i] % PASSWORD_ALPHABET.length];
  }
  return result;
}

/** Reject ASCII C0 (U+0000–U+001F), DEL (U+007F), and C1 (U+0080–U+009F) control characters in single-line customer notes. */
export function hasControlCharacters(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) return true;
  }
  return false;
}

export type CompanyOwnerSummary = { name: string; email: string | null };
export type CompanyWorkspaceSummary = {
  id: string;
  name: string;
  slug: string | null;
  created_at: string;
  deactivated_at?: string | null;
  deactivated_reason?: string | null;
};
export type CompanyMemberSummary = {
  id: string;
  name: string;
  email: string | null;
  role: string;
  project_id: string | null;
  created_at: string;
};
export type CompanyTransactionSummary = {
  id: string;
  kind: string;
  currency: string;
  amount_nanos: string;
  created_at: string;
  reverses_entry_id: string | null;
};

export type Company = {
  organization_id: string;
  organization_name: string;
  account_kind?: 'personal' | 'organization';
  slug?: string;
  created_at?: string;
  deactivated_at?: string | null;
  deactivated_reason?: string | null;
  owner?: CompanyOwnerSummary | null;
  workspace_count?: number;
  member_count?: number;
  custom_price_count?: number;
  workspaces?: CompanyWorkspaceSummary[];
  members?: CompanyMemberSummary[];
  recent_transactions?: CompanyTransactionSummary[];
  accounts: CustomerBalance[];
  credits?: PlatformCustomerCreditSummary | null;
  service_readiness?: PlatformCustomerServiceReadiness;
};

export function isPersonalCustomer(company: Pick<Company, 'account_kind' | 'organization_name'>): boolean {
  return company.account_kind === 'personal' || company.organization_name?.trim() === 'Personal workspace';
}

export function customerDisplayName(
  company: Pick<Company, 'account_kind' | 'organization_name' | 'owner'>,
  uiT: (en: string, zh?: string) => string,
): string {
  const raw = company.organization_name?.trim() ?? '';
  if (isPersonalCustomer(company)) {
    const ownerName = company.owner?.name?.trim();
    if (ownerName) return ownerName;
    if (raw && raw !== 'Personal workspace') return raw;
    const ownerEmail = company.owner?.email?.trim();
    if (ownerEmail) return ownerEmail;
    return uiT('Default account', '默认账户');
  }
  return raw || uiT('Unnamed company');
}

export type AccountPage = {
  data: Company[];
  next_after: string | null;
  readiness_summary?: PlatformCustomerReadinessSummary;
};
export type Editor = {
  kind: 'topup' | 'credit' | 'grant' | 'history' | 'correction' | 'units';
  company: Company;
  account: CustomerBalance | null;
  prepared?: PreparedCustomerBalanceGrant;
  gift?: IssuedCustomerBalanceGrant;
};

export async function loadCustomerCompany(token: string, customerId: string, signal?: AbortSignal): Promise<Company | null> {
  try {
    const response = await request<{ data: Company }>(
      token,
      `/api/v1/admin/customers/${encodeURIComponent(customerId)}`,
      'GET',
      undefined,
      signal,
    );
    return response.data ?? null;
  } catch (failure) {
    if (failure instanceof ProviderRequestError && failure.status === 404) {
      return null;
    }
    throw failure;
  }
}

export function formatCustomerShortDate(iso: string | undefined, locale: string): string {
  if (!iso) return '—';
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) return '—';
  return new Intl.DateTimeFormat(locale === 'zh-CN' ? 'zh-CN' : 'en-US', {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
  }).format(parsed);
}

export function formatCustomerDateTime(
  iso: string | undefined,
  locale: string,
  timeZone?: string,
): string {
  if (!iso) return '—';
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) return '—';
  const options: Intl.DateTimeFormatOptions = {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    ...(timeZone ? { timeZone } : {}),
  };
  try {
    return new Intl.DateTimeFormat(locale === 'zh-CN' ? 'zh-CN' : 'en-US', options).format(parsed);
  } catch {
    return new Intl.DateTimeFormat(locale === 'zh-CN' ? 'zh-CN' : 'en-US', {
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    }).format(parsed);
  }
}

export function transactionKindLabel(kind: string, uiT: (en: string, zh?: string) => string): string {
  switch (kind) {
    case 'funding':
      return uiT('Top-up', '充值');
    case 'noncash_grant':
      return uiT('Noncash grant', '非现金赠金');
    case 'grant_correction':
      return uiT('Grant correction', '赠金更正');
    case 'charge':
      return uiT('Usage charge', '调用扣费');
    case 'refund':
      return uiT('Refund', '退款');
    case 'funding_reversal':
      return uiT('Reversal', '冲正');
    case 'adjustment':
      return uiT('Adjustment', '调账');
    default:
      return kind;
  }
}

export function memberRoleLabel(role: string, uiT: (en: string, zh?: string) => string): string {
  if (role === 'owner') return uiT('Owner', '所有者');
  if (role === 'admin') return uiT('Administrator', '管理员');
  return uiT('Viewer', '只读成员');
}

/** Company-level Credits summary. */
export function CreditsSummaryCell({ credits }: { credits: PlatformCustomerCreditSummary | null }) {
  const { t: uiT, format: uiF } = useUILocale();
  if (!credits) return <span className="text-muted-foreground" aria-label={uiT("No Credits balance")}>—</span>;
  return (
    <div className="space-y-0.5">
      <p className="whitespace-nowrap tabular-nums">{formatUnitAmountText(credits.available, credits.name)}</p>
      {credits.additional_units > 0 && (
        <p className="text-xs text-muted-foreground">
          {credits.additional_units === 1
            ? uiF("+{0} other unit", [credits.additional_units])
            : uiF("+{0} other units", [credits.additional_units])}
        </p>
      )}
    </div>
  );
}

/** Compare-and-set approval never posts funds; unknown outcomes require reread. */
export function CreditEditor({
  token,
  editor,
  onClose,
  onSaved,
}: {
  token: string;
  editor: Editor;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t: uiT } = useUILocale();
  const { company, account } = editor;
  const openerRef = useRef<HTMLElement | null>(document.activeElement instanceof HTMLElement ? document.activeElement : null);
  const { currency: platformCurrency } = usePlatformCurrency();
  const currency = account?.currency ?? platformCurrency;
  type CreditMode = 'prepaid' | 'fixed' | 'unlimited';
  const initialMode: CreditMode = account?.unlimited_credit
    ? 'unlimited'
    : account && BigInt(account.credit_limit_nanos) > 0n
      ? 'fixed'
      : 'prepaid';
  const [creditMode, setCreditMode] = useState<CreditMode>(initialMode);
  const [amount, setAmount] = useState(() => {
    const raw = account?.credit_limit_nanos ?? '0';
    return BigInt(raw) > 0n ? amountFromNanos(raw) : '';
  });
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const [uncertain, setUncertain] = useState(false);
  const [unlimitedConfirmed, setUnlimitedConfirmed] = useState(Boolean(account?.unlimited_credit));

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (pending || uncertain) return;
    let nanos = '0';
    const unlimitedCredit = creditMode === 'unlimited';
    if (unlimitedCredit && !account?.unlimited_credit && !unlimitedConfirmed) {
      setError(uiT('Confirm uncapped credit risk before enabling unlimited credit.', '启用无限授信前请先勾选确认无上限欠费风险。'));
      return;
    }
    if (!/^[A-Z]{3}$/.test(currency)) {
      setError('Configure the platform currency in Admin → Settings before approving credit.');
      return;
    }
    if (creditMode === 'fixed') {
      try {
        if (!amount.trim()) throw new Error();
        nanos = amountToNanos(amount, false);
        if (BigInt(nanos) <= 0n) throw new Error();
      } catch {
        setError(uiT('Enter a positive credit limit amount (at most nine decimal places).', '请填写大于 0 的固定授信金额（最多 9 位小数）。'));
        return;
      }
    }
    setPending(true);
    setError('');
    try {
      const result = await request<{ data: { revision: string } }>(
        token,
        `/api/v1/organizations/${encodeURIComponent(company.organization_id)}/billing/accounts/${currency}/policy`,
        'PUT',
        {
          credit_limit_nanos: nanos,
          unlimited_credit: unlimitedCredit,
          warning_threshold_nanos: account?.warning_threshold_nanos ?? null,
          expected_revision: account?.policy_revision ?? '0',
        },
      );
      if (!result?.data?.revision || BigInt(result.data.revision) !== BigInt(account?.policy_revision ?? '0') + 1n) {
        throw new Error('Credit approval could not be confirmed.');
      }
      notifyFundingChanged(company.organization_id);
      onSaved();
    } catch (reason) {
      if (writeMayHaveCommitted(reason)) {
        setUncertain(true);
        setError('Approval outcome is unconfirmed. Close this dialog and refresh accounts before another change.');
      } else {
        setError(`${reason instanceof Error ? reason.message : 'Credit approval failed.'} Refresh accounts if another administrator changed this policy.`);
      }
    } finally {
      setPending(false);
    }
  }

  let preview: string | null = null;
  let proposedCreditNanos: bigint | null = null;
  if (creditMode === 'unlimited') {
    preview = uiT('Unlimited credit', '无限授信');
  } else if (creditMode === 'prepaid') {
    preview = currency ? money('0', currency) : '0';
    proposedCreditNanos = 0n;
  } else {
    try {
      const parsed = amountToNanos(amount, true);
      proposedCreditNanos = BigInt(parsed);
      preview = money(parsed, currency);
    } catch {
      /* Invalid input is explained on submit. */
    }
  }

  const postedNanos = BigInt(account?.balance_nanos ?? '0');
  const debtNanos = postedNanos < 0n ? -postedNanos : 0n;
  const reservedNanos = BigInt(account?.reserved_nanos ?? '0');
  const currentSpendableLabel = !account
    ? currency ? money('0', currency) : '0'
    : account.unlimited_credit
      ? uiT('Unlimited', '无上限')
      : money(account.available_nanos, currency);
  const projectedSpendableLabel =
    creditMode === 'unlimited'
      ? uiT('Unlimited', '无上限')
      : proposedCreditNanos !== null && currency
        ? money((postedNanos - reservedNanos + proposedCreditNanos > 0n ? postedNanos - reservedNanos + proposedCreditNanos : 0n).toString(), currency)
        : uiT('Enter a valid amount');
  const potentialExposureLabel =
    creditMode === 'unlimited'
      ? uiT('Uncapped unpaid exposure', '无上限潜在欠款风险')
      : proposedCreditNanos !== null && currency
        ? money((debtNanos > proposedCreditNanos ? debtNanos : proposedCreditNanos).toString(), currency)
        : '—';

  const currentCreditLabel = !account
    ? uiT('No currency account')
    : account.unlimited_credit
      ? uiT('Unlimited credit', '无限授信')
      : money(account.credit_limit_nanos, currency);

  return (
    <Dialog open onOpenChange={open => { if (!open && !pending) onClose(); }}>
      <DialogContent
        onCloseAutoFocus={event => {
          if (openerRef.current?.isConnected) {
            event.preventDefault();
            openerRef.current.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{uiT("Set approved credit")}</DialogTitle>
          <DialogDescription>
            {customerDisplayName(company, uiT)}{" "}
            {uiT(
              "· Configure prepaid, fixed credit limit, or unlimited credit (for self-use and postpaid accounts). It does not change the posted balance.",
              "· 配置预付费、固定授信额度或无限授信（适用于自用及后付费账号）。修改授信不会改变当前账面余额。",
            )}
          </DialogDescription>
        </DialogHeader>
        <div className="grid grid-cols-2 gap-3 rounded-lg bg-muted/40 p-3.5 text-sm">
          <div>
            <p className="text-xs text-muted-foreground">{uiT("Current debt / arrears", "当前欠款")}</p>
            <p className={`font-medium tabular-nums ${debtNanos > 0n ? 'text-destructive' : ''}`}>
              {currency ? money(debtNanos.toString(), currency) : '—'}
            </p>
          </div>
          <div>
            <p className="text-xs text-muted-foreground">{uiT("In-flight reservations", "在途预留")}</p>
            <p className="font-medium tabular-nums">{currency ? money(reservedNanos.toString(), currency) : '—'}</p>
          </div>
          <div>
            <p className="text-xs text-muted-foreground">{uiT("Spendable now → after", "当前可花 → 变更后可花")}</p>
            <p className="font-medium tabular-nums">{currentSpendableLabel} → {projectedSpendableLabel}</p>
          </div>
          <div>
            <p className="text-xs text-muted-foreground">{uiT("Maximum unpaid exposure", "最大潜在欠款敞口")}</p>
            <p className={`font-medium tabular-nums ${creditMode === 'unlimited' ? 'text-destructive' : ''}`}>
              {potentialExposureLabel}
            </p>
          </div>
          <div>
            <p className="text-xs text-muted-foreground">{uiT("Current credit")}</p>
            <p className="font-medium">{currentCreditLabel}</p>
          </div>
          <div>
            <p className="text-xs text-muted-foreground">{uiT("New credit")}</p>
            <p className="font-medium">{preview ?? uiT("Enter a valid amount")}</p>
          </div>
        </div>
        <form className="space-y-4" onKeyDown={blockInputEnterSubmit} onSubmit={event => void submit(event)}>
          <p className="text-sm text-muted-foreground">{uiT("Currency:")}{" "}{currency || uiT("configure in Admin")}</p>
          <div className="grid gap-2">
            <Label>{uiT("Credit mode", "授信方式")}</Label>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
              <Button
                type="button"
                variant="outline"
                size="sm"
                aria-pressed={creditMode === 'prepaid'}
                disabled={pending || uncertain}
                onClick={() => { setCreditMode('prepaid'); setError(''); }}
              >
                {uiT("Prepaid ($0)", "预付费（$0）")}
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                aria-pressed={creditMode === 'fixed'}
                disabled={pending || uncertain}
                onClick={() => { setCreditMode('fixed'); setError(''); }}
              >
                {uiT("Credit limit", "固定授信")}
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                aria-pressed={creditMode === 'unlimited'}
                disabled={pending || uncertain}
                onClick={() => { setCreditMode('unlimited'); setError(''); }}
              >
                {uiT("Unlimited credit", "无限授信")}
              </Button>
            </div>
          </div>
          {creditMode === 'fixed' && (
            <div className="grid gap-2">
              <Label htmlFor="approved-credit">{uiT("Approved credit limit")}</Label>
              <Input
                id="approved-credit"
                inputMode="decimal"
                value={amount}
                disabled={pending || uncertain}
                onChange={event => {
                  setAmount(event.target.value);
                  setError('');
                }}
              />
              <p className="text-sm text-muted-foreground">{uiT("Allows negative balance up to this amount. Existing request liabilities must still settle.", "允许余额透支至此上限；进行中的请求负债仍会正常结算。")}</p>
            </div>
          )}
          {creditMode === 'prepaid' && (
            <p className="text-sm text-muted-foreground">
              {uiT("Requires positive prepaid balance before paid requests can run.", "调用付费模型前需先充值保持正余额。")}
            </p>
          )}
          {creditMode === 'unlimited' && (
            <div className="space-y-2.5 rounded-lg border border-destructive/40 bg-destructive/5 p-3">
              <p className="text-sm text-foreground">
                {uiT(
                  "Allows continuous negative balance without payment-gateway setup (recommended for self-use and internal teams). Workspace and API key spending limits remain enforced.",
                  "允许持续欠费记账，无需配置在线收款网关（推荐自用及内部团队使用）；工作空间与 API 密钥消费限额继续生效。",
                )}
              </p>
              {!account?.unlimited_credit && (
                <div className="flex items-start gap-2">
                  <Checkbox
                    id="confirm-unlimited-credit"
                    checked={unlimitedConfirmed}
                    disabled={pending || uncertain}
                    onCheckedChange={checked => { setUnlimitedConfirmed(checked === true); setError(''); }}
                  />
                  <Label htmlFor="confirm-unlimited-credit" className="text-xs font-normal leading-snug">
                    {uiT(
                      "I acknowledge this account will have no monetary credit cap until switched back to prepaid or a fixed limit.",
                      "我已知晓该客户账号在切换回预付费或固定额度前将无账面透支上限。",
                    )}
                  </Label>
                </div>
              )}
            </div>
          )}
          {error && <Alert variant="destructive"><AlertDescription>{uiT(error)}</AlertDescription></Alert>}
          <div className="flex justify-end gap-2">
            <Button type="button" variant="outline" disabled={pending} onClick={onClose}>{uiT("Cancel")}</Button>
            <Button type="submit" disabled={pending || uncertain}>{pending ? uiT("Saving…") : uiT("Save credit policy")}</Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export const CUSTOMER_ACCOUNTS_PATH = '/api/v1/admin/customers?limit=50';
