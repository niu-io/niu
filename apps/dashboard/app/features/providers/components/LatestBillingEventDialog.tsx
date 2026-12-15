import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { money } from '@/lib/money';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { formatDiscoveryTimestamp } from './ProviderDiscoveryDialog';

export type SettledBillingEventSummary = {
  vendor_id?: string | null;
  key_ordinal?: number | null;
  attempt_reference?: string | null;
  workspace_name?: string | null;
  occurred_at: string;
  model_id: string;
  prompt_tokens: number;
  completion_tokens: number;
  cached_prompt_tokens?: number;
  reasoning_completion_tokens?: number;
  currency: string;
  amount_nanos: string;
  waived?: boolean;
  settlement?: string;
};

/**
 * Single-level dialog displaying ONE latest settled customer usage event
 * (M1 145 / W1 213–214). Distinguishes settled $0.00 waiver from billed debit.
 * Excludes upstream costs, margin, holds, technical probes, and unresolved traffic.
 */
export default function LatestBillingEventDialog({
  open,
  providerName,
  event,
  onClose,
  onCloseAutoFocus,
}: {
  open: boolean;
  providerName: string;
  event: SettledBillingEventSummary | null;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  if (!event) return null;

  const numLocale = locale === 'zh-CN' ? 'zh-CN' : 'en-US';
  const promptText = uiF('{0} tokens', [event.prompt_tokens.toLocaleString(numLocale)]);
  const completionText = uiF('{0} tokens', [event.completion_tokens.toLocaleString(numLocale)]);
  const amountDisplay = money(event.amount_nanos, event.currency);
  const occurredLabel = formatDiscoveryTimestamp(event.occurred_at, locale, uiT);

  return (
    <Dialog open={open} onOpenChange={next => { if (!next) onClose(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={onCloseAutoFocus}>
        <DialogHeader>
          <DialogTitle>{uiT('Latest call', '最近一次调用')}</DialogTitle>
          <DialogDescription className="sr-only">
            {providerName}
          </DialogDescription>
        </DialogHeader>

        <dl className="divide-y divide-border text-sm">
          {event.workspace_name && (
            <div className="flex items-baseline justify-between gap-4 py-2.5">
              <dt className="text-muted-foreground">{uiT('Workspace', '工作空间')}</dt>
              <dd className="text-right font-medium text-foreground">{event.workspace_name}</dd>
            </div>
          )}
          <div className="flex items-baseline justify-between gap-4 py-2.5">
            <dt className="text-muted-foreground">{uiT('Model', '模型')}</dt>
            <dd className="min-w-0 break-all text-right font-medium text-foreground">
              {event.model_id}
            </dd>
          </div>
          <div className="flex items-baseline justify-between gap-4 py-2.5">
            <dt className="text-muted-foreground">{uiT('Input', '输入')}</dt>
            <dd className="text-right font-medium tabular-nums text-foreground">{promptText}</dd>
          </div>
          <div className="flex items-baseline justify-between gap-4 py-2.5">
            <dt className="text-muted-foreground">{uiT('Output', '输出')}</dt>
            <dd className="text-right font-medium tabular-nums text-foreground">{completionText}</dd>
          </div>
          <div className="flex items-baseline justify-between gap-4 py-2.5">
            <dt className="text-muted-foreground">{uiT('Actual charge', '实际扣款')}</dt>
            <dd className="text-right font-semibold tabular-nums text-foreground">
              {amountDisplay}
            </dd>
          </div>
          <div className="flex items-baseline justify-between gap-4 py-2.5">
            <dt className="text-muted-foreground">{uiT('Settlement', '结算')}</dt>
            <dd className="text-right font-medium text-foreground">
              {occurredLabel
                ? `${uiT('Settled', '已完成')} · ${occurredLabel}`
                : uiT('Settled', '已完成')}
            </dd>
          </div>
        </dl>

        <DialogFooter>
          <Button type="button" onClick={onClose}>
            {uiT('Close', '关闭')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
