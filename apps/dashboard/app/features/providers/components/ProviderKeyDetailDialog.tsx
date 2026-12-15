import { useEffect, useMemo, useState } from 'react';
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
import {
  listProviderProcurementTerms,
  ProviderRequestError,
  type ProviderConnection,
  type ProviderProcurementTermsListResponse,
} from '../api';
import {
  formatDurableCheckTime,
  resolveKeyAgreementReadback,
} from '@/features/provider-business/key-agreement-readback';
import { joinReadableNames } from '@/features/provider-business/agreement-scope';
import { isScheduledTimeDue } from '../useScheduledDueRefresh';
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
 * BP1 (.155, 431) + BR1 (.158, 439) + BV1 (.163, 449): Single-level per-credential detail dialog.
 * - Shared identically by Overview result cards, Provider Directory, and Provider Detail page.
 * - Reads back authoritative purchase agreement, scope, schedule, and readiness status
 *   strictly from the server (`GET /api/v1/admin/providers/:id/terms`) for THIS exact
 *   account, key, and credential revision; reconciles across reload, focus, and auth changes.
 * - Zero upstream probes, zero mutations, and zero cost on open; hides commercial terms
 *   immediately if administrator authorization is revoked (401/403).
 * - Shows `Last replacement` ONLY for a real replacement operation (`active_job.operation
 *   === 'replace'` OR `credential_effective_revision > 1` with `credential_rotated_at`).
 */
export default function ProviderKeyDetailDialog({
  open,
  token,
  providerId,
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
  token?: string;
  providerId?: string;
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
  const [termsResponse, setTermsResponse] = useState<ProviderProcurementTermsListResponse | null>(null);
  const [termsUnauthorized, setTermsUnauthorized] = useState(false);

  // BV1 (449): Fetch authoritative server agreement + per-key readiness on open,
  // focus, and connection-update broadcasts; never rely on typed drafts or sibling keys.
  useEffect(() => {
    if (!open || !token || !providerId) return;
    let activeController: AbortController | null = null;
    const load = () => {
      activeController?.abort();
      const controller = new AbortController();
      activeController = controller;
      void listProviderProcurementTerms(token, providerId, controller.signal)
        .then(res => {
          if (controller.signal.aborted) return;
          setTermsUnauthorized(false);
          setTermsResponse(res);
        })
        .catch(err => {
          if (controller.signal.aborted) return;
          if (err instanceof ProviderRequestError && (err.status === 401 || err.status === 403)) {
            setTermsUnauthorized(true);
            setTermsResponse(null);
          }
        });
    };
    load();
    const onFocus = () => {
      if (document.visibilityState === 'hidden') return;
      load();
    };
    window.addEventListener('focus', onFocus);
    window.addEventListener('niu:provider-connections-updated', load);
    document.addEventListener('visibilitychange', onFocus);
    return () => {
      activeController?.abort();
      window.removeEventListener('focus', onFocus);
      window.removeEventListener('niu:provider-connections-updated', load);
      document.removeEventListener('visibilitychange', onFocus);
    };
  }, [open, token, providerId, connection.id, connection.credential_effective_revision]);

  const readback = useMemo(
    () =>
      termsUnauthorized
        ? null
        : resolveKeyAgreementReadback({
            termsResponse,
            vendorId: connection.id,
            credentialVersion: connection.credential_effective_revision ?? null,
            locale,
          }),
    [termsResponse, termsUnauthorized, connection.id, connection.credential_effective_revision, locale],
  );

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

  // 5. Authoritative purchase agreement & progress rows (BV1 449 / BR1 439)
  const showMissingAgreementFallback =
    !readback?.hasAgreement &&
    !termsUnauthorized &&
    (readback?.readinessFact === 'missing_agreement' ||
      (awaitingPricing && connection.enabled && !pricingSavedVerifying));
  const showSavedCheckingFallback =
    !readback?.hasAgreement && !termsUnauthorized && pricingSavedVerifying;

  const showAwaitingOfficialRefRow =
    !termsUnauthorized &&
    (readback?.readinessFact === 'awaiting_official_reference' ||
      ((discoveryReceipt?.awaiting_official_reference_models ?? 0) > 0 &&
        readback?.readinessFact !== 'ready' &&
        readback?.readinessFact !== 'checking_pricing' &&
        readback?.readinessFact !== 'verifying'));

  const showCheckingPricingRow =
    !termsUnauthorized && readback?.readinessFact === 'checking_pricing';
  const showVerifyingModelsRow =
    !termsUnauthorized && readback?.readinessFact === 'verifying';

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
            {/* BV1 (449) + BY1 (454–455): Authoritative server purchase agreement readback with exact scope */}
            {readback?.hasAgreement && readback.agreementLine && (
              <div className="px-4 py-3 space-y-0.5" data-testid="key-detail-agreement">
                <p className="font-medium text-foreground">
                  {uiT('Purchase agreement', '采购约定')}
                </p>
                <p className="text-xs text-muted-foreground break-words">
                  {readback.agreementLine}
                </p>
                {readback.scopeCoverageNote && (
                  <p className="text-xs text-muted-foreground break-words">
                    {readback.scopeCoverageNote}
                  </p>
                )}
                {readback.scopeVisibleNames.length > 0 && (
                  <p className="text-xs text-muted-foreground break-words">
                    {joinReadableNames(readback.scopeVisibleNames, locale)}
                  </p>
                )}
                {readback.scopeHiddenNames.length > 0 && (
                  <details className="pt-0.5 text-xs">
                    <summary className="cursor-pointer font-medium text-foreground">
                      {uiF('Show {0} more models', [readback.scopeHiddenNames.length])}
                    </summary>
                    <p className="mt-1 text-muted-foreground break-words">
                      {joinReadableNames(readback.scopeHiddenNames, locale)}
                    </p>
                  </details>
                )}
                {readback.scheduleNote && (
                  <p className="text-xs text-muted-foreground break-words">
                    {readback.scheduleNote}
                  </p>
                )}
                {readback.exceptionNote && (
                  <p className="text-xs text-muted-foreground break-words">
                    {readback.exceptionNote}
                  </p>
                )}
              </div>
            )}

            {showAwaitingOfficialRefRow && (
              <div className="px-4 py-3 space-y-0.5" data-testid="key-detail-awaiting-official-ref">
                <p className="font-medium text-foreground">
                  {uiT('Awaiting official list price', '等待官方报价')}
                </p>
                <p className="text-xs text-muted-foreground break-words">
                  {readback?.hasScheduledRetry
                    ? uiT(
                        'Will activate automatically once official pricing is confirmed. No need to enter it again.',
                        '报价确认后自动接入，无需重复填写。',
                      )
                    : uiT(
                        'Waiting for official list price confirmation. No need to enter it again.',
                        '等待官方报价确认，无需重复填写。',
                      )}
                </p>
              </div>
            )}

            {!termsUnauthorized && (readback?.pricingCheckedAt || readback?.pricingNextCheckAt) && (() => {
              const checkNowMs = Date.now();
              const checkedLabel = formatDurableCheckTime(readback.pricingCheckedAt, locale, checkNowMs);
              const nextDue = isScheduledTimeDue(readback.pricingNextCheckAt, checkNowMs);
              const nextLabel = nextDue
                ? null
                : formatDurableCheckTime(readback.pricingNextCheckAt, locale, checkNowMs);
              if (!checkedLabel && !nextLabel && !(nextDue && readback.pricingNextCheckAt)) return null;
              return (
                <div className="px-4 py-3 space-y-0.5 tabular-nums" data-testid="key-detail-pricing-check-times">
                  {checkedLabel && (
                    <p className="font-medium text-foreground">
                      {uiF('Last checked {0}', [checkedLabel])}
                    </p>
                  )}
                  {nextLabel ? (
                    <p className="text-xs text-muted-foreground">
                      {uiF('Next automatic check {0}', [nextLabel])}
                    </p>
                  ) : nextDue && readback.pricingNextCheckAt ? (
                    <p className="text-xs text-muted-foreground">
                      {uiT('Waiting for next automatic check', '等待下一次自动核对')}
                    </p>
                  ) : null}
                </div>
              );
            })()}

            {showCheckingPricingRow && (
              <div className="px-4 py-3 space-y-0.5">
                <p className="font-medium text-foreground">
                  {uiT('Checking pricing', '正在核对报价')}
                </p>
                <p className="text-xs text-muted-foreground break-words">
                  {uiT(
                    'Will verify and activate automatically once pricing is confirmed.',
                    '核对完成后将自动验证并接入。',
                  )}
                </p>
              </div>
            )}

            {showVerifyingModelsRow && (
              <div className="px-4 py-3 space-y-0.5">
                <p className="font-medium text-foreground">
                  {uiT('Verifying models', '正在验证模型')}
                </p>
                <p className="text-xs text-muted-foreground break-words">
                  {uiT(
                    'Will serve new requests once live verification succeeds.',
                    '实时验证通过后将自动开始提供服务。',
                  )}
                </p>
              </div>
            )}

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

            {(showMissingAgreementFallback || showSavedCheckingFallback) && (
              <div className="px-4 py-3 space-y-0.5">
                <p className="font-medium text-foreground">
                  {uiT('Purchase agreement', '采购约定')}
                </p>
                <p className="text-xs text-muted-foreground break-words">
                  {showSavedCheckingFallback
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
