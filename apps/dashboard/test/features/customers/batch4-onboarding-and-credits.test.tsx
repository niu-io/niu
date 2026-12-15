import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { NiuAdminClient } from '@niu-io/sdk/admin';
import { CreateCompany } from '@/features/customers/create-company';
import { CreditEditor } from '@/features/customers/customer-shared';

vi.mock('@/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({ currency: 'USD', ready: true, error: '', reload: vi.fn() }),
}));

describe('Batch 4 customer onboarding and credit risk preview', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it('onboards a customer in one atomic call with a one-time setup link and zero plaintext password', async () => {
    const checkCustomerEmailAvailability = vi.fn().mockResolvedValue({
      data: { email: 'alice@acme.test', available: true },
    });
    const onboardPlatformCustomer = vi.fn().mockResolvedValue({
      data: {
        id: 'org-1',
        slug: 'acme',
        name: 'Alice',
        account_kind: 'personal',
        currency: 'USD',
        workspace_id: 'ws-1',
        workspace_name: 'Default',
        workspace_slug: 'alice',
        owner_id: 'op-1',
        owner_name: 'Alice',
        owner_email: 'alice@acme.test',
        trial_credit_nanos: '10000000000',
        password_setup_path: '/reset-password#token=niu_reset_' + 'a'.repeat(64),
        password_setup_expires_at_unix: 1_900_000_000,
        password_setup_email_sent: false,
      },
    });
    const fakeClient = {
      checkCustomerEmailAvailability,
      onboardPlatformCustomer,
    } as unknown as NiuAdminClient;

    const onCreated = vi.fn();
    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <CreateCompany
          open
          onOpenChange={vi.fn()}
          client={fakeClient}
          token="admin-tok"
          onCreated={onCreated}
          onRestoreFocus={vi.fn()}
        />
      </MemoryRouter>,
    );

    // Zero plaintext password inputs in default onboarding UI.
    expect(screen.queryByLabelText(/password/i)).toBeNull();

    await user.type(screen.getByLabelText(/Recipient email/i), 'alice@acme.test');
    await user.type(screen.getByLabelText(/Name \(optional\)/i), 'Alice');
    await user.click(screen.getByRole('button', { name: '$10' }));
    await user.click(screen.getByRole('button', { name: 'Create customer' }));

    await waitFor(() => expect(onboardPlatformCustomer).toHaveBeenCalledTimes(1));
    expect(onboardPlatformCustomer.mock.calls[0][0]).toEqual({
      name: 'Alice',
      account_kind: 'personal',
      create_default_workspace: true,
      owner: { name: 'Alice', email: 'alice@acme.test', password: null },
      trial_credit_nanos: '10000000000',
    });
    await waitFor(() => expect(screen.getByText(/\/reset-password#token=niu_reset_/)).toBeTruthy());
    expect(onCreated).toHaveBeenCalledTimes(1);
  });

  it('shows debt, in-flight reservations, spendable delta, and requires confirmation for unlimited credit', async () => {
    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <CreditEditor
          token="admin-tok"
          editor={{
            kind: 'credit',
            company: {
              organization_id: 'org-1',
              organization_name: 'Acme',
              accounts: [],
            },
            account: {
              currency: 'USD',
              balance_nanos: '-2000000000',
              reserved_nanos: '500000000',
              credit_limit_nanos: '5000000000',
              unlimited_credit: false,
              available_nanos: '2500000000',
              warning_threshold_nanos: null,
              policy_revision: '1',
            },
          }}
          onClose={vi.fn()}
          onSaved={vi.fn()}
        />
      </MemoryRouter>,
    );

    expect(screen.getByText('Current debt / arrears')).toBeTruthy();
    expect(screen.getByText('In-flight reservations')).toBeTruthy();
    expect(screen.getByText('Maximum unpaid exposure')).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Unlimited credit' }));
    expect(screen.getByText(/Uncapped unpaid exposure/)).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Save credit policy' }));
    expect(screen.getByText(/Confirm uncapped credit risk/)).toBeTruthy();
  });
});
