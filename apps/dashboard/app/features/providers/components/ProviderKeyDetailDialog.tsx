import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import type { ProviderConnection } from '../api';
import { sanitizeAuthorizedDestination } from './ProviderConnectionDetailsDialog';
import {
  formatKeyIdentity,
  formatLastUsedStamp,
  formatShortClock,
  isKeyVerifying,
  localizeCredentialErrorCode,
  optionalOperationalNote,
} from './key-display';
import type { ProviderDiscoveryReceipt } from './ProviderDiscoveryDialog';

/**
 * BP1 (.155, 431) + BR1 (.158, 439): Single-level per-credential detail dialog.
 * - Displays strictly verified, already-loaded history scoped to THIS key with zero
 *   network probes, zero mutations, and zero cost on open.
 * - Shows `Last replacement` ONLY for a real replacement operation (`active_job.operation
 *   === 'replace'` OR `credential_effective_revision > 1` with `credential_rotated_at`);
 *   NEVER infers a replacement from an initial connect (version 1), retry, or re-check.
 * - Shows added time ONCE (no duplicate header timestamp).
 * - Shows purchase-agreement status when a verified key is not yet serving due to missing terms.
 */
export default function ProviderKeyDetailDialog({
  open,
  connection,
  siblings,
  providerName,
  fallbackOrdinal = 1,
  awaitingPricing = false,
  pricingSavedVerifying = false,
  discoveryReceipt = null,
  onClose,
  onCloseAutoFocus,
}: {
  open: boolean;
  connection: ProviderConnection;
  siblings: ReadonlyArray<ProviderConnection>;
  providerName?: string | null;
  fallbackOrdinal?: number;
  awaitingPricing?: boolean;
  pricingSavedVerifying?: boolean;
  discoveryReceipt?: ProviderDiscoveryReceipt | null;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const identity = formatKeyIdentity(connection, locale, fallbackOrdinal);
  const alias = optionalOperationalNote(connection, providerName);

  const destination = sanitizeAuthorizedDestination(connection.api_base);
  const hasDistinctDestinations =
    siblings.length > 1 &&
    new Set(siblings.map(s => sanitizeAuthorizedDestination(s.api_base)).filter(Boolean)).size > 1;

  // 1. Last successful use (kept strictly separate from automated verification/re-checks)
  const lastUsedLabel = connection.last_used_at
    ? uiF('{0} · Call succeeded', [formatLastUsedStamp(connection.last_used_at, locale)])
    : uiT('Not used yet', '尚未使用');

  // 2. Automatic re-check / revalidation history or active schedule
  const revalidationRow = (() => {
    if (connection.cooling_down) {
      const nextClock = formatShortClock(connection.revalidation_next_check_at, locale);
      if (connection.revalidation_checking) {
        return uiT('Re-checking automatically now', '正在自动复查');
      }
      if (nextClock) {
        return uiF('Scheduled automatic re-check at {0}', [nextClock]);
      }
      return uiT('Awaiting automatic re-check', '等待自动复查');
    }
    if (connection.last_revalidation_at && connection.last_revalidation_outcome === 'recovered') {
      return uiF('{0} · Original key available', [
        formatLastUsedStamp(connection.last_revalidation_at, locale),
      ]);
    }
    if (connection.last_revalidation_at) {
      return formatLastUsedStamp(connection.last_revalidation_at, locale);
    }
    return null;
  })();

  // 3. Latest replacement / rotation outcome — ONLY for a real `replace` operation!
  // BR1 (.158, 439): NEVER infer a replacement from initial `connect` (credential_effective_revision === 1)!
  const hasRealRotation =
    (connection.credential_effective_revision ?? 1) > 1 && Boolean(connection.credential_rotated_at);
  const replacementRow = (() => {
    const replaceJob =
      connection.active_job?.operation === 'replace' ? connection.active_job : null;
    if (replaceJob) {
      const stamp = formatLastUsedStamp(
        replaceJob.finished_at || replaceJob.started_at,
        locale,
      );
      if (replaceJob.status === 'failed') {
        const summary = connection.enabled
          ? uiT('New key failed verification; original key unchanged', '新密钥未通过验证，原密钥未变')
          : uiT('New key failed verification; key remains paused', '新密钥未通过验证，原密钥保持暂停');
        return stamp ? `${stamp} · ${summary}` : summary;
      }
      if (replaceJob.status === 'queued' || replaceJob.status === 'running') {
        const summary = uiT('Verifying new key; original key unchanged', '正在验证新密钥，原密钥未变');
        return stamp ? `${stamp} · ${summary}` : summary;
      }
      if (replaceJob.status === 'succeeded') {
        const summary = uiT('Replaced with new key', '已替换为新密钥');
        return stamp ? `${stamp} · ${summary}` : summary;
      }
    }
    if (hasRealRotation && connection.credential_rotated_at) {
      const stamp = formatLastUsedStamp(connection.credential_rotated_at, locale);
      const summary = uiT('Replaced with new key', '已替换为新密钥');
      return stamp ? `${stamp} · ${summary}` : summary;
    }
    return null;
  })();

  // 4. Added timestamp (shown ONCE in the detail card — 439)
  const addedLabel = connection.created_at
    ? formatLastUsedStamp(connection.created_at, locale)
    : null;

  // 5. Known non-serving reason when verified key awaits purchase agreement (BR1 439)
  const agreementState: 'saving' | 'missing' | null = pricingSavedVerifying
    ? 'saving'
    : awaitingPricing && connection.enabled
      ? 'missing'
      : null;

  // Optional active diagnostic note (localized structured code only; never raw secrets/IDs)
  const currentErrorCode =
    connection.last_verification_error_code ||
    (connection.active_job?.operation !== 'replace' ? connection.pending_error_code : null);
  const diagnosticNote =
    !isKeyVerifying(connection) && currentErrorCode
      ? localizeCredentialErrorCode(currentErrorCode, locale, {
          paused: !connection.enabled,
        })
      : null;

  const discoveryStatus =
    discoveryReceipt && connection.enabled ? discoveryReceipt.status : null;

  return (
    <Dialog open={open} onOpenChange={next => { if (!next) onClose(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={onCloseAutoFocus}>
        <DialogHeader>
          <DialogTitle>{uiT('Key details', '密钥详情')}</DialogTitle>
          <DialogDescription className="sr-only">
            {identity}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4 text-sm">
          <div className="space-y-0.5">
            <p className="font-semibold text-foreground break-words">{identity}</p>
            {providerName && (
              <p className="text-xs text-muted-foreground break-words">{providerName}</p>
            )}
            {alias && (
              <p className="text-xs text-muted-foreground break-words">{alias}</p>
            )}
            {hasDistinctDestinations && destination && (
              <p className="text-xs text-muted-foreground break-all">{destination}</p>
            )}
          </div>

          <div className="divide-y divide-border overflow-hidden rounded-xl border border-border bg-card">
            <div className="px-4 py-3 space-y-0.5">
              <p className="font-medium text-foreground">{uiT('Last used', '最近使用')}</p>
              <p className="text-xs text-muted-foreground tabular-nums break-words">
                {lastUsedLabel}
              </p>
            </div>

            {revalidationRow && (
              <div className="px-4 py-3 space-y-0.5">
                <p className="font-medium text-foreground">
                  {uiT('Automatic re-check', '自动复查')}
                </p>
                <p className="text-xs text-muted-foreground tabular-nums break-words">
                  {revalidationRow}
                </p>
              </div>
            )}

            {replacementRow && (
              <div className="px-4 py-3 space-y-0.5">
                <p className="font-medium text-foreground">
                  {uiT('Last replacement', '上次替换')}
                </p>
                <p className="text-xs text-muted-foreground tabular-nums break-words">
                  {replacementRow}
                </p>
              </div>
            )}

            {addedLabel && (
              <div className="px-4 py-3 space-y-0.5">
                <p className="font-medium text-foreground">{uiT('Added', '添加时间')}</p>
                <p className="text-xs text-muted-foreground tabular-nums whitespace-nowrap">
                  {addedLabel}
                </p>
              </div>
            )}

            {agreementState && (
              <div className="px-4 py-3 space-y-0.5">
                <p className="font-medium text-foreground">
                  {uiT('Purchase agreement', '采购约定')}
                </p>
                <p className="text-xs text-muted-foreground break-words">
                  {agreementState === 'saving'
                    ? uiT('Saved, checking models', '已保存，正在核对模型')
                    : uiT('Not confirmed yet', '尚未确认')}
                </p>
              </div>
            )}
          </div>

          {diagnosticNote && (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {diagnosticNote}
            </p>
          )}
          {discoveryStatus === 'timeout' && (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {uiT(
                'Model list lookup timed out and will retry automatically.',
                '模型列表查询超时，系统将自动重试。',
              )}
            </p>
          )}
          {discoveryStatus === 'rate_limited' && (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {uiT(
                'Model list lookup was rate-limited and will retry automatically.',
                '模型列表查询受限，系统将自动重试。',
              )}
            </p>
          )}
          {discoveryStatus === 'region_restricted' && (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {uiT(
                'Model list lookup is restricted in the current region.',
                '当前区域暂不支持查询该来源的模型列表。',
              )}
            </p>
          )}
        </div>

        <DialogFooter>
          <Button type="button" onClick={onClose} className="w-full sm:w-auto">
            {uiT('Close', '关闭')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
