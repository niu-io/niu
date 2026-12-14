import { useRef, type Ref } from 'react';
import { IconDots, IconKey } from '@tabler/icons-react';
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
  formatCreatedStamp,
  formatKeyIdentity,
  isKeyVerifying,
  optionalOperationalNote,
} from './key-display';
import {
  formatShortDiscoveryTime,
  type ProviderDiscoveryReceipt,
} from './ProviderDiscoveryDialog';

export type ProviderKeyRowProps = {
  connection: ProviderConnection;
  siblings: ReadonlyArray<ProviderConnection>;
  providerName?: string | null;
  providerSlug?: string | null;
  fallbackOrdinal?: number;
  highlighted?: boolean;
  showAddedTimestamp?: boolean;
  busy?: boolean;
  awaitingPricing?: boolean;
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
  connection,
  siblings,
  providerName,
  providerSlug,
  fallbackOrdinal = 1,
  highlighted = false,
  showAddedTimestamp = false,
  busy = false,
  awaitingPricing = false,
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
  const identity = formatKeyIdentity(connection, locale, fallbackOrdinal);
  // Z1 227/230 / AC1 243 / .94: Show creation timestamp ONCE on its own line when
  // multiple keys exist (including identical masked suffixes), and suppress duplicate
  // "Added ..." repetition inside `describeKeyStatus`.
  const addedTimestamp =
    (siblings.length > 1 || showAddedTimestamp) && connection.created_at
      ? formatCreatedStamp(connection.created_at, locale)
      : '';
  const status = describeKeyStatus(connection, siblings, locale, {
    omitAddedTimestamp: Boolean(addedTimestamp),
    nowMs,
  });
  const note = optionalOperationalNote(connection, providerName);
  const verifying = isKeyVerifying(connection);
  const isPaused =
    connection.has_credential &&
    !connection.enabled &&
    !verifying &&
    connection.verification_status !== 'transient_error';
  const isPreset = isBuiltinPresetConnection(connection, providerSlug);
  const canEditEndpoint = !isPreset && Boolean(onEditEndpoint);

  const primaryStatusClass =
    status.tone === 'danger'
      ? 'text-destructive'
      : status.tone === 'warning'
        ? 'text-amber-700 dark:text-amber-400'
        : status.tone === 'verifying'
          ? 'text-foreground'
          : 'text-muted-foreground';

  // L1 per-key discovery status beside this key's own masked hint (134, 136, 138).
  // Never infer definitive key invalidity from a listing failure alone, never overwrite
  // a serving key's real last-use line when healthy, and keep failed replace notes intact.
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
        // AG1 261: Immediately after saving purchase terms, clear "Purchase price needed"
        // and display verification status without requiring a full page reload.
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
        // AF1 / Z1 231: Verified does NOT mean serving — when models on this key still
        // lack procurement terms, state that explicitly on THIS key row!
        if (awaitingPricing && !connection.last_used_at && status.tone === 'default') {
          return {
            text: t('Models discovered · Purchase price needed', '已发现模型 · 缺少采购价'),
            clickable: false,
            replacesPrimary: true,
          };
        }
        return null;
    }
  })();
  const showPricingSavedFallback =
    !discoveryStatus &&
    pricingSavedVerifying &&
    connection.enabled &&
    !verifying &&
    status.tone === 'default';
  const showAwaitingPricingFallback =
    !discoveryStatus &&
    !pricingSavedVerifying &&
    awaitingPricing &&
    connection.enabled &&
    !verifying &&
    !connection.last_used_at &&
    status.tone === 'default';
  const rotatedTime =
    !discoveryStatus &&
    !showPricingSavedFallback &&
    !showAwaitingPricingFallback &&
    connection.credential_rotated_at &&
    connection.enabled &&
    !verifying &&
    !connection.last_used_at &&
    connection.verification_status === 'verified' &&
    status.tone === 'default'
      ? formatShortDiscoveryTime(connection.credential_rotated_at, locale)
      : '';

  return (
    <li
      ref={rowRef}
      tabIndex={-1}
      data-connection-id={connection.id}
      className={`flex flex-col gap-3 px-4 py-3.5 transition-colors focus:outline-none sm:flex-row sm:items-center sm:justify-between sm:gap-4 ${
        highlighted ? 'ring-2 ring-inset ring-primary bg-primary/[0.04]' : ''
      }`}
    >
      <div className="flex min-w-0 flex-1 items-start gap-3">
        <span
          className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground"
          aria-hidden="true"
        >
          <IconKey size={16} />
        </span>
        <div className="min-w-0 flex-1 space-y-0.5">
          <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
            <span className="text-sm font-medium text-foreground break-words">
              {identity}
            </span>
            {note && (
              <span className="text-xs text-muted-foreground break-words">
                {note}
              </span>
            )}
          </div>
          {addedTimestamp && (
            <p className="text-xs text-muted-foreground break-words">
              {format('Added {0}', [addedTimestamp])}
            </p>
          )}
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
          ) : showPricingSavedFallback ? (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {t('Purchase price saved, waiting for model verification.', '采购价已保存，等待模型验证。')}
            </p>
          ) : showAwaitingPricingFallback ? (
            <p className="text-xs leading-relaxed text-amber-700 dark:text-amber-400 break-words">
              {t('Models discovered · Purchase price needed', '已发现模型 · 缺少采购价')}
            </p>
          ) : rotatedTime ? (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {format('New key verified · replaced {0}', [rotatedTime])}
            </p>
          ) : (
            <p className={`text-xs leading-relaxed break-words ${primaryStatusClass}`}>
              {status.primaryLine}
            </p>
          )}
          {status.secondaryLine && (
            <p className="text-xs leading-relaxed text-muted-foreground break-words">
              {status.secondaryLine}
            </p>
          )}
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        {awaitingPricing && !pricingSavedVerifying && !isPaused && onAddPurchasePrice && (
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={event => onAddPurchasePrice(connection, event.currentTarget)}
          >
            {t('Add purchase price', '补充采购价')}
          </Button>
        )}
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
        ) : (
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={event => onReplace(connection, event.currentTarget)}
          >
            {connection.has_credential ? t('Replace') : t('Add key')}
          </Button>
        )}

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
            {isPaused ? (
              <DropdownMenuItem onSelect={() => onReplace(connection, moreButtonRef.current)}>
                {t('Replace key')}
              </DropdownMenuItem>
            ) : connection.enabled && connection.has_credential ? (
              <DropdownMenuItem onSelect={() => onPause(connection, moreButtonRef.current)}>
                {t('Pause')}
              </DropdownMenuItem>
            ) : connection.has_credential ? (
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
  );
}
