import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { expect, it, vi } from 'vitest';
import { WorkspaceFundingBanner } from '@/components/WorkspaceFundingBanner';
import { Customers } from '@/features/customers/customer-directory';
import { CustomerDetail } from '@/features/customers/detail-page';

const mockContext = vi.hoisted(() => ({
  token: 'admin-token',
  workspace: { id: 'ws-1', organization_id: 'org-tiwater', name: 'Default' },
  session: {
    kind: 'operator' as const,
    permissions: { write: true, platform_admin: false },
    profile: { name: 'Hugh', email: 'hugh@tiwater.com' },
  },
}));

vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => mockContext,
  canManagePlatform: (session?: { permissions?: { platform_admin?: boolean } }) =>
    Boolean(session?.permissions?.platform_admin),
}));

vi.mock('@/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({ currency: 'CNY', billingMode: 'currency', unit: null }),
}));

it('shows a prominent funding banner with clickable Billing link for customers when payment readiness is blocked', async () => {
  mockContext.session.permissions.platform_admin = false;
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => Response.json({ data: { ready: false, reason: 'payment_setup_required' } })),
  );
  render(
    <MemoryRouter>
      <WorkspaceFundingBanner organizationId="org-tiwater" billingHref="/workspaces/default/billing" openInNewTab />
    </MemoryRouter>,
  );
  const banner = await screen.findByTestId('workspace-funding-banner');
  expect(within(banner).getByText(/Model calls are paused until this account has funding/i)).toBeTruthy();
  const billingCta = within(banner).getByRole('link', { name: 'Open Billing' });
  expect(billingCta.getAttribute('href')).toBe('/workspaces/default/billing');
  expect(billingCta.getAttribute('target')).toBe('_blank');
  const inlineBillingLink = within(banner).getByRole('link', { name: 'Workspace billing' });
  expect(inlineBillingLink.getAttribute('href')).toBe('/workspaces/default/billing');
});

it('shows 402 guidance and admin funding shortcuts for platform admins when payment readiness is blocked', async () => {
  mockContext.session.permissions.platform_admin = true;
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => Response.json({ data: { ready: false, reason: 'payment_setup_required' } })),
  );
  render(
    <MemoryRouter>
      <WorkspaceFundingBanner organizationId="org-tiwater" billingHref="/workspaces/default/billing" openInNewTab />
    </MemoryRouter>,
  );
  const banner = await screen.findByTestId('workspace-funding-banner');
  expect(within(banner).getByText(/will return 402/i)).toBeTruthy();
  expect(within(banner).getByRole('link', { name: 'Arrange customer funding' }).getAttribute('href')).toBe('/admin/customers/org-tiwater');
  expect(within(banner).getByRole('link', { name: 'Payment settings' }).getAttribute('href')).toBe('/admin/settings?tab=payments');
});

it('surfaces blocked customer banner, per-row badge, and blocked filter in Admin Customers', async () => {
  const requests: string[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      requests.push(path);
      if (path.includes('/api/v1/admin/registrations')) {
        return Response.json({ data: [], next_cursor: null, counts: { pending: 0, approved: 0, rejected: 0 } });
      }
      const blockedOnly = path.includes('readiness=blocked');
      const rows = [
        {
          organization_id: 'org-tiwater',
          slug: 'tiwater',
          organization_name: 'Tiwater',
          account_kind: 'organization',
          owner: { name: 'Hugh', email: 'hugh@tiwater.com' },
          workspace_count: 1,
          member_count: 1,
          custom_price_count: 0,
          accounts: [],
          credits: null,
          service_readiness: {
            ready: false,
            reason: 'payment_setup_required',
            has_funding_arrangement: false,
            online_checkout_ready: false,
          },
        },
        ...(blockedOnly
          ? []
          : [
              {
                organization_id: 'org-ready',
                slug: 'ready-co',
                organization_name: 'Ready Co',
                account_kind: 'organization',
                owner: { name: 'Alice', email: 'alice@ready.co' },
                workspace_count: 1,
                member_count: 1,
                custom_price_count: 0,
                accounts: [],
                credits: null,
                service_readiness: {
                  ready: true,
                  reason: null,
                  has_funding_arrangement: true,
                  online_checkout_ready: false,
                },
              },
            ]),
      ];
      return Response.json({
        data: rows,
        next_after: null,
        readiness_summary: {
          operating_mode: 'resale',
          currency_configured: true,
          online_checkout_ready: false,
          blocked_customer_count: 1,
        },
      });
    }),
  );

  render(
    <MemoryRouter initialEntries={['/admin/customers']}>
      <Customers token="admin-token" canSetup onWorkspaceCreated={() => {}} />
    </MemoryRouter>,
  );

  const banner = await screen.findByTestId('customers-blocked-banner');
  expect(within(banner).getByText(/1 customer account cannot call models yet/i)).toBeTruthy();
  expect(screen.getByText('Blocked · Needs funding')).toBeTruthy();
  expect(screen.getByRole('link', { name: 'Arrange funding' })).toBeTruthy();

  const user = userEvent.setup();
  await user.click(within(banner).getByRole('button', { name: 'Show blocked accounts' }));
  expect(await screen.findByText('Tiwater')).toBeTruthy();
  expect(requests.some(p => p.includes('readiness=blocked'))).toBe(true);
});

it('shows prominent blocked alert with 1-click Top up, Grant, and Credit actions on Customer Detail', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn(async () =>
      Response.json({
        data: {
          organization_id: 'org-tiwater',
          slug: 'tiwater',
          organization_name: 'Tiwater',
          account_kind: 'organization',
          accounts: [],
          credits: null,
          workspaces: [{ id: 'ws-1', name: 'Default', slug: 'default', created_at: '2026-12-05T00:00:00Z' }],
          members: [{ id: 'm-1', name: 'Hugh', email: 'hugh@tiwater.com', role: 'owner', project_id: null, created_at: '2026-12-05T00:00:00Z' }],
          recent_transactions: [],
          service_readiness: {
            ready: false,
            reason: 'payment_setup_required',
            has_funding_arrangement: false,
            online_checkout_ready: false,
          },
        },
      }),
    ),
  );

  render(
    <MemoryRouter initialEntries={['/admin/customers/tiwater']}>
      <CustomerDetail token="admin-token" customerId="tiwater" onWorkspaceCreated={() => {}} />
    </MemoryRouter>,
  );

  const alert = await screen.findByTestId('customer-blocked-alert');
  expect(within(alert).getByText(/This customer account cannot call models yet/i)).toBeTruthy();
  expect(within(alert).getByRole('button', { name: 'Top up balance' })).toBeTruthy();
  expect(within(alert).getByRole('button', { name: 'Grant noncash balance' })).toBeTruthy();
  expect(within(alert).getByRole('button', { name: 'Set credit limit' })).toBeTruthy();
});
