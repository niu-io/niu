import { useEffect, useRef, useState, type FormEvent } from 'react';
import { IconCheck, IconChevronDown, IconCopy, IconExternalLink } from '@tabler/icons-react';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { request, writeMayHaveCommitted } from '@/features/providers/api';
import { blockInputEnterSubmit } from '@/features/retail-pricing/text-diff';
import { amountToNanos, money } from '@/lib/money';
import { notifyFundingChanged } from '@/shell/payment-readiness';
import type { Editor } from './page';

type TopupFlowMode = 'payment_order' | 'external_receipt';
type ExternalReceiptChannel = 'bank_transfer' | 'offline_settlement';

const RECEIPT_CHANNELS: Array<{ value: ExternalReceiptChannel; labelEn: string; labelZh: string }> = [
  { value: 'bank_transfer', labelEn: 'Bank transfer receipt', labelZh: '银行转账回单' },
  { value: 'offline_settlement', labelEn: 'Offline settlement receipt', labelZh: '线下收款凭证' },
];

type PaymentMethodOption = {
  id: string;
  provider: string;
  label: string;
  currencies: string[];
  simulated?: boolean;
};

type SubmittedReceipt = {
  currency: string;
  amount_nanos: string;
  channel: ExternalReceiptChannel;
  payment_reference: string;
};

type CreatedPaymentOrder = {
  id: string;
  status: string;
  currency: string;
  amount_nanos: string;
  checkout_url?: string | null;
  provider_payment_url?: string | null;
};

/**
 * Separates (1) creating a pending online payment order (zero balance increase until
 * payment provider verification completes) from (2) recording an already-received
 * external bank/offline receipt (requires real receipt reference; never defaults to
 * non-cash test funding or asks the operator to invent an idempotency key).
 */
export function TopupEditor({ token, editor, onClose, onSaved }: { token: string; editor: Editor; onClose: () => void; onSaved: () => void }) {
  const { t: uiT } = useUILocale();
  const { currency: platformCurrency } = usePlatformCurrency();
  const { company, account } = editor;
  const openerRef = useRef<HTMLElement | null>(document.activeElement instanceof HTMLElement ? document.activeElement : null);
  const currency = account?.currency ?? platformCurrency;

  const [mode, setMode] = useState<TopupFlowMode>('payment_order');
  const [amount, setAmount] = useState('');

  // Mode 1: Pending online payment order (real payment methods only — never mock/simulated as cash)
  const [methodsLoading, setMethodsLoading] = useState(true);
  const [paymentMethods, setPaymentMethods] = useState<PaymentMethodOption[]>([]);
  const [selectedMethodId, setSelectedMethodId] = useState('');
  const orderIdemKeyRef = useRef<string>(crypto.randomUUID());
  const [createdOrder, setCreatedOrder] = useState<CreatedPaymentOrder | null>(null);
  const [copiedUrl, setCopiedUrl] = useState(false);

  // Mode 2: Confirmed external bank/offline cash receipt
  const [channel, setChannel] = useState<ExternalReceiptChannel>('bank_transfer');
  const [reference, setReference] = useState('');
  const [attempt, setAttempt] = useState<SubmittedReceipt | null>(null);

  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    const controller = new AbortController();
    setMethodsLoading(true);
    void request<{ data: PaymentMethodOption[] }>(
      token,
      `/api/v1/organizations/${encodeURIComponent(company.organization_id)}/billing/payment-methods`,
      'GET',
      undefined,
      controller.signal,
    )
      .then(res => {
        if (controller.signal.aborted) return;
        // Strictly exclude simulated/mock payment methods from real cash payment orders.
        const realMethods = (Array.isArray(res?.data) ? res.data : []).filter(
          item =>
            !item.simulated &&
            item.provider !== 'mock' &&
            (!currency || !Array.isArray(item.currencies) || item.currencies.length === 0 || item.currencies.includes(currency)),
        );
        setPaymentMethods(realMethods);
        if (realMethods.length > 0) {
          setSelectedMethodId(realMethods[0].id);
        } else {
          // If no online payment gateway is configured, guide smoothly to confirmed external receipt.
          setMode('external_receipt');
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) {
          setPaymentMethods([]);
          setMode('external_receipt');
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setMethodsLoading(false);
      });
    return () => controller.abort();
  }, [token, company.organization_id, currency]);

  const locked = pending || !!attempt || !!createdOrder;
  const selectedMethod = paymentMethods.find(m => m.id === selectedMethodId) ?? paymentMethods[0] ?? null;
  const selectedChannel = RECEIPT_CHANNELS.find(item => item.value === channel) ?? RECEIPT_CHANNELS[0];

  async function submitOrder(event: FormEvent) {
    event.preventDefault();
    if (pending || createdOrder) return;
    if (!/^[A-Z]{3}$/.test(currency)) {
      setError(uiT('Configure the platform currency in Admin → Settings first.', '请先在平台设置中配置平台币种。'));
      return;
    }
    if (!selectedMethod) {
      setError(uiT('No real online payment channel is configured. Switch to "Record received receipt" for bank transfers.', '当前未配置在线收款渠道，银行转账或线下收款请切换至「登记已有收款」。'));
      return;
    }
    let nanos: string;
    try {
      nanos = amountToNanos(amount);
      if (BigInt(nanos) <= 0n) throw new Error();
    } catch {
      setError(uiT('Enter a positive amount with at most nine decimal places.', '请输入大于 0 的金额（最多 9 位小数）。'));
      return;
    }
    setPending(true);
    setError('');
    try {
      const result = await request<{ data: CreatedPaymentOrder }>(
        token,
        `/api/v1/organizations/${encodeURIComponent(company.organization_id)}/billing/topups`,
        'POST',
        {
          amount_nanos: nanos,
          currency,
          payment_method: selectedMethod.id,
          idempotency_key: orderIdemKeyRef.current,
          return_url: `${window.location.origin}/admin/customers/${encodeURIComponent(company.slug || company.organization_id)}`,
        },
      );
      setCreatedOrder(result.data);
      orderIdemKeyRef.current = crypto.randomUUID();
    } catch (reason) {
      setError(
        reason instanceof Error
          ? reason.message
          : uiT('Could not create pending payment order. Retry without creating a duplicate order.', '未能创建待支付订单，可安全重试且不会重复建单。'),
      );
    } finally {
      setPending(false);
    }
  }

  async function submitReceipt(event: FormEvent) {
    event.preventDefault();
    if (pending) return;
    let payload = attempt;
    if (!payload) {
      if (!/^[A-Z]{3}$/.test(currency)) {
        setError(uiT('Configure the platform currency in Admin → Settings before recording a receipt.', '请先在平台设置中配置平台币种。'));
        return;
      }
      let nanos: string;
      try {
        nanos = amountToNanos(amount);
        if (BigInt(nanos) <= 0n) throw new Error();
      } catch {
        setError(uiT('Enter a positive received amount with at most nine decimal places.', '请输入大于 0 的实收金额（最多 9 位小数）。'));
        return;
      }
      const trimmedRef = reference.trim();
      const hasControlChar = [...trimmedRef].some(ch => {
        const code = ch.codePointAt(0) ?? 0;
        return code <= 0x1f || (code >= 0x7f && code <= 0x9f);
      });
      if (!trimmedRef || trimmedRef.length > 200 || hasControlChar) {
        setError(uiT('Enter the bank transfer or settlement receipt number (required, up to 200 characters).', '请填写银行回单号或线下收款凭证编号（必填，最多 200 字符）。'));
        return;
      }
      payload = {
        currency,
        amount_nanos: nanos,
        channel,
        payment_reference: trimmedRef,
      };
      setAttempt(payload);
    }
    setPending(true);
    setError('');
    const endpoint = `/api/v1/organizations/${encodeURIComponent(company.organization_id)}/billing/funding/settled`;
    try {
      const result = await request<{ data: { recorded: boolean } }>(token, endpoint, 'POST', payload);
      if (result?.data?.recorded !== true) {
        throw new Error(uiT('Receipt recording could not be confirmed.', '未能确认收款入账结果。'));
      }
      notifyFundingChanged(company.organization_id);
      onSaved();
    } catch (reason) {
      if (writeMayHaveCommitted(reason)) {
        try {
          await new Promise(resolve => window.setTimeout(resolve, 600));
          const recovered = await request<{ data: { recorded: boolean } }>(token, endpoint, 'POST', payload);
          if (recovered?.data?.recorded === true) {
            notifyFundingChanged(company.organization_id);
            onSaved();
            return;
          }
        } catch {
          // Keep exact locked receipt payload for safe retry.
        }
        const message = reason instanceof Error ? reason.message : uiT('Recording failed.', '登记失败。');
        setError(`${message} ${uiT('Connection dropped; click retry to reconcile this exact receipt without crediting twice.', '网络中断，点击重试将按原凭证核对，绝不重复入账。')}`);
      } else {
        setAttempt(null);
        setError(reason instanceof Error ? reason.message : uiT('Could not record receipt.', '无法登记收款凭证。'));
      }
    } finally {
      setPending(false);
    }
  }

  let balancePreview: string | null = null;
  try {
    const delta = BigInt(amountToNanos(amount));
    if (delta > 0n) {
      balancePreview = money((BigInt(account?.balance_nanos ?? '0') + delta).toString(), currency);
    }
  } catch {
    /* Validation explains invalid amounts on submit. */
  }

  const checkoutUrl = createdOrder?.checkout_url || createdOrder?.provider_payment_url || '';

  return (
    <Dialog open onOpenChange={open => { if (!open && !pending) onClose(); }}>
      <DialogContent
        className="sm:max-w-lg"
        onCloseAutoFocus={event => {
          if (openerRef.current?.isConnected) {
            event.preventDefault();
            openerRef.current.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{uiT('Customer top-up & cash receipt', '客户充值与收款登记')}</DialogTitle>
          <DialogDescription>
            {company.organization_name || uiT('Unnamed company')} · {currency}
            {mode === 'payment_order'
              ? uiT(' · Creates a pending online payment order. Customer balance only increases after the payment provider confirms payment.', ' · 创建待支付在线订单，客户完成支付并经收款渠道核实后才会入账。')
              : uiT(' · Records an external cash receipt that has already arrived in your bank or settlement account. Noncash gifts belong in "Grant noncash balance".', ' · 登记已实际到账的银行转账或线下收款凭证（立即入账并优先冲抵欠款）。非现金赠金请使用「发放赠金」。')}
          </DialogDescription>
        </DialogHeader>

        {!createdOrder && (
          <fieldset className="grid grid-cols-2 gap-2 border-0 p-0 m-0" aria-label={uiT('Top-up mode', '充值方式')}>
            <Button
              type="button"
              size="sm"
              variant="outline"
              aria-pressed={mode === 'payment_order'}
              disabled={locked}
              onClick={() => { setMode('payment_order'); setError(''); }}
            >
              {uiT('Create pending payment order', '创建待支付订单')}
            </Button>
            <Button
              type="button"
              size="sm"
              variant="outline"
              aria-pressed={mode === 'external_receipt'}
              disabled={locked}
              onClick={() => { setMode('external_receipt'); setError(''); }}
            >
              {uiT('Record received receipt', '登记已有收款')}
            </Button>
          </fieldset>
        )}

        {createdOrder ? (
          <div className="space-y-4">
            <Alert>
              <AlertDescription className="space-y-1">
                <p className="font-medium text-foreground">
                  {uiT('Pending payment order created — balance has NOT changed yet.', '已创建待支付订单——客户余额尚未增加。')}
                </p>
                <p className="text-xs text-muted-foreground">
                  {money(createdOrder.amount_nanos, createdOrder.currency)} · {uiT('Balance will credit automatically once the payment provider confirms settlement.', '待客户完成支付且收款渠道核验到账后自动入账。')}
                </p>
              </AlertDescription>
            </Alert>
            {checkoutUrl && (
              <div className="space-y-2">
                <Label>{uiT('Payment link for customer', '客户支付链接')}</Label>
                <code className="block break-all rounded-md border border-border/60 bg-muted/40 p-2.5 font-mono text-xs select-all">
                  {checkoutUrl}
                </code>
                <div className="flex flex-wrap gap-2">
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    onClick={() => {
                      void navigator.clipboard.writeText(checkoutUrl).then(() => {
                        setCopiedUrl(true);
                        window.setTimeout(() => setCopiedUrl(false), 1800);
                      }).catch(() => { /* clipboard unavailable; link remains selectable */ });
                    }}
                  >
                    {copiedUrl ? <IconCheck size={14} aria-hidden="true" /> : <IconCopy size={14} aria-hidden="true" />}
                    <span>{copiedUrl ? uiT('Copied', '已复制') : uiT('Copy payment link', '复制支付链接')}</span>
                  </Button>
                  <Button asChild size="sm" variant="outline">
                    <a href={checkoutUrl} target="_blank" rel="noreferrer">
                      <IconExternalLink size={14} aria-hidden="true" />
                      <span>{uiT('Open checkout', '打开支付页')}</span>
                    </a>
                  </Button>
                </div>
              </div>
            )}
            <DialogFooter>
              <Button type="button" onClick={onClose}>{uiT('Done', '完成')}</Button>
            </DialogFooter>
          </div>
        ) : mode === 'payment_order' ? (
          <form className="space-y-4" onKeyDown={blockInputEnterSubmit} onSubmit={event => void submitOrder(event)}>
            <div className="grid grid-cols-2 gap-4 border-b pb-3 text-sm">
              <div>
                <p className="text-xs text-muted-foreground">{uiT('Current posted balance', '当前账面余额')}</p>
                <p className="font-medium tabular-nums">{account ? money(account.balance_nanos, currency) : money('0', currency)}</p>
              </div>
              <div>
                <p className="text-xs text-muted-foreground">{uiT('After payment confirms', '支付核实后预计余额')}</p>
                <p className="font-medium tabular-nums">{balancePreview ?? uiT('Enter an amount', '请输入金额')}</p>
              </div>
            </div>

            {methodsLoading ? (
              <p className="text-xs text-muted-foreground">{uiT('Checking configured online payment channels…', '正在检查已配置的在线收款渠道…')}</p>
            ) : paymentMethods.length === 0 ? (
              <Alert>
                <AlertDescription>
                  {uiT(
                    'No live online payment provider is configured yet (non-cash demo channels are excluded). Configure Stripe/Alipay/WeChat Pay in Settings → Payments, or switch to "Record received receipt" for bank transfers.',
                    '当前尚未配置真实在线收款渠道（非现金演示通道不会作为收款渠道）。请在设置 → 支付中配置收款渠道，或切换到「登记已有收款」录入银行回单。',
                  )}
                </AlertDescription>
              </Alert>
            ) : (
              <>
                <div className="space-y-2">
                  <Label htmlFor="topup-order-amount">{uiT('Order amount in', '订单金额')} {currency}</Label>
                  <Input
                    id="topup-order-amount"
                    inputMode="decimal"
                    placeholder="100.00"
                    value={amount}
                    disabled={locked}
                    onChange={event => { setAmount(event.target.value); setError(''); }}
                  />
                </div>
                <div className="space-y-2">
                  <Label>{uiT('Online payment channel', '在线收款渠道')}</Label>
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button type="button" variant="outline" className="w-full justify-between font-normal" disabled={locked}>
                        <span>{selectedMethod?.label || selectedMethod?.provider}</span>
                        <IconChevronDown size={16} aria-hidden="true" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="start">
                      <DropdownMenuRadioGroup value={selectedMethodId} onValueChange={setSelectedMethodId}>
                        {paymentMethods.map(item => (
                          <DropdownMenuRadioItem key={item.id} value={item.id}>
                            {item.label || item.provider}
                          </DropdownMenuRadioItem>
                        ))}
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </div>
              </>
            )}

            {error && (
              <Alert variant="destructive">
                <AlertDescription>{error}</AlertDescription>
              </Alert>
            )}
            <DialogFooter>
              <Button type="button" variant="outline" disabled={pending} onClick={onClose}>
                {uiT('Cancel')}
              </Button>
              <Button type="submit" disabled={pending || paymentMethods.length === 0 || !amount.trim()}>
                {pending ? uiT('Creating order…', '正在创建订单…') : uiT('Create pending order', '创建待支付订单')}
              </Button>
            </DialogFooter>
          </form>
        ) : (
          <form className="space-y-4" onKeyDown={blockInputEnterSubmit} onSubmit={event => void submitReceipt(event)}>
            <div className="grid grid-cols-2 gap-4 border-b pb-3 text-sm">
              <div>
                <p className="text-xs text-muted-foreground">{uiT('Posted balance', '当前账面余额')}</p>
                <p className="font-medium tabular-nums">{account ? money(account.balance_nanos, currency) : money('0', currency)}</p>
              </div>
              <div>
                <p className="text-xs text-muted-foreground">{uiT('After recording receipt', '登记收款后余额')}</p>
                <p className="font-medium tabular-nums">{balancePreview ?? uiT('Enter an amount', '请输入金额')}</p>
              </div>
            </div>
            <div className="space-y-2">
              <Label htmlFor="topup-amount">{uiT('Received amount in', '实收金额')} {currency}</Label>
              <Input
                id="topup-amount"
                inputMode="decimal"
                placeholder="100.00"
                value={amount}
                disabled={locked}
                onChange={event => { setAmount(event.target.value); setError(''); }}
              />
            </div>
            <div className="space-y-2">
              <Label>{uiT('Receipt channel', '收款方式')}</Label>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button type="button" variant="outline" className="w-full justify-between font-normal" disabled={locked} aria-label={uiT('Receipt channel', '收款方式')}>
                    <span>{uiT(selectedChannel.labelEn, selectedChannel.labelZh)}</span>
                    <IconChevronDown size={16} aria-hidden="true" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  <DropdownMenuRadioGroup value={channel} onValueChange={value => setChannel(value as ExternalReceiptChannel)}>
                    {RECEIPT_CHANNELS.map(item => (
                      <DropdownMenuRadioItem key={item.value} value={item.value}>
                        {uiT(item.labelEn, item.labelZh)}
                      </DropdownMenuRadioItem>
                    ))}
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
            <div className="space-y-2">
              <Label htmlFor="topup-reference">{uiT('Bank / settlement receipt number', '银行回单号 / 收款凭证号')}</Label>
              <Input
                id="topup-reference"
                maxLength={200}
                required
                placeholder={uiT('Enter the verified bank slip or settlement reference', '填写已核实的银行回单号或收款凭证编号')}
                value={reference}
                disabled={locked}
                onChange={event => { setReference(event.target.value); setError(''); }}
              />
              <p className="text-xs text-muted-foreground">
                {uiT('Must match an actual received payment voucher. Duplicate submission of the same receipt number will not credit twice.', '请填写实际到账的收款凭证编号；重复提交同一回单号不会重复入账。')}
              </p>
            </div>
            {error && (
              <Alert variant="destructive">
                <AlertDescription>{error}</AlertDescription>
              </Alert>
            )}
            <DialogFooter>
              <Button type="button" variant="outline" disabled={pending} onClick={onClose}>
                {uiT('Cancel')}
              </Button>
              <Button type="submit" disabled={pending || !amount.trim() || !reference.trim()}>
                {pending
                  ? uiT('Recording…', '正在登记…')
                  : attempt
                    ? uiT('Retry same receipt', '按原凭证重试')
                    : uiT('Confirm & record receipt', '确认已收款并入账')}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}
