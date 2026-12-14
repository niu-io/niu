vi.mock('@/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({ currency: 'USD', error: '', reload: () => {} }),
}));

import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ProvidersRoute from '@/features/providers/page';
import { clearSessionCache } from '@/lib/query-cache';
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

afterEach(() => {
  clearSessionCache();
  vi.unstubAllGlobals();
});

function setupUnifiedProvider(initialEntry = '/admin/providers/qiniu') {
  const profile = {
    id: providerUuid,
    slug: 'qiniu',
    name: 'Qiniu',
    description: 'Cloud inference gateway',
    website_url: 'https://qiniu.com',
    logo_url: '',
    model_access_mode: 'all' as const,
    default_discount_bps: 10000,
    allowlisted_models: [] as string[],
    blocklisted_models: [] as string[],
    revision: 1,
  };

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

  const calls: Array<{ path: string; method: string; body?: Record<string, unknown> }> = [];

  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      const method = init?.method ?? 'GET';
      const body =
        typeof init?.body === 'string' && init.body
          ? (JSON.parse(init.body) as Record<string, unknown>)
          : undefined;
      calls.push({ path, method, body });

      if (path === '/api/v1/session') return Response.json({ data: session });
      if (path === '/api/v1/admin/providers/presets') {
        return Response.json({
          data: [
            {
              id: 'qiniu',
              name: 'Qiniu',
              protocol: 'openai',
              api_base: 'https://api.qnaigc.com/v1',
              website: 'https://developer.qiniu.com/aitokenapi/13379/real-time-ai-interface-api',
              api_key_url: 'https://portal.qiniu.com/ai-inference/api-key',
              api_key_url_kind: 'direct',
              model_families: ['qiniu', 'conatus'],
              known_model_names: [],
            },
          ],
        });
      }
      if (path === '/api/v1/admin/providers') {
        return Response.json({
          data: [
            {
              id: providerUuid,
              slug: 'qiniu',
              name: 'Qiniu',
              api_keys: 1,
              configured_api_keys: 1,
              enabled_api_keys: 1,
              ready_models: 2,
              ready_offers: 2,
              members: 0,
            },
          ],
        });
      }
      if (path === `/api/v1/admin/providers/${providerUuid}` || path === '/api/v1/admin/providers/qiniu') {
        return Response.json({ data: profile });
      }
      if (path.endsWith('/integration')) {
        return Response.json({
          data: { integration_type: 'qiniu', effective_type: 'qiniu', source: 'provider', revision: 1 },
        });
      }
      if (path.startsWith('/api/v1/admin/providers/connections') && method === 'GET') {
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
              key_ordinal: 1,
              credential_hint: '•••• 9A2B',
              verification_status: 'verified',
              integration_type: 'qiniu',
              provider: { id: providerUuid, name: 'Qiniu' },
              supplier: { id: providerUuid, name: 'Qiniu' },
            },
          ],
        });
      }
      if (path.includes('/administration?days=90')) {
        return Response.json({
          data: {
            balances: [],
            consumption: [],
            settlements: [],
            offers_has_more: false,
            offers: [],
          },
        });
      }
      return Response.json({ data: {} });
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

describe('Provider detail Keys and Usage & settlement surface', () => {
  it('renders visible provider identity, unified Keys / Usage & settlement tabs, key rows, and zero manual import or purchase discount controls', async () => {
    const { calls } = setupUnifiedProvider('/admin/providers/qiniu');
    const user = userEvent.setup();

    expect(await screen.findByRole('heading', { name: 'Qiniu' })).toBeTruthy();
    expect(await screen.findByText('Key 1 · •••• 9A2B')).toBeTruthy();
    expect(screen.getByRole('tab', { name: 'Keys' })).toBeTruthy();
    expect(screen.getByRole('tab', { name: 'Usage & settlement' })).toBeTruthy();
    // Zero legacy duplicate tabs or manual import / purchase discount controls
    expect(screen.queryByRole('tab', { name: 'Configuration' })).toBeNull();
    expect(screen.queryByRole('tab', { name: 'Analytics' })).toBeNull();
    expect(screen.queryByRole('button', { name: /Import and apply rules/i })).toBeNull();
    expect(screen.queryByText(/Access rules and purchase discount/i)).toBeNull();
    expect(screen.queryByText(/No models synced yet/i)).toBeNull();
    expect(calls.some(c => c.path.includes('/members'))).toBe(false);

    // Profile & integration tucked under collapsed disclosure at bottom; built-in brand cannot switch to rival brand
    await user.click(screen.getByText('Profile and integration'));
    await screen.findByRole('heading', { name: 'Business profile' });
    expect(await screen.findByText(/Qiniu · Built-in preset/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Edit integration' })).toBeNull();
  });

  it.each([
    ['/admin/providers/qiniu/members', '/admin/providers/qiniu'],
    ['/admin/providers/qiniu/keys', '/admin/providers/qiniu'],
    ['/admin/providers/qiniu/models', '/admin/providers/qiniu'],
    ['/admin/providers/qiniu/settings', '/admin/providers/qiniu'],
    ['/admin/providers/qiniu/settlements', '/admin/providers/qiniu/usage'],
  ])('redirects legacy subroute %s to %s', async (from, expected) => {
    const { router } = setupUnifiedProvider(from);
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
          return Response.json({
            data: [{ id: customId, slug: 'my-gateway', name: 'My Gateway', api_keys: 0, models: 0 }],
          });
        }
        if (path === `/api/v1/admin/providers/${customId}`) {
          return Response.json({
            data: {
              id: customId,
              slug: 'my-gateway',
              name: 'My Gateway',
              description: '',
              website_url: '',
              logo_url: '',
              model_access_mode: 'all',
              default_discount_bps: 10000,
              allowlisted_models: [],
              blocklisted_models: [],
              revision: 1,
            },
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
      [{ path: '/admin/providers/:providerId', element: <ProvidersRoute /> }],
      { initialEntries: ['/admin/providers/my-gateway'] },
    );
    render(<RouterProvider router={router} />);
    const user = userEvent.setup();

    await user.click(await screen.findByText('Profile and integration'));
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
