import { cleanup, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, describe, expect, it } from 'vitest';
import {
  CurrencyAccountsTable,
  WorkspaceCreditsPanel,
  selectCreditsAccounts,
  type CreditsLedgerAccount,
} from '../../../app/features/billing/CreditsAccountSummary';

afterEach(() => {
  cleanup();
  window.localStorage.removeItem('niu-dashboard-locale');
});

describe('CreditsAccountSummary', () => {
  it('selects the platform currency account over accounts[0] and flags currency mismatch', () => {
    const accounts: CreditsLedgerAccount[] = [
      {
        currency: 'USD',
        balance_nanos: '5000000000',
        available_nanos: '5000000000',
        credit_limit_nanos: '0',
        reserved_nanos: '0',
      },
      {
        currency: 'CNY',
        balance_nanos: '-23143072752',
        credit_limit_nanos: '10000000000000',
        reserved_nanos: '250000000',
        available_nanos: '9976606927248',
      },
    ];
    const matched = selectCreditsAccounts(accounts, 'CNY');
    expect(matched.primary?.currency).toBe('CNY');
    expect(matched.platformAccount?.currency).toBe('CNY');
    expect(matched.currencyMismatch).toBe(false);
    expect(matched.otherAccounts.map(a => a.currency)).toEqual(['USD']);

    const mismatched = selectCreditsAccounts([accounts[0]], 'CNY');
    expect(mismatched.platformAccount).toBeNull();
    expect(mismatched.currencyMismatch).toBe(true);
  });

  it('displays full balance, credit limit, reserved holds, and available funds matching /v1/credits', () => {
    render(
      <MemoryRouter>
        <WorkspaceCreditsPanel
          accounts={[
            {
              currency: 'CNY',
              balance_nanos: '-23143072752',
              credit_limit_nanos: '10000000000000',
              reserved_nanos: '250000000',
              available_nanos: '9976606927248',
              unlimited_credit: false,
            },
          ]}
          platformCurrency="CNY"
          organizationName="Tiwater"
          organizationId="org-tiwater"
          canFund
          isPlatformAdmin
          workspaceSettingsHref="../settings"
          creditsSettingsHref="/settings/billing"
          readinessStatus="ready"
        />
      </MemoryRouter>,
    );

    const panel = screen.getByTestId('workspace-credits-panel');
    expect(within(panel).getByText(/Tiwater/)).toBeTruthy();
    expect(within(panel).getByText('Billing currency: CNY')).toBeTruthy();
    expect(within(panel).getByText('Ready for calls')).toBeTruthy();
    expect(within(panel).getByRole('link', { name: 'Manage customer' }).getAttribute('href')).toBe(
      '/admin/customers/org-tiwater',
    );

    const breakdown = screen.getByTestId('workspace-credits-breakdown');
    expect(within(breakdown).getByText('Balance')).toBeTruthy();
    expect(within(breakdown).getByText('-¥23.143072752')).toBeTruthy();
    expect(within(breakdown).getByText('Approved credit')).toBeTruthy();
    expect(within(breakdown).getByText('¥10,000.00')).toBeTruthy();
    expect(within(breakdown).getByText('Reserved for requests')).toBeTruthy();
    expect(within(breakdown).getByText('¥0.25')).toBeTruthy();
    expect(within(breakdown).getByText('Available to spend')).toBeTruthy();
    expect(within(breakdown).getByText('¥9,976.606927248')).toBeTruthy();
  });

  it('warns unmistakably when funds exist only in a non-platform currency and lists all accounts', () => {
    render(
      <MemoryRouter>
        <WorkspaceCreditsPanel
          accounts={[
            {
              currency: 'USD',
              balance_nanos: '0',
              credit_limit_nanos: '10000000000000',
              reserved_nanos: '0',
              available_nanos: '10000000000000',
            },
          ]}
          platformCurrency="CNY"
          organizationName="Alpha"
          organizationId="org-alpha"
          canFund={false}
          workspaceSettingsHref="../settings"
          creditsSettingsHref="/settings/billing"
          readinessStatus="blocked"
        />
      </MemoryRouter>,
    );

    expect(screen.getByTestId('credits-currency-mismatch-alert')).toBeTruthy();
    expect(screen.getByText('No CNY balance or credit account yet')).toBeTruthy();
    expect(screen.getByText('Not spendable in CNY')).toBeTruthy();
    expect(screen.getAllByText('$10,000.00').length).toBeGreaterThanOrEqual(1);
  });

  it('renders Reserved and billing currency badges in CurrencyAccountsTable', () => {
    render(
      <CurrencyAccountsTable
        accounts={[
          {
            currency: 'CNY',
            balance_nanos: '1000000000',
            credit_limit_nanos: '0',
            reserved_nanos: '150000000',
            available_nanos: '850000000',
          },
          {
            currency: 'USD',
            balance_nanos: '2000000000',
            credit_limit_nanos: '5000000000',
            reserved_nanos: '0',
            available_nanos: '7000000000',
          },
        ]}
        platformCurrency="CNY"
        ariaLabel="Customer currency accounts"
      />,
    );

    const table = screen.getByRole('table', { name: 'Customer currency accounts' });
    expect(within(table).getByText('Reserved')).toBeTruthy();
    expect(within(table).getByText('Billing currency')).toBeTruthy();
    expect(within(table).getByText('Not spendable in CNY')).toBeTruthy();
    expect(within(table).getByText('¥0.15')).toBeTruthy();
  });
});
