vi.mock('@/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({ currency: 'USD', failed: false, error: '', reload: () => {} }),
}));

import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { describe, expect, it, vi } from 'vitest';
import ProvidersRoute from '@/features/providers/page';
import { emptyCapabilities } from '@/features/providers/api';
import type { DashboardContext } from '@/shell/dashboard-context';

const providerUuid = '9cc6b65a-0b19-4f18-8828-89d6038973f0';

const mockContext = vi.hoisted(() => ({ value: {} as DashboardContext }));
vi.mock('@/shell/dashboard-context', async importOriginal => {
  const actual = await importOriginal<typeof import('@/shell/dashboard-context')>();
  return {
    ...actual,
    useDashboardContext: () => mockContext.value,
  };
});

function setupProvider(initialEntry = '/admin/providers/qiniu') {
  const profile = {
    id: providerUuid,
    slug: 'qiniu',
    name: 'Qiniu',
    description: 'Cloud inference gateway',
    website_url: 'https://qiniu.com',
    logo_url: '',
    revision: 1,
  };
  const models = [
    {
      alias: 'qiniu/deepseek-v3',
      public_model_id: 'qiniu/deepseek-v3',
      upstream_model: 'deepseek-v3',
      vendor_id: 'conn-1',
      public_catalog: true,
      enabled: true,
      configured_enabled: true,
      capabilities: emptyCapabilities(),
      pricing: null,
      revision: 1,
      available: true,
      has_text_offer: true,
    },
  ];
  const offers = [
    {
      id: 'offer-1',
      model_alias: 'qiniu/deepseek-v3',
      revision: 'rev-1',
      rate_kind: 'text',
      currency: 'USD',
      prompt_rate: '2000000000',
      completion_rate: '8000000000',
      cached_prompt_rate: null,
      active: true,
      qualified: true,
      route_ready: true,
    },
  ];
  const session = {
    kind: 'installation' as const,
    operating_mode: 'resale',
    permissions: { read: true, write: true, manage_operators: true, platform_admin: true },
  };
  mockContext.value = {
    token: `test-token-${Math.random()}`,
    session,
    providerDirectory: [{ id: providerUuid, slug: 'qiniu', name: 'Qiniu' }],
    providerDirectoryLoading: false,
    providerDirectoryError: '',
    workspace: { id: 'ws-default', slug: 'default', name: 'Default' },
    workspaces: [{ id: 'ws-default', slug: 'default', name: 'Default' }],
    organization: { id: 'org-1', name: 'Org' },
    refreshWorkspace: async () => {},
    refreshModels: async () => {},
  } as unknown as DashboardContext;

  const calls: Array<{ path: string; method: string }> = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      const method = init?.method ?? 'GET';
      calls.push({ path, method });
      if (path === '/api/v1/session') return Response.json({ data: session });
      if (path === '/api/v1/admin/providers') {
        return Response.json({ data: [{ id: providerUuid, slug: 'qiniu', name: 'Qiniu', api_keys: 1, enabled_api_keys: 1, models: 1, offers: 1, ready_offers: 1 }] });
      }
      if (path === `/api/v1/admin/providers/${providerUuid}` || path === '/api/v1/admin/providers/qiniu') {
        return Response.json({ data: profile });
      }
      if (path.endsWith('/integration')) {
        return Response.json({ data: { integration_type: 'qiniu', effective_type: 'qiniu', source: 'provider', revision: 1 } });
      }
      if (path.startsWith('/api/v1/admin/providers/connections') && !path.includes('/models') && !path.includes('/onboarding')) {
        return Response.json({
          data: [
            {
              id: 'conn-1',
              name: 'Qiniu Primary Key',
              adapter: 'openai',
              api_base: 'https://api.qnaigc.com/v1',
              enabled: true,
              revision: 1,
              has_credential: true,
              owner_funded: false,
              access_scope: 'commercial',
              identity: { vendor_id: 'conn-1', provider_id: providerUuid, short_label: 'K-01', key_last4: '1234', same_last4_disambiguator: 1, added_at: '2026-12-10T08:00:00Z', active_vendor_revision: 1 },
              provider: { id: providerUuid, name: 'Qiniu' },
              supplier: { id: providerUuid, name: 'Qiniu' },
            },
          ],
        });
      }
      if (path.endsWith('/models')) return Response.json({ data: models });
      if (path.endsWith('/onboarding')) {
        return Response.json({
          data: {
            latest_job: null,
            recent_jobs: [],
            identity: { vendor_id: 'conn-1', provider_id: providerUuid, short_label: 'K-01', key_last4: '1234', same_last4_disambiguator: 1, added_at: '2026-12-10T08:00:00Z', active_vendor_revision: 1 },
            models: [{
              vendor_id: 'conn-1', vendor_revision: 1, short_label: 'K-01', key_last4: '1234',
              model_alias: 'qiniu/deepseek-v3', upstream_model: 'deepseek-v3',
              probe_status: 'verified', pricing_status: 'verified_official',
              callable_ready: true, vendor_enabled: true, operator_disabled: false,
              selling_price: { currency: 'USD', prompt_rate: '2000000000', completion_rate: '8000000000', request_fee_nanos: '0' },
              pricing_details: { currency: 'USD', prompt_rate_per_1m_nanos: '2000000000', completion_rate_per_1m_nanos: '8000000000' },
            }],
          },
        });
      }
      if (path.endsWith('/agreements')) {
        return Response.json({
          data: [],
          discovered_candidates: [{
            vendor_id: 'conn-1', vendor_revision: 1, short_label: 'K-01', key_last4: '1234',
            model_alias: 'qiniu/deepseek-v3', upstream_model: 'deepseek-v3',
            probe_status: 'verified', pricing_status: 'verified_official',
            callable_ready: true, vendor_enabled: true, operator_disabled: false,
            selling_price: { currency: 'USD', prompt_rate: '2000000000', completion_rate: '8000000000', request_fee_nanos: '0' },
            pricing_details: { currency: 'USD', prompt_rate_per_1m_nanos: '2000000000', completion_rate_per_1m_nanos: '8000000000' },
          }],
        });
      }
      if (path.includes('/offers')) return Response.json({ data: offers, next_after: null });
      if (path.includes('/administration')) return Response.json({ data: { balances: [], consumption: [], media_consumption: [], settlements: [], offers: [], offers_has_more: false } });
      if (path.endsWith('/breakdowns')) return Response.json({ data: [], next_after: null });
      if (path.endsWith('/health')) return Response.json({ data: [] });
      if (path.endsWith('/cooldown')) return Response.json({ data: { active: false, cooling_down: false, awaiting_verification: false, qualifying_failures: 0 } });
      if (path.endsWith('/request-rate-limit')) return Response.json({ data: { requests_per_minute: null, revision: '0' } });
      return Response.json({ data: [] });
    }),
  );

  const router = createMemoryRouter(
    [
      { path: '/admin/providers/:providerId', element: <ProvidersRoute /> },
      { path: '/admin/providers/:providerId/:section', element: <ProvidersRoute /> },
    ],
    { initialEntries: [initialEntry] },
  );
  render(<RouterProvider router={router} />);
  return { router, calls };
}

describe('Four-tab Provider configuration routes', () => {
  it('opens Models & costs by default and renders the configured model without Provider member UI', async () => {
    const { calls } = setupProvider('/admin/providers/qiniu');
    expect(await screen.findByText('deepseek-v3')).toBeTruthy();
    expect(calls.some(c => c.path.includes('/members'))).toBe(false);
  });

  it('opens API keys & health on /admin/providers/qiniu/keys', async () => {
    setupProvider('/admin/providers/qiniu/keys');
    expect(await screen.findByRole('heading', { name: 'Qiniu Primary Key' })).toBeTruthy();
  });

  it('keeps /admin/providers/qiniu/settings free of Edit integration for built-in presets', async () => {
    setupProvider('/admin/providers/qiniu/settings');
    expect(await screen.findByText(/Qiniu · Built-in preset/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Edit integration' })).toBeNull();
  });

  it.each([
    ['/admin/providers/qiniu/members', '/admin/providers/qiniu'],
    ['/admin/providers/qiniu/consumption', '/admin/providers/qiniu/usage'],
  ])('redirects legacy subroute %s to %s', async (from, expected) => {
    const { router } = setupProvider(from);
    await waitFor(() => expect(router.state.location.pathname).toBe(expected));
  });

  it('restricts custom Provider integration options to gateway types (Custom, New API, LiteLLM) and excludes rival commercial brands', async () => {
    const customId = 'cccccccc-dddd-eeee-ffff-000000000000';
    const session = {
      kind: 'installation' as const,
      operating_mode: 'resale',
      permissions: { read: true, write: true, manage_operators: true, platform_admin: true },
    };
    mockContext.value = {
      token: `test-token-custom-${Math.random()}`,
      session,
      providerDirectory: [{ id: customId, slug: 'my-gateway', name: 'My Gateway' }],
      providerDirectoryLoading: false,
      providerDirectoryError: '',
      workspace: { id: 'ws-default', slug: 'default', name: 'Default' },
      workspaces: [{ id: 'ws-default', slug: 'default', name: 'Default' }],
      organization: { id: 'org-1', name: 'Org' },
      refreshWorkspace: async () => {},
      refreshModels: async () => {},
    } as unknown as DashboardContext;

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const path = String(input);
        if (path === '/api/v1/session') return Response.json({ data: session });
        if (path === '/api/v1/admin/providers') {
          return Response.json({ data: [{ id: customId, slug: 'my-gateway', name: 'My Gateway', api_keys: 0, models: 0 }] });
        }
        if (path === `/api/v1/admin/providers/${customId}`) {
          return Response.json({
            data: { id: customId, slug: 'my-gateway', name: 'My Gateway', description: '', website_url: '', logo_url: '', revision: 1 },
          });
        }
        if (path.endsWith('/integration')) {
          return Response.json({
            data: { integration_type: null, effective_type: 'custom', source: 'unspecified', revision: 0 },
          });
        }
        return Response.json({ data: [] });
      }),
    );

    const router = createMemoryRouter(
      [{ path: '/admin/providers/:providerId/:section', element: <ProvidersRoute /> }],
      { initialEntries: ['/admin/providers/my-gateway/settings'] },
    );
    render(<RouterProvider router={router} />);
    const user = userEvent.setup();

    await user.click(await screen.findByRole('button', { name: 'Edit integration' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit integration' });
    await user.click(within(dialog).getByLabelText('Integration'));

    expect(screen.getByRole('menuitemradio', { name: 'Custom' })).toBeTruthy();
    expect(screen.getByRole('menuitemradio', { name: 'New API' })).toBeTruthy();
    expect(screen.getByRole('menuitemradio', { name: 'LiteLLM' })).toBeTruthy();
    expect(screen.queryByRole('menuitemradio', { name: 'OpenRouter' })).toBeNull();
    expect(screen.queryByRole('menuitemradio', { name: 'Qiniu' })).toBeNull();
    expect(screen.queryByRole('menuitemradio', { name: 'DeepSeek' })).toBeNull();
    expect(screen.queryByRole('menuitemradio', { name: 'BabelArk' })).toBeNull();
    expect(screen.queryByRole('menuitemradio', { name: 'FastRouter' })).toBeNull();
  });
});
