import { IconAlertTriangle } from '@tabler/icons-react';
import { Link } from 'react-router';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { formatBalanceMoney, formatRateMoney, money } from '@/lib/money';
import { useLocale } from '@/shell/ui-locale';

export type CreditsLedgerAccount = {
  currency: string;
  balance_nanos: string;
  available_nanos: string;
  reserved_nanos?: string;
  outstanding_nanos?: string;
  credit_limit_nanos?: string;
  unlimited_credit?: boolean;
  posted_credit_exhausted?: boolean;
  warning_threshold_nanos?: string | null;
  low_balance?: boolean;
  insufficient_funds?: boolean;
  spendable_in_platform_currency?: boolean;
  policy_revision?: string;
};

export type CreditsSelection = {
  primary: CreditsLedgerAccount | null;
  platformAccount: CreditsLedgerAccount | null;
  otherAccounts: CreditsLedgerAccount[];
  currencyMismatch: boolean;
  orderedAccounts: CreditsLedgerAccount[];
};

export function parseLedgerNanos(value: string | null | undefined): bigint {
  if (!value || !/^-?\d+$/.test(value.trim())) return 0n;
  try {
    return BigInt(value.trim());
  } catch {
    return 0n;
  }
}

export function selectCreditsAccounts(
  accounts: readonly CreditsLedgerAccount[] | null | undefined,
  platformCurrency: string | null | undefined,
): CreditsSelection {
  const list = Array.isArray(accounts) ? [...accounts] : [];
  const normalizedCurrency = platformCurrency?.trim().toUpperCase() || null;
  const platformAccount = normalizedCurrency
    ? list.find(acc => acc.currency.toUpperCase() === normalizedCurrency) ?? null
    : null;
  const orderedAccounts = platformAccount
    ? [platformAccount, ...list.filter(acc => acc !== platformAccount)]
    : list;
  const primary = platformAccount ?? orderedAccounts[0] ?? null;
  const otherAccounts = primary ? orderedAccounts.filter(acc => acc !== primary) : [];
  const currencyMismatch = Boolean(normalizedCurrency && list.length > 0 && !platformAccount);
  return {
    primary,
    platformAccount,
    otherAccounts,
    currencyMismatch,
    orderedAccounts,
  };
}

export function deriveCreditsAccountState(
  account: CreditsLedgerAccount,
  platformCurrency: string | null | undefined,
) {
  const normalizedCurrency = platformCurrency?.trim().toUpperCase() || null;
  const spendable =
    account.spendable_in_platform_currency ??
    (!normalizedCurrency || account.currency.toUpperCase() === normalizedCurrency);
  const unlimited = Boolean(account.unlimited_credit);
  const balanceNanos = parseLedgerNanos(account.balance_nanos);
  const creditLimitNanos = parseLedgerNanos(account.credit_limit_nanos);
  const reservedNanos = parseLedgerNanos(account.reserved_nanos);
  const outstandingNanos = parseLedgerNanos(account.outstanding_nanos);
  const availableNanos = parseLedgerNanos(account.available_nanos);
  const insufficientFunds = account.insufficient_funds ?? (!unlimited && availableNanos <= 0n);
  const lowBalance = Boolean(account.low_balance) || insufficientFunds;
  return {
    spendable,
    unlimited,
    balanceNanos,
    creditLimitNanos,
    reservedNanos,
    outstandingNanos,
    availableNanos,
    insufficientFunds,
    lowBalance,
  };
}

export function CurrencyAccountsTable({
  accounts,
  platformCurrency,
  ariaLabel,
}: {
  accounts: readonly CreditsLedgerAccount[];
  platformCurrency?: string | null;
  ariaLabel: string;
}) {
  const { t } = useLocale();
  const normalizedPlatform = platformCurrency?.trim().toUpperCase() || null;
  return (
    <Table className="credits-currency-table" aria-label={ariaLabel}>
      <TableHeader>
        <TableRow>
          <TableHead>{t('Currency', '币种')}</TableHead>
          <TableHead className="text-right">{t('Balance', '账面余额')}</TableHead>
          <TableHead className="text-right">{t('Approved credit', '信用额度')}</TableHead>
          <TableHead className="text-right">{t('Reserved', '请求预留')}</TableHead>
          <TableHead className="text-right">{t('Available to spend', '可用额度')}</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {accounts.map(acc => {
          const state = deriveCreditsAccountState(acc, normalizedPlatform);
          return (
            <TableRow key={acc.currency}>
              <TableCell>
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="font-medium tabular-nums">{acc.currency}</span>
                  {normalizedPlatform && (
                    <Badge variant={state.spendable ? 'secondary' : 'outline'} className="font-normal">
                      {state.spendable
                        ? t('Billing currency', '当前计费币种')
                        : t(`Not spendable in ${normalizedPlatform}`, `不可用于 ${normalizedPlatform} 扣费`)}
                    </Badge>
                  )}
                </div>
              </TableCell>
              <TableCell
                data-label={t('Balance', '账面余额')}
                className={`text-right tabular-nums ${!state.unlimited && state.balanceNanos < 0n ? 'text-destructive' : ''}`}
                title={money(acc.balance_nanos, acc.currency)}
              >
                {formatRateMoney(acc.balance_nanos, acc.currency)}
              </TableCell>
              <TableCell
                data-label={t('Approved credit', '信用额度')}
                className="text-right tabular-nums"
                title={state.unlimited ? undefined : money(acc.credit_limit_nanos ?? '0', acc.currency)}
              >
                {state.unlimited
                  ? t('Unlimited credit', '无限授信')
                  : formatRateMoney(acc.credit_limit_nanos ?? '0', acc.currency)}
              </TableCell>
              <TableCell
                data-label={t('Reserved', '请求预留')}
                className="text-right tabular-nums"
                title={money(acc.reserved_nanos ?? '0', acc.currency)}
              >
                {formatRateMoney(acc.reserved_nanos ?? '0', acc.currency)}
              </TableCell>
              <TableCell
                data-label={t('Available to spend', '可用额度')}
                className="text-right font-medium tabular-nums"
                title={state.unlimited ? undefined : money(acc.available_nanos, acc.currency)}
              >
                {state.unlimited
                  ? t('Unlimited', '无限额度')
                  : formatRateMoney(acc.available_nanos, acc.currency)}
              </TableCell>
            </TableRow>
          );
        })}
      </TableBody>
    </Table>
  );
}

export function WorkspaceCreditsPanel({
  accounts,
  platformCurrency,
  organizationName,
  organizationId,
  canFund,
  isPlatformAdmin,
  workspaceSettingsHref,
  creditsSettingsHref,
  readinessStatus,
}: {
  accounts: readonly CreditsLedgerAccount[] | null;
  platformCurrency?: string | null;
  organizationName: string;
  organizationId: string;
  canFund: boolean;
  isPlatformAdmin?: boolean;
  workspaceSettingsHref: string;
  creditsSettingsHref: string;
  readinessStatus?: 'loading' | 'error' | 'unknown' | 'ready' | 'blocked';
}) {
  const { t } = useLocale();
  const normalizedPlatform = platformCurrency?.trim().toUpperCase() || null;
  const selection = selectCreditsAccounts(accounts, normalizedPlatform);
  const activeAccount = selection.platformAccount ?? selection.primary;
  const activeState = activeAccount ? deriveCreditsAccountState(activeAccount, normalizedPlatform) : null;
  const headlineCurrency = normalizedPlatform ?? activeAccount?.currency ?? '';
  const showZeroForMissingPlatform = Boolean(
    normalizedPlatform && accounts !== null && !selection.platformAccount,
  );

  const headlineDisplay =
    accounts === null
      ? '—'
      : showZeroForMissingPlatform && normalizedPlatform
        ? formatBalanceMoney('0', normalizedPlatform)
        : activeAccount && activeState
          ? activeState.unlimited
            ? formatBalanceMoney(activeAccount.balance_nanos, activeAccount.currency)
            : formatBalanceMoney(activeAccount.available_nanos, activeAccount.currency)
          : '—';

  const headlineExactTitle =
    showZeroForMissingPlatform && normalizedPlatform
      ? money('0', normalizedPlatform)
      : activeAccount && activeState
        ? money(
            activeState.unlimited ? activeAccount.balance_nanos : activeAccount.available_nanos,
            activeAccount.currency,
          )
        : undefined;

  const breakdownAccount = showZeroForMissingPlatform ? null : activeAccount;
  const breakdownCurrency = breakdownAccount?.currency ?? headlineCurrency;
  const showMultiCurrencyTable =
    selection.orderedAccounts.length > 1 || selection.currencyMismatch;

  const readinessBadge =
    readinessStatus === 'blocked' || selection.currencyMismatch || activeState?.insufficientFunds
      ? {
          variant: 'destructive' as const,
          label: selection.currencyMismatch
            ? t('Currency mismatch', '币种不匹配')
            : t('Insufficient funds', '余额不足'),
        }
      : readinessStatus === 'ready' || (activeState && (activeState.unlimited || activeState.availableNanos > 0n))
        ? {
            variant: 'secondary' as const,
            label: t('Ready for calls', '可正常调用'),
          }
        : null;

  return (
    <section
      aria-label={t('Organization credits summary', '组织余额与授信概览')}
      data-testid="workspace-credits-panel"
      className="mb-5 space-y-4 rounded-xl bg-muted/45 px-5 py-4"
    >
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="min-w-0 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <p className="text-xs text-muted-foreground">
              {organizationName
                ? `${organizationName} · ${t('Shared workspace balance', '工作空间共享余额')}`
                : t('Shared workspace balance', '工作空间共享余额')}
            </p>
            {normalizedPlatform && (
              <Badge variant="outline" className="font-normal">
                {t(`Billing currency: ${normalizedPlatform}`, `计费币种：${normalizedPlatform}`)}
              </Badge>
            )}
            {activeState?.unlimited && !showZeroForMissingPlatform && (
              <Badge variant="secondary">{t('Unlimited credit', '无限授信')}</Badge>
            )}
            {readinessBadge && (
              <Badge variant={readinessBadge.variant} className="font-normal">
                {readinessBadge.label}
              </Badge>
            )}
          </div>
          <p
            className="text-2xl font-semibold tabular-nums tracking-tight"
            title={headlineExactTitle}
          >
            {headlineDisplay}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button asChild variant="outline" size="sm">
            <Link to={workspaceSettingsHref}>{t('Workspace limits', '工作空间限额')}</Link>
          </Button>
          {canFund && (
            <Button asChild size="sm">
              <Link to={creditsSettingsHref}>{t('Add credits', '充值')}</Link>
            </Button>
          )}
          {isPlatformAdmin && organizationId && (
            <Button asChild variant="outline" size="sm">
              <Link to={`/admin/customers/${encodeURIComponent(organizationId)}`}>
                {t('Manage customer', '管理客户额度')}
              </Link>
            </Button>
          )}
        </div>
      </div>

      {accounts !== null && breakdownCurrency && (
        <dl
          className="grid grid-cols-2 gap-3 border-t border-border/60 pt-3 text-sm sm:grid-cols-4"
          data-testid="workspace-credits-breakdown"
        >
          <div className="min-w-0 space-y-0.5">
            <dt className="text-xs text-muted-foreground">{t('Balance', '账面余额')}</dt>
            <dd
              className={`font-medium tabular-nums ${
                breakdownAccount && activeState && !activeState.unlimited && activeState.balanceNanos < 0n
                  ? 'text-destructive'
                  : 'text-foreground'
              }`}
              title={money(breakdownAccount?.balance_nanos ?? '0', breakdownCurrency)}
            >
              {formatRateMoney(breakdownAccount?.balance_nanos ?? '0', breakdownCurrency)}
            </dd>
          </div>
          <div className="min-w-0 space-y-0.5">
            <dt className="text-xs text-muted-foreground">{t('Approved credit', '信用额度')}</dt>
            <dd
              className="font-medium tabular-nums text-foreground"
              title={
                breakdownAccount && activeState?.unlimited
                  ? undefined
                  : money(breakdownAccount?.credit_limit_nanos ?? '0', breakdownCurrency)
              }
            >
              {breakdownAccount && activeState?.unlimited
                ? t('Unlimited', '无限授信')
                : formatRateMoney(breakdownAccount?.credit_limit_nanos ?? '0', breakdownCurrency)}
            </dd>
          </div>
          <div className="min-w-0 space-y-0.5">
            <dt className="text-xs text-muted-foreground">{t('Reserved for requests', '请求预留')}</dt>
            <dd
              className="font-medium tabular-nums text-foreground"
              title={money(breakdownAccount?.reserved_nanos ?? '0', breakdownCurrency)}
            >
              {formatRateMoney(breakdownAccount?.reserved_nanos ?? '0', breakdownCurrency)}
              {breakdownAccount &&
                activeState &&
                activeState.outstandingNanos > activeState.reservedNanos && (
                  <span className="mt-0.5 block text-[11px] font-normal text-muted-foreground">
                    {t(
                      `Pending settlement: ${formatRateMoney(breakdownAccount.outstanding_nanos ?? '0', breakdownCurrency)}`,
                      `待结算总额：${formatRateMoney(breakdownAccount.outstanding_nanos ?? '0', breakdownCurrency)}`,
                    )}
                  </span>
                )}
            </dd>
          </div>
          <div className="min-w-0 space-y-0.5">
            <dt className="text-xs text-muted-foreground">{t('Available to spend', '可用余额')}</dt>
            <dd
              className="font-semibold tabular-nums text-foreground"
              title={
                breakdownAccount && activeState?.unlimited
                  ? undefined
                  : money(breakdownAccount?.available_nanos ?? '0', breakdownCurrency)
              }
            >
              {breakdownAccount && activeState?.unlimited
                ? t('Unlimited', '无限额度')
                : formatRateMoney(breakdownAccount?.available_nanos ?? '0', breakdownCurrency)}
            </dd>
          </div>
        </dl>
      )}

      {selection.currencyMismatch && normalizedPlatform && (
        <Alert variant="destructive" data-testid="credits-currency-mismatch-alert">
          <IconAlertTriangle className="size-4" aria-hidden="true" />
          <AlertTitle>
            {t(
              `No ${normalizedPlatform} balance or credit account yet`,
              `当前组织尚未开通 ${normalizedPlatform} 账本`,
            )}
          </AlertTitle>
          <AlertDescription>
            {t(
              `This platform currently bills in ${normalizedPlatform}. Funds or credit limits recorded in other currencies (${selection.orderedAccounts.map(a => a.currency).join(', ')}) cannot cover ${normalizedPlatform} model calls.`,
              `当前平台按 ${normalizedPlatform} 计费。该组织仅在其他币种（${selection.orderedAccounts.map(a => a.currency).join('、')}）存在账本，无法用于抵扣 ${normalizedPlatform} 模型调用。`,
            )}
          </AlertDescription>
        </Alert>
      )}

      {showMultiCurrencyTable && (
        <div className="space-y-2 border-t border-border/60 pt-3">
          <h3 className="text-xs font-medium text-muted-foreground">
            {t('All currency accounts', '全部币种账户')}
          </h3>
          <CurrencyAccountsTable
            accounts={selection.orderedAccounts}
            platformCurrency={normalizedPlatform}
            ariaLabel={t('All currency accounts', '全部币种账户')}
          />
        </div>
      )}
    </section>
  );
}
