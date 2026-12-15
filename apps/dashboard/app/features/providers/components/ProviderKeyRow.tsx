import { useRef, useState, type Ref } from 'react';
import { IconDots } from '@tabler/icons-react';
import { useLocale } from '@/shell/ui-locale';
import { Button } from '@/components/ui/button';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { isBuiltinPresetConnection, type ProviderConnection } from '../api';
import {
  describeKeyStatus,
  formatKeyIdentity,
  formatLastUsedStamp,
  hasDuplicateSuffix,
  isKeyVerifying,
  optionalOperationalNote,
} from './key-display';
import ProviderKeyDetailDialog from './ProviderKeyDetailDialog';
import {
  formatShortDiscoveryTime,
  type ProviderDiscoveryReceipt,
} from './ProviderDiscoveryDialog';

export type ProviderKeyRowProps = {
  token?: string;
  providerId?: string;
  connection: ProviderConnection;
  siblings: ReadonlyArray<ProviderConnection>;
  providerName?: string | null;
  providerSlug?: string | null;
  fallbackOrdinal?: number;
  highlighted?: boolean;
  showAddedTimestamp?: boolean;
  busy?: boolean;
  awaitingPricing?: boolean;
  awaitingOfficialReference?: boolean;
  checkingPricing?: boolean;
  pricingSavedVerifying?: boolean;
  discoveryReceipt?: ProviderDiscoveryReceipt | null;
  nowMs?: number;
  rowRef?: Ref<HTMLLIElement>;
  onOpenDiscoveryResult?: (trigger: HTMLButtonElement | null) => void;
  onAddPurchasePrice?: (connection: ProviderConnection, trigger: HTMLButtonElement | null) => void;
  onReplace: (connection: ProviderConnection, trigger: HTMLButtonElement | null) => void;
  onPause: (connection: ProviderConnection, trigger: HTMLButtonElement | null) => void;
  onResume: (connection: ProviderConnection, trigger: HTMLButtonElement | null) => void;
  onLimitsAndHealth?: (connection: ProviderConnection, trigger: HTMLButtonElement | null) => void;
  onEditEndpoint?: (connection: ProviderConnection, trigger: HTMLButtonElement | null) => void;
  onDisconnect?: (connection: ProviderConnection, trigger: HTMLButtonElement | null) => void;
};

export default function ProviderKeyRow({
  token,
  providerId,
  connection,
  siblings,
  providerName,
  providerSlug,
  fallbackOrdinal = 1,
  highlighted = false,
  showAddedTimestamp = false,
  busy = false,
  awaitingPricing = false,
  awaitingOfficialReference = false,
  checkingPricing = false,
  pricingSavedVerifying = false,
  discoveryReceipt = null,
  nowMs,
  rowRef,
  onOpenDiscoveryResult,
  onAddPurchasePrice,
  onReplace,
  onPause,
  onResume,
  onLimitsAndHealth,
  onEditEndpoint,
  onDisconnect,
}: ProviderKeyRowProps) {
  const { locale, t, format } = useLocale();
  const moreButtonRef = useRef<HTMLButtonElement | null>(null);
  const identityTriggerRef = useRef<HTMLButtonElement | null>(null);
  const detailTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [detailOpen, setDetailOpen] = useState(false);

  const identity = formatKeyIdentity(connection, locale, fallbackOrdinal);
  const note = optionalOperationalNote(connection, providerName);
  const colliding = hasDuplicateSuffix(connection, siblings);
  const missingHint = connection.has_credential && !connection.credential_hint;
  // BP1 (.155, 430 & 432) + BR1 (436–438): Show added date ONLY when disambiguating
  // identical suffixes / missing hint / explicit request (and no custom alias). Keep the
  // entire date intact on one line (`whitespace-nowrap`).
  const addedDisambiguation =
    !note && (colliding || missingHint || showAddedTimestamp) && connection.created_at
      ? formatLastUsedStamp(connection.created_at, locale)
      : '';
  const status = describeKeyStatus(connection, siblings, locale, {
    omitAddedTimestamp: true,
    nowMs,
  });
  const verifying = isKeyVerifying(connection);
  const isPaused =
    connection.has_credential &&
    !connection.enabled &&
    !verifying &&
    connection.verification_status !== 'transient_error';
  const isPreset = isBuiltinPresetConnection(connection, providerSlug);
  const canEditEndpoint = !isPreset && Boolean(onEditEndpoint);

  const hasHealthyServingSibling = siblings.some(
    other =>
      other.id !== connection.id &&
      other.enabled &&
      !other.cooling_down &&
      Boolean(other.last_used_at || other.verification_status === 'verified'),
  );

  // BR1 (.157/.158, 436–437) + BV1 (.163): Distinguish stored discount awaiting official
  // reference vs automatic pricing check in progress vs genuinely missing purchase agreement.
  const isWaitingOfficialRef =
    (awaitingOfficialReference || (discoveryReceipt?.awaiting_official_reference_models ?? 0) > 0) &&
    !awaitingPricing &&
    connection.enabled &&
    !verifying &&
    status.tone === 'default';
  const isCheckingAgreement =
    checkingPricing &&
    !awaitingPricing &&
    !isWaitingOfficialRef &&
    !pricingSavedVerifying &&
    connection.enabled &&
    !verifying &&
    !connection.last_used_at &&
    status.tone === 'default';
  const needsAgreementAction =
    awaitingPricing &&
    !isWaitingOfficialRef &&
    !pricingSavedVerifying &&
    !isPaused &&
    connection.enabled &&
    !verifying &&
    status.tone === 'default';
  // BX1 (.165, 452): Automatic rechecks do not call for manual intervention — keep Replace in More (`···`).
  const isAutoRecheckingIsolated = Boolean(
    connection.enabled &&
      connection.cooling_down &&
      (connection.revalidation_checking ||
        connection.revalidation_next_check_at ||
        connection.requires_recovery_evidence),
  );
  // On exceptional rows awaiting or checking purchase terms, or automatically re-checking,
  // keep the main row calm and uncluttered at 390px by moving Replace into More (`···`).
  // Healthy keys keep direct Replace!
  const moveReplaceToMore =
    needsAgreementAction || isCheckingAgreement || isAutoRecheckingIsolated;

  const primaryStatusClass =
    status.tone === 'danger'
      ? 'text-destructive'
      : status.tone === 'warning'
        ? 'text-amber-700 dark:text-amber-400'
        : status.tone === 'verifying'
          ? 'text-foreground'
          : 'text-muted-foreground';

  // L1 per-key discovery status beside this key's own masked hint (134, 136, 138).
  const discoveryStatus = (() => {
    if (
      !discoveryReceipt ||
      !connection.enabled ||
      verifying ||
      connection.cooling_down ||
      status.tone === 'danger'
    ) {
      return null;
    }
    const shortTime = formatShortDiscoveryTime(discoveryReceipt.last_attempt_at, locale);
    switch (discoveryReceipt.status) {
      case 'credential_rejected':
        return {
          text: shortTime
            ? `${shortTime} ${t('Auth failed during lookup', '查询时认证失败')}`
            : t('Auth failed during lookup', '查询时认证失败'),
          clickable: Boolean(onOpenDiscoveryResult),
          replacesPrimary: true,
        };
      case 'timeout':
        return {
          text: discoveryReceipt.next_check_at
            ? t('Lookup timed out · retrying automatically', '查询超时 · 将自动重试')
            : t('Lookup timed out', '查询超时'),
          clickable: Boolean(onOpenDiscoveryResult),
          replacesPrimary: true,
        };
      case 'rate_limited':
        return {
          text: discoveryReceipt.next_check_at
            ? t('Rate limited · retrying automatically', '查询限流 · 将自动重试')
            : t('Rate limited', '查询限流'),
          clickable: Boolean(onOpenDiscoveryResult),
          replacesPrimary: true,
        };
      case 'region_restricted':
        return {
          text: t('Unavailable in current region', '当前区域暂不可访问'),
          clickable: Boolean(onOpenDiscoveryResult),
          replacesPrimary: true,
        };
      case 'succeeded_empty':
        if (!connection.last_used_at && status.tone === 'default') {
          return {
            text:
              connection.verification_status === 'verified'
                ? t('Verified · No models discovered yet', '已验证 · 暂未发现模型')
                : t('Saved · No models discovered yet', '已保存 · 暂未发现模型'),
            clickable: false,
            replacesPrimary: true,
          };
        }
        return null;
      default:
        // AG1 261: Immediately after saving purchase terms, clear missing-agreement prompt.
        if (pricingSavedVerifying && connection.enabled && !verifying && status.tone === 'default') {
          return {
            text: t(
              'Purchase price saved, waiting for model verification.',
              '采购价已保存，等待模型验证。',
            ),
            clickable: false,
            replacesPrimary: true,
          };
        }
        if (isWaitingOfficialRef) {
          return {
            text: hasHealthyServingSibling
              ? t(
                  'Awaiting official list price; existing keys remain available.',
                  '等待官方报价，原有密钥可用。',
                )
              : t('Awaiting official list price.', '等待官方报价。'),
            clickable: false,
            replacesPrimary: true,
          };
        }
        if (needsAgreementAction && !connection.last_used_at) {
          return {
            text: t(
              'Purchase agreement needed for this key.',
              '还需要这把密钥的采购约定。',
            ),
            clickable: false,
            replacesPrimary: true,
          };
        }
        if (isCheckingAgreement) {
          return {
            text: hasHealthyServingSibling
              ? t(
                  'Checking purchase pricing; existing keys remain available.',
                  '正在核对采购价，原有密钥可用。',
                )
              : t('Checking purchase pricing.', '正在核对采购价。'),
            clickable: false,
            replacesPrimary: true,
          };
        }
        return null;
    }
  })();

  const showWaitingOfficialRefFallback =
    !discoveryStatus &&
    isWaitingOfficialRef;
  const showPricingSavedFallback =
    !discoveryStatus &&
    !isWaitingOfficialRef &&
    pricingSavedVerifying &&
    connection.enabled &&
    !verifying &&
    status.tone === 'default';
  const showAwaitingPricingFallback =
    !discoveryStatus &&
    !isWaitingOfficialRef &&
    !pricingSavedVerifying &&
    needsAgreementAction &&
    !connection.last_used_at;
  const showCheckingPricingFallback =
    !discoveryStatus &&
    !isWaitingOfficialRef &&
    !pricingSavedVerifying &&
    !needsAgreementAction &&
    isCheckingAgreement;

  // BR1 (.158, 439): ONLY show "New key verified · replaced HH:MM" for a REAL replacement
  // (`credential_effective_revision > 1` or `active_job.operation === 'replace' && status === 'succeeded'`),
  // NEVER for an initial `connect` at version 1!
  const isRealReplacement =
    (connection.credential_effective_revision ?? 1) > 1 ||
    (connection.active_job?.operation === 'replace' && connection.active_job?.status === 'succeeded');
  const rotatedTime =
    !discoveryStatus &&
    !showPricingSavedFallback &&
    !showAwaitingPricingFallback &&
    !showCheckingPricingFallback &&
    isRealReplacement &&
    connection.credential_rotated_at &&
    connection.enabled &&
    !verifying &&
    !connection.last_used_at &&
    connection.verification_status === 'verified' &&
    status.tone === 'default'
      ? formatShortDiscoveryTime(connection.credential_rotated_at, locale)
      : '';

  return (
    <>
      <li
        ref={rowRef}
        tabIndex={-1}
        data-connection-id={connection.id}
        className={`flex items-start justify-between gap-3 px-4 py-3.5 transition-colors focus:outline-none sm:gap-4 ${
          highlighted ? 'ring-2 ring-inset ring-primary bg-primary/[0.04]' : ''
        }`}
      >
        <div className="min-w-0 flex-1 space-y-1">
          <div className="space-y-0.5">
            <div>
              <Button
                ref={identityTriggerRef}
                type="button"
                variant="link"
                className="h-auto p-0 text-left text-sm font-medium leading-snug text-foreground hover:text-primary break-words whitespace-normal"
                onClick={() => {
                  detailTriggerRef.current = identityTriggerRef.current;
                  setDetailOpen(true);
                }}
              >
                {identity}
              </Button>
            </div>
            {note && (
              <p className="text-xs text-muted-foreground break-words">
                {note}
              </p>
            )}
            {addedDisambiguation && (
              <p className="text-xs text-muted-foreground tabular-nums whitespace-nowrap">
                {format('Added {0}', [addedDisambiguation])}
              </p>
            )}
          </div>

          {discoveryStatus?.replacesPrimary ? (
            discoveryStatus.clickable && onOpenDiscoveryResult ? (
              <p className="text-xs leading-relaxed">
                <Button
                  type="button"
                  variant="link"
                  className="h-auto p-0 text-xs font-normal text-muted-foreground underline underline-offset-2 hover:text-foreground"
                  onClick={event => onOpenDiscoveryResult(event.currentTarget)}
                >
                  {discoveryStatus.text}
                </Button>
              </p>
            ) : (
              <p className="text-xs leading-relaxed text-muted-foreground break-words">
                {discoveryStatus.text}
              </p>
            )
          ) : showWaitingOfficialRefFallback ? (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {hasHealthyServingSibling
                ? t(
                    'Awaiting official list price; existing keys remain available.',
                    '等待官方报价，原有密钥可用。',
                  )
                : t('Awaiting official list price.', '等待官方报价。')}
            </p>
          ) : showPricingSavedFallback ? (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {t('Purchase price saved, waiting for model verification.', '采购价已保存，等待模型验证。')}
            </p>
          ) : showAwaitingPricingFallback ? (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {t('Purchase agreement needed for this key.', '还需要这把密钥的采购约定。')}
            </p>
          ) : showCheckingPricingFallback ? (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {hasHealthyServingSibling
                ? t(
                    'Checking purchase pricing; existing keys remain available.',
                    '正在核对采购价，原有密钥可用。',
                  )
                : t('Checking purchase pricing.', '正在核对采购价。')}
            </p>
          ) : rotatedTime ? (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {format('New key verified · replaced {0}', [rotatedTime])}
            </p>
          ) : (
            <p className={`text-xs leading-relaxed break-words tabular-nums ${primaryStatusClass}`}>
              {status.primaryLine}
            </p>
          )}

          {status.secondaryLine && (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {status.secondaryLine}
            </p>
          )}

          {/* BR1 (437): Give Add agreement its own clean row below status so 390px never crushes text */}
          {needsAgreementAction && onAddPurchasePrice && (
            <div className="pt-1.5">
              <Button
                type="button"
                variant="default"
                size="sm"
                disabled={busy}
                onClick={event => onAddPurchasePrice(connection, event.currentTarget)}
              >
                {t('Add agreement', '补充约定')}
              </Button>
            </div>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1 pt-0.5">
          {isPaused ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={busy}
              onClick={event => onResume(connection, event.currentTarget)}
            >
              {t('Resume')}
            </Button>
          ) : !moveReplaceToMore ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={busy}
              onClick={event => onReplace(connection, event.currentTarget)}
            >
              {connection.has_credential ? t('Replace') : t('Add key')}
            </Button>
          ) : null}

          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                ref={moreButtonRef}
                type="button"
                variant="ghost"
                size="icon-sm"
                disabled={busy}
                aria-label={format('More actions for {0}', [identity])}
              >
                <IconDots size={16} aria-hidden="true" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem
                onSelect={() => {
                  detailTriggerRef.current = moreButtonRef.current;
                  setDetailOpen(true);
                }}
              >
                {t('Key details', '密钥详情')}
              </DropdownMenuItem>
              {(isPaused || moveReplaceToMore) && (
                <DropdownMenuItem onSelect={() => onReplace(connection, moreButtonRef.current)}>
                  {connection.has_credential ? t('Replace key') : t('Add key')}
                </DropdownMenuItem>
              )}
              {!isPaused && connection.enabled && connection.has_credential ? (
                <DropdownMenuItem onSelect={() => onPause(connection, moreButtonRef.current)}>
                  {t('Pause')}
                </DropdownMenuItem>
              ) : !isPaused && connection.has_credential ? (
                <DropdownMenuItem onSelect={() => onResume(connection, moreButtonRef.current)}>
                  {t('Resume')}
                </DropdownMenuItem>
              ) : null}

              {connection.has_credential && onLimitsAndHealth && (
                <DropdownMenuItem onSelect={() => onLimitsAndHealth(connection, moreButtonRef.current)}>
                  {t('Limits & health')}
                </DropdownMenuItem>
              )}

              {canEditEndpoint && (
                <DropdownMenuItem onSelect={() => onEditEndpoint?.(connection, moreButtonRef.current)}>
                  {t('Edit endpoint')}
                </DropdownMenuItem>
              )}

              {onDisconnect && !isPreset && connection.enabled && (
                <DropdownMenuItem
                  variant="destructive"
                  onSelect={() => onDisconnect(connection, moreButtonRef.current)}
                >
                  {t('Disconnect')}
                </DropdownMenuItem>
              )}
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </li>
      <ProviderKeyDetailDialog
        open={detailOpen}
        token={token}
        providerId={providerId}
        connection={connection}
        siblings={siblings}
        providerName={providerName}
        fallbackOrdinal={fallbackOrdinal}
        awaitingPricing={awaitingPricing}
        pricingSavedVerifying={pricingSavedVerifying}
        discoveryReceipt={discoveryReceipt}
        onClose={() => setDetailOpen(false)}
        onCloseAutoFocus={event => {
          if (!detailTriggerRef.current?.isConnected) return;
          event.preventDefault();
          detailTriggerRef.current.focus();
        }}
      />
    </>
  );
}
