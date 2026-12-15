import { useMemo, useRef, useState } from 'react';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Outlet, Route, Routes } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import PageHeader, { PageHeaderRouteTitleContext, type RouteTitleOverride } from '@/components/PageHeader';
import { SidebarProvider } from '@/components/ui/sidebar';
import CommercialPositionPage from '@/features/commercial-position/page';
import ProviderPayableBreakdowns from '@/features/provider-business/ProviderPayableBreakdowns';
import ProvidersRoute from '@/features/providers/page';
import { getAdminNavGroups } from '@/shell/admin-navigation';
import type { DashboardContext } from '@/shell/dashboard-context';
import ShellHeader from '@/shell/ShellHeader';

vi.mock('@/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({
    currency: 'USD',
    billingMode: 'currency',
    unit: null,
    error: '',
    ready: true,
    failed: false,
    reload: vi.fn(),
  }),
}));

afterEach(() => {
  vi.restoreAllMocks();
});

function ProviderHeaderHarness({
  loading,
  supplierName,
  supplierId,
  pathname,
  showOverride,
}: {
  loading: boolean;
  supplierName: string;
  supplierId: string;
  pathname: string;
  showOverride: boolean;
}) {
  const toggleRef = useRef<HTMLButtonElement | null>(null);
  const [override, setOverride] = useState<RouteTitleOverride | null>(null);
  const controller = useMemo(() => ({ pathname, setOverride }), [pathname]);
  return (
    <MemoryRouter key={pathname} initialEntries={[pathname]}>
      <SidebarProvider>
        <ShellHeader
          toggleRef={toggleRef}
          hasSidebar={false}
          modelFiltersAvailable={false}
          supplierArea
          supplierManagement
          destination="Administration"
          settingsArea={false}
          activityArea={false}
          adminArea
          workspaceDirectoryArea={false}
          phoneNavigation={false}
          brandingName="Niu"
          logo="/logo.png"
          activeWorkspacePath="/"
          activePath={pathname.slice(1)}
          organization={null}
          workspace={null}
          workspaces={[]}
          selectWorkspace={() => {}}
          activeNavigation={undefined}
          scopedNavigation={[]}
          adminSupplierId={supplierId}
          adminSupplierName={supplierName}
          providerDirectoryLoading={loading}
          platform
          modelsHref="/models"
          title="采购约定"
          routeTitleOverride={override}
        />
        <PageHeaderRouteTitleContext.Provider value={controller}>
          {showOverride ? <PageHeader title="模型与报价" syncRouteTitle /> : null}
        </PageHeaderRouteTitleContext.Provider>
      </SidebarProvider>
    </MemoryRouter>
  );
}

function renderWithRouter(routes: React.ReactNode, initialEntries = ['/admin/reports']) {
  const ctx = {
    token: 'test-admin-token',
    session: {
      kind: 'installation',
      permissions: { read: true, write: true, manage_operators: true, platform_admin: true },
      operator: null,
    },
    providerDirectory: [{ id: '11111111-1111-1111-1111-111111111111', slug: 'google', name: 'Google AI Studio' }],
    providerDirectoryLoading: false,
    providerDirectoryError: '',
    reloadProviderDirectory: vi.fn(),
    workspaces: [],
    workspace: null,
    organizations: [],
    organization: null,
  } as unknown as DashboardContext;

  return render(
    <MemoryRouter initialEntries={initialEntries}>
      <Routes>
        <Route element={<Outlet context={ctx} />}>{routes}</Route>
      </Routes>
    </MemoryRouter>,
  );
}

describe('Batch 6 financial truth, precision, and invalid-link coverage', () => {
  it('renders non-zero pending_external_refund_freezes_nanos and discloses pending cost verification instead of 100.0% margin', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.includes('/api/v1/admin/finance/position')) {
        return Response.json({
          currency: 'USD',
          from: '2026-12-01T00:00:00Z',
          until: '2026-12-15T23:59:59Z',
          data: [
            {
              supplier_id: '11111111-1111-1111-1111-111111111111',
              supplier_name: 'Google AI Studio',
              supplier_slug: 'google',
              model_alias: 'gemini-2.5-flash-lite',
              currency: 'USD',
              customer_charge_nanos: '10000000000',
              customer_refunds_nanos: '0',
              consumed_gift_allowance_nanos: '0',
              net_customer_revenue_nanos: '10000000000',
              customer_cash_applied_nanos: '10000000000',
              customer_outstanding_credit_nanos: '0',
              earning_nanos: null,
              settled_earning_nanos: '0',
              unsettled_earning_nanos: '0',
              known_upstream_cost_subtotal_nanos: null,
              net_contribution_nanos: null,
              matched_attempts: '0',
              unresolved_attempts: '2',
              matched_request_examples: [],
              pending_attempts: [],
            },
          ],
        });
      }
      if (url.includes('/api/v1/admin/finance/summary')) {
        return Response.json({
          currency: 'USD',
          from: '2026-12-01T00:00:00Z',
          until: '2026-12-15T23:59:59Z',
          recognized_revenue_nanos: '10000000000',
          nominal_consumption_nanos: '10000000000',
          customer_refunds_nanos: '0',
          consumed_gift_allowance_nanos: '0',
          known_gift_allowance_subtotal_nanos: '0',
          balance_funding_receipts_nanos: '25000000000',
          external_invoice_receipts_nanos: '0',
          simulated_funding_receipts_nanos: '0',
          issued_gifts_nanos: '0',
          verified_cash_receipts_nanos: '25000000000',
          verified_external_cash_refunds_nanos: '2000000000',
          pending_external_refund_freezes_nanos: '5500000000',
          unfrozen_failed_refund_requests_nanos: '1250000000',
          unfrozen_failed_refund_count: '1',
          simulated_credit_withdrawals_nanos: '3000000000',
          recorded_funding_reversals_nanos: '2000000000',
          promotional_credits_issued_nanos: '0',
          balance_adjustments_nanos: '0',
          balance_credit_sources: {
            prepaid_cash_nanos: '15000000000',
            known_prepaid_cash_subtotal_nanos: '15000000000',
            simulated_funding_accounts: '0',
            uncovered_accounts: '0',
            outstanding_credit_nanos: '0',
          },
        });
      }
      return Response.json({ data: [] });
    });
    vi.stubGlobal('fetch', fetchMock);

    renderWithRouter(<Route path="/admin/reports" element={<CommercialPositionPage />} />, ['/admin/reports?tab=cash']);

    // Cash tab must display the real pending_external_refund_freezes_nanos ($5.50),
    // never silently drop it or merge it into verified refunds!
    expect(await screen.findByText(/Pending external cash refund freezes/i)).toBeTruthy();
    expect(screen.getAllByText(/\$5\.50/).length).toBeGreaterThan(0);
    expect(screen.getByText(/Unfrozen failed refund requests/i)).toBeTruthy();
    expect(screen.getByText(/Simulated credit withdrawals/i)).toBeTruthy();
    expect(screen.getByRole('button', { name: /Export CSV/i })).toBeTruthy();
    // Missing supplier cost must NEVER be presented as 100.0% gross margin.
    expect(screen.queryByText('100.0%')).toBeNull();
  });

  it('preserves exact i64::MAX decimal integer strings and renders structured JSON dimensions without [object Object]', async () => {
    const reconcilePayloads: unknown[] = [];
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.includes('/breakdowns')) {
        return Response.json({
          data: [
            {
              attempt_id: '22222222-2222-2222-2222-222222222222',
              provider_id: '11111111-1111-1111-1111-111111111111',
              vendor_id: null,
              vendor_revision: 3,
              account_scope_key: 'acct:prod-primary',
              model_alias: 'gemini-2.5-flash-lite',
              agreement_id: null,
              agreement_revision: 2,
              price_evidence_revision: 4,
              currency: 'USD',
              applied_time_band: 'holiday_calendar_absent_peak_bound',
              context_minimum_input_tokens: 0,
              reserved_bound_nanos: '9223372036854775807',
              base_unadjusted_nanos: '9007199254740993',
              settled_payable_nanos: '9223372036854775807',
              reconciled_amount_nanos: null,
              variance_nanos: null,
              reconciliation_status: 'pending_reconciliation',
              variance_reason: null,
              supported_dimensions: [
                { dimension: 'audio_input_tokens', modality: 'AUDIO', tokens: 1200, amount_nanos: '1500000' },
                { dimension: 'input_tokens', modality: 'TEXT', tokens: 4000, amount_nanos: '400000' },
              ],
              unsupported_dimensions: [
                { dimension: 'web_search_grounding', reason: 'unsupported_grounding_surcharge' },
              ],
              reconciled_by_actor: null,
              reconciled_at: null,
              created_at: '2026-12-15T10:00:00Z',
              updated_at: '2026-12-15T10:00:00Z',
            },
          ],
        });
      }
      if (url.includes('/reconcile') && init?.method === 'POST') {
        reconcilePayloads.push(JSON.parse(String(init.body)));
        return Response.json({
          data: {
            attempt_id: '22222222-2222-2222-2222-222222222222',
            reconciliation_status: 'reconciled',
            reconciled_amount_nanos: '9223372036854775807',
          },
        });
      }
      return Response.json({ data: [] });
    });
    vi.stubGlobal('fetch', fetchMock);

    const user = userEvent.setup();
    renderWithRouter(
      <Route
        path="/admin/reports"
        element={
          <ProviderPayableBreakdowns
            token="test-admin-token"
            providerId="11111111-1111-1111-1111-111111111111"
            refreshSignal={0}
            onReconciled={vi.fn()}
          />
        }
      />,
    );

    expect(await screen.findByText('gemini-2.5-flash-lite')).toBeTruthy();
    // Structured JSON dimensions and time band must be human-readable — zero [object Object], zero raw snake_case!
    expect(document.body.textContent).not.toContain('[object Object]');
    expect(document.body.textContent).not.toContain('holiday_calendar_absent_peak_bound');
    expect(document.body.textContent).not.toContain('audio_input_tokens');
    expect(document.body.textContent).not.toContain('22222222-2222-2222-2222-222222222222');
    expect(screen.getByText(/Audio input/i)).toBeTruthy();
    expect(screen.getByText(/Conservative peak bound/i)).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Reconcile' }));
    const amountInput = await screen.findByLabelText(/Confirmed payable/i);
    // Exact decimal representation of i64::MAX nanos = 9223372036.854775807
    expect((amountInput as HTMLInputElement).value).toBe('9223372036.854775807');

    // Exceeding i64::MAX must be blocked cleanly before submission.
    await user.clear(amountInput);
    await user.type(amountInput, '9223372036.854775808');
    await user.type(screen.getByLabelText(/Invoice reference & variance reason/i), 'Invoice #101');
    await user.click(screen.getByRole('button', { name: 'Confirm payable' }));
    expect(await screen.findByRole('alert')).toBeTruthy();
    expect(reconcilePayloads).toHaveLength(0);

    // Exact i64::MAX must submit as exact decimal integer string "9223372036854775807".
    await user.clear(amountInput);
    await user.type(amountInput, '9223372036.854775807');
    await user.click(screen.getByRole('button', { name: 'Confirm payable' }));
    await waitFor(() => expect(reconcilePayloads).toHaveLength(1));
    expect(reconcilePayloads[0]).toEqual({
      reconciled_amount_nanos: '9223372036854775807',
      variance_reason: 'Invoice #101',
    });
  });

  it('keeps task title, stops loading, and offers Back to providers on confirmed invalid provider links without jumping away', () => {
    renderWithRouter(
      <Route path="/admin/providers/:providerId/:section" element={<ProvidersRoute />} />,
      ['/admin/providers/nonexistent-provider/usage'],
    );
    expect(screen.getByText('Provider unavailable')).toBeTruthy();
    expect(screen.queryByText(/Loading Provider/i)).toBeNull();
    const backLink = screen.getByRole('link', { name: 'Back to providers' });
    expect(backLink.getAttribute('href')).toBe('/admin/providers');
  });

  it('exposes the 10-entry, 3-group R1 admin sidebar information architecture', () => {
    const groups = getAdminNavGroups();
    expect(groups.map(g => g.id)).toEqual(['supply-and-commercial', 'finance-and-evidence', 'platform']);
    expect(groups.flatMap(g => g.items.map(i => i.to))).toEqual([
      '/admin',
      '/admin/providers',
      '/admin/routing',
      '/admin/pricing',
      '/admin/customers',
      '/admin/reports',
      '/admin/requests',
      '/admin/incidents',
      '/admin/audit',
      '/admin/settings',
    ]);
  });

  it('shows localized loading title then resolved provider name on direct /models link without UUID or stale Loading Provider text', () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    try {
      const { rerender } = render(
        <ProviderHeaderHarness
          loading
          supplierName=""
          supplierId="magnolia-local"
          pathname="/admin/providers/magnolia-local/models"
          showOverride={false}
        />,
      );
      expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('正在加载供应商…');
      expect(screen.queryByText(/Loading Provider/i)).toBeNull();

      // Even if a transient error/override PageHeader mounts and then unmounts once loaded,
      // ShellHeader must recover cleanly to the live resolved Provider name, never stale text.
      rerender(
        <ProviderHeaderHarness
          loading
          supplierName=""
          supplierId="magnolia-local"
          pathname="/admin/providers/magnolia-local/models"
          showOverride
        />,
      );
      expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('模型与报价');

      rerender(
        <ProviderHeaderHarness
          loading={false}
          supplierName="Magnolia Local"
          supplierId="magnolia-local"
          pathname="/admin/providers/magnolia-local/models"
          showOverride={false}
        />,
      );
      expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('Magnolia Local');
      expect(screen.queryByText(/Loading Provider/i)).toBeNull();

      // UUID direct links must never expose the raw UUID in the header while loading.
      const uuid = '11111111-2222-3333-4444-555555555555';
      rerender(
        <ProviderHeaderHarness
          loading
          supplierName=""
          supplierId={uuid}
          pathname={`/admin/providers/${uuid}/models`}
          showOverride={false}
        />,
      );
      expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('正在加载供应商…');
      expect(screen.getByRole('heading', { level: 1 }).textContent).not.toContain(uuid);
    } finally {
      localStorage.removeItem('niu-dashboard-locale');
    }
  });
});
