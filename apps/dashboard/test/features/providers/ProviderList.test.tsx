import { render, screen, within, waitFor, fireEvent } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, RouterProvider, createMemoryRouter } from 'react-router';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { clearSessionCache } from '../../../app/lib/query-cache';
import ProviderList from '../../../app/features/providers/ProviderList';

vi.mock('../../../app/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    token: 'fixture',
    organization: { id: 'org', name: 'Example organization' },
    refreshWorkspace: async () => {},
  }),
}));

function jsonResponse(payload: unknown, status = 200) {
  return new Response(JSON.stringify(payload), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

const defaultProviders = [
  { id: 'fixture', name: 'Example', members: 0, api_keys: 0, models: 0, keys: [] },
  { id: 'active', name: 'Active provider', members: 0, api_keys: 1, models: 25, keys: [] },
];

beforeEach(() => {
  clearSessionCache();
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path === '/api/v1/admin/providers/presets') return jsonResponse({ data: [] });
      if (path === '/api/v1/admin/providers') return jsonResponse({ data: defaultProviders, pending_connect_jobs: [] });
      return jsonResponse({ data: {} });
    }),
  );
});

afterEach(() => {
  vi.unstubAllGlobals();
});

it('connects a built-in preset with a single key field and highlights duplicate keys without creating a second record', async () => {
  let posts = 0;
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      const method = init?.method ?? 'GET';
      if (path === '/api/v1/admin/providers/presets') {
        return jsonResponse({
          data: [
            {
              id: 'babelark',
              name: 'BabelArk',
              protocol: 'openai',
              api_base: 'https://api.babelark.ai/v1',
              website: 'https://api.babelark.ai',
              model_families: ['babelark'],
              known_model_names: [],
              price_support: 'native_ratios',
              price_source: 'https://api.babelark.ai/api/pricing',
              adapter_version: '2026-11-06.1',
              capabilities: [],
              price_currency: null,
            },
          ],
        });
      }
      if (path === '/api/v1/admin/providers') {
        return jsonResponse({
          data: posts
            ? [
                {
                  id: 'prov-ba',
                  slug: 'babelark',
                  name: 'BabelArk',
                  integration_type: 'babelark',
                  ready_models: 0,
                  keys: [
                    {
                      id: 'vendor-ba-1',
                      name: 'BabelArk',
                      adapter: 'openai',
                      api_base: 'https://api.babelark.ai/v1',
                      enabled: true,
                      revision: 1,
                      has_credential: true,
                      key_ordinal: 1,
                      credential_hint: '•••• 4567',
                      verification_status: 'verified',
                    },
                  ],
                },
              ]
            : [],
          pending_connect_jobs: [],
        });
      }
      if (path === '/api/v1/admin/providers/presets/babelark/keys' && method === 'POST') {
        posts += 1;
        return jsonResponse({
          outcome: 'duplicate',
          duplicate: true,
          data: { id: 'vendor-ba-1' },
        });
      }
      throw new Error(`Unexpected ${method} ${path}`);
    }),
  );
  const user = userEvent.setup();
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  await user.click(await screen.findByRole('button', { name: 'Set up BabelArk' }));
  const dialog = screen.getByRole('dialog');
  expect(within(dialog).queryByRole('link')).toBeNull();
  await user.type(within(dialog).getByLabelText('API key'), 'sk-babelark-duplicate-4567');
  await user.click(within(dialog).getByRole('button', { name: 'Confirm' }));

  expect(await screen.findByRole('status')).toHaveProperty(
    'textContent',
    'This key already exists; no changes were made.',
  );
  expect(posts).toBe(1);
});

it('opens the newly created custom Provider directly without refreshing the directory', async () => {
  const calls: Array<{ path: string; method: string; body?: unknown }> = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      const method = init?.method ?? 'GET';
      const body = typeof init?.body === 'string' ? JSON.parse(init.body) : undefined;
      calls.push({ path, method, body });
      if (method === 'POST') return jsonResponse({ data: { id: 'new-provider' } });
      return jsonResponse({ data: [], pending_connect_jobs: [] });
    }),
  );
  const router = createMemoryRouter(
    [
      { path: '/admin/providers', element: <ProviderList /> },
      { path: '/admin/providers/:providerId', element: <h1>New Provider configuration</h1> },
    ],
    { initialEntries: ['/admin/providers'] },
  );
  render(<RouterProvider router={router} />);
  const user = userEvent.setup();
  await user.click(await screen.findByRole('button', { name: 'Add custom endpoint' }));
  await user.type(screen.getByLabelText('Provider name'), 'New Provider');
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Add Provider' }));
  await screen.findByRole('heading', { name: 'New Provider configuration' });
  expect(router.state.location.pathname).toBe('/admin/providers/new-provider');
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(calls.filter(c => c.method === 'POST')).toHaveLength(1);
  expect(calls.find(c => c.method === 'POST')?.body).toEqual({ name: 'New Provider' });
});

it('creates the optional profile in one request and opens the returned Provider slug', async () => {
  const { providerLogoPresets } = await import('@/features/providers/provider-logos');
  const writes: Array<{ body: unknown }> = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (_input: RequestInfo | URL, init?: RequestInit) => {
      const method = init?.method ?? 'GET';
      if (method === 'POST') {
        writes.push({ body: JSON.parse(String(init?.body)) });
        return jsonResponse({ data: { id: 'new-provider', slug: 'complete-provider' } });
      }
      return jsonResponse({ data: [], pending_connect_jobs: [] });
    }),
  );
  const router = createMemoryRouter(
    [
      { path: '/admin/providers', element: <ProviderList /> },
      { path: '/admin/providers/:providerId', element: <h1>Provider profile created</h1> },
    ],
    { initialEntries: ['/admin/providers'] },
  );
  render(<RouterProvider router={router} />);
  const user = userEvent.setup();
  await user.click(await screen.findByRole('button', { name: 'Add custom endpoint' }));
  await user.click(screen.getByLabelText('Provider name'));
  await user.paste(' Complete Provider ');
  await user.click(screen.getByLabelText('Website (optional)'));
  await user.paste('https://example.com');
  await user.click(screen.getByLabelText('Description (optional)'));
  await user.paste(' Model services ');
  await user.click(screen.getByRole('button', { name: 'Choose Provider logo' }));
  await user.click(screen.getByRole('menuitemradio', { name: 'OpenRouter', exact: true }));
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Add Provider' }));
  await screen.findByRole('heading', { name: 'Provider profile created' });
  expect(router.state.location.pathname).toBe('/admin/providers/complete-provider');
  expect(writes).toHaveLength(1);
  expect(writes[0].body).toEqual({
    name: 'Complete Provider',
    website_url: 'https://example.com',
    description: 'Model services',
    logo_url: providerLogoPresets[0].url,
  });
});

it('retains all profile fields after a rejected submission and resets them when reopening', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (_input: RequestInfo | URL, init?: RequestInit) => {
      if (init?.method === 'POST') {
        return jsonResponse({ error: { message: 'Invalid logo URL.' } }, 400);
      }
      return jsonResponse({ data: [], pending_connect_jobs: [] });
    }),
  );
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  const user = userEvent.setup();
  const open = async () =>
    user.click(await screen.findByRole('button', { name: 'Add custom endpoint' }));
  await open();
  await user.type(screen.getByLabelText('Provider name'), 'Provider draft');
  await user.type(screen.getByLabelText('Website (optional)'), 'https://example.com');
  await user.type(screen.getByLabelText('Description (optional)'), 'Keep this description');
  await user.type(screen.getByLabelText('Logo URL (optional)'), 'https://example.com/logo.svg');
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Add Provider' }));
  await screen.findByText('Invalid logo URL.');
  expect((screen.getByLabelText('Website (optional)') as HTMLInputElement).value).toBe('https://example.com');
  expect((screen.getByLabelText('Description (optional)') as HTMLTextAreaElement).value).toBe('Keep this description');
  expect((screen.getByLabelText('Logo URL (optional)') as HTMLInputElement).value).toBe('https://example.com/logo.svg');
  await user.click(screen.getByRole('button', { name: 'Cancel' }));
  await open();
  for (const label of ['Provider name', 'Website (optional)', 'Description (optional)', 'Logo URL (optional)']) {
    expect((screen.getByLabelText(label) as HTMLInputElement).value).toBe('');
  }
});

it('does not invite duplicate creation when a successful response omits the new identity', async () => {
  let writes = 0;
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      if (init?.method === 'POST') {
        writes += 1;
        return jsonResponse({ data: {} });
      }
      if (path === '/api/v1/admin/providers/presets') return jsonResponse({ data: [] });
      return jsonResponse({
        data: writes ? [{ id: 'saved-provider', name: 'Saved Provider', members: 0, api_keys: 0, models: 0, keys: [] }] : [],
        pending_connect_jobs: [],
      });
    }),
  );
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  const user = userEvent.setup();
  await user.click(await screen.findByRole('button', { name: 'Add custom endpoint' }));
  await user.type(screen.getByLabelText('Provider name'), 'Saved Provider');
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Add Provider' }));
  await screen.findByText(/Provider was created, but its page could not be opened/);
  await user.click(screen.getByRole('button', { name: 'Retry' }));
  await screen.findByRole('link', { name: 'Saved Provider' });
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(writes).toBe(1);
});

it('restores the opening control after cancelling creation and deletion', async () => {
  const user = userEvent.setup();
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  await screen.findByRole('link', { name: 'Example' });
  const add = screen.getByRole('button', { name: 'Add custom endpoint' });
  await user.click(add);
  let dialog = screen.getByRole('dialog');
  expect(document.activeElement).toBe(within(dialog).getByRole('textbox', { name: 'Provider name' }));
  await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(document.activeElement).toBe(add));
  const actions = screen.getByRole('button', { name: 'Actions for Example' });
  await user.click(actions);
  await user.click(screen.getByRole('menuitem', { name: 'Delete Provider' }));
  dialog = screen.getByRole('dialog');
  await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(document.activeElement).toBe(actions));
});

it('explains why a populated provider cannot be deleted before submission', async () => {
  const user = userEvent.setup();
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  await user.click(await screen.findByRole('button', { name: 'Actions for Active provider' }));
  await user.click(screen.getByRole('menuitem', { name: 'Delete Provider' }));
  const dialog = screen.getByRole('dialog');
  expect(within(dialog).getByText(/has API keys or models and cannot be deleted/)).toBeTruthy();
  expect((within(dialog).getByRole('button', { name: 'Delete Provider' }) as HTMLButtonElement).disabled).toBe(true);
});

it.each(['transport', 'server', 'timeout'])('reconciles uncertain Provider creation (%s) without a second write', async failure => {
  let writes = 0;
  let saved = false;
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      const method = init?.method ?? 'GET';
      if (method === 'POST') {
        writes += 1;
        saved = true;
        if (failure === 'transport') throw new TypeError('Connection lost');
        return jsonResponse({ error: { message: 'Unavailable' } }, failure === 'timeout' ? 408 : 503);
      }
      if (path === '/api/v1/admin/providers/presets') return jsonResponse({ data: [] });
      return jsonResponse({
        data: saved ? [{ id: 'created', name: 'Saved business', members: 0, api_keys: 0, models: 0, keys: [] }] : [],
        pending_connect_jobs: [],
      });
    }),
  );
  const user = userEvent.setup();
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  await user.click(await screen.findByRole('button', { name: 'Add custom endpoint' }));
  await user.type(screen.getByLabelText('Provider name'), 'Saved business');
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Add Provider' }));
  expect(await screen.findByText(/Provider creation could not be confirmed/)).toBeTruthy();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(writes).toBe(1);
  await user.click(screen.getByRole('button', { name: 'Retry' }));
  await screen.findByRole('link', { name: 'Saved business' });
  expect(writes).toBe(1);
});

it('keeps a rejected Provider name editable without read recovery', async () => {
  let writes = 0;
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      if (init?.method === 'POST') {
        writes += 1;
        return jsonResponse({ error: { message: 'Provider name is already used.' } }, 409);
      }
      if (path === '/api/v1/admin/providers/presets') return jsonResponse({ data: [] });
      return jsonResponse({ data: [], pending_connect_jobs: [] });
    }),
  );
  const user = userEvent.setup();
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  await user.click(await screen.findByRole('button', { name: 'Add custom endpoint' }));
  await user.type(screen.getByLabelText('Provider name'), 'Existing business');
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Add Provider' }));
  expect(await screen.findByText('Provider name is already used.')).toBeTruthy();
  expect((screen.getByLabelText('Provider name') as HTMLInputElement).value).toBe('Existing business');
  expect(writes).toBe(1);
});

it('shows saved logos and default fallbacks without a redundant configuration status column', async () => {
  const { supplierLogoPresets } = await import('@/features/providers/provider-logos');
  const preset = supplierLogoPresets[0];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) => {
      if (String(input).endsWith('/presets')) return jsonResponse({ data: [] });
      return jsonResponse({
        data: [
          { id: 'preset', name: 'Preset provider', logo_url: preset.url, members: 0, keys: [] },
          { id: 'custom', name: 'Custom provider', logo_url: 'https://example.com/logo.png', members: 0, keys: [] },
          { id: 'default', name: 'Default provider', logo_url: '', members: 0, keys: [] },
        ],
        pending_connect_jobs: [],
      });
    }),
  );
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  const presetLink = await screen.findByRole('link', { name: 'Preset provider', exact: true });
  expect(presetLink.closest('section')?.querySelector('img')?.getAttribute('src')).toBe(preset.src);
  const customCard = screen.getByRole('link', { name: 'Custom provider', exact: true }).closest('section')!;
  expect(customCard.querySelector('img')?.getAttribute('src')).toBe('https://example.com/logo.png');
  fireEvent.error(customCard.querySelector('img')!);
  expect(customCard.querySelector('img')).toBeNull();
  expect(customCard.querySelector('svg')).toBeTruthy();
  const defaultCard = screen.getByRole('link', { name: 'Default provider', exact: true }).closest('section')!;
  expect(defaultCard.querySelector('svg')).toBeTruthy();
  expect(screen.queryByRole('columnheader', { name: 'Configuration', exact: true })).toBeNull();
});

it('derives commercial supply readiness only from explicitly authorized active offers', async () => {
  const { supplierAvailability } = await import('@/features/providers/provider-setup');
  const configured = { api_keys: 1, enabled_api_keys: 1, models: 2, enabled_model_routes: 2, offers: 1, ready_offers: 0 };
  expect(supplierAvailability({ ...configured }).label).toBe('No models active');
  expect(supplierAvailability({ ...configured }).action).toBe('Configure');
  expect(supplierAvailability({ ...configured, ready_offers: 1 }).label).toBe('Ready');
  expect(supplierAvailability({ ...configured, ready_offers: 1 }).action).toBe('Configure');
  expect(supplierAvailability({ ...configured, ready_offers: undefined }).label).toBe('Status unavailable');
});

it('does not require commercial authorization for administrator-managed internal models', async () => {
  const { providerAvailability } = await import('@/features/providers/provider-setup');
  expect(providerAvailability({ api_keys: 1, internal_api_keys: 1, internal_model_routes: 2 })).toMatchObject({
    label: 'Models configured',
    section: 'config',
    usable: false,
  });
  expect(providerAvailability({ api_keys: 1, internal_api_keys: 1, internal_model_routes: 0 })).toMatchObject({
    label: 'API key saved',
    action: 'Configure',
    section: 'config',
  });
});

it('uses backend presets dynamically without exposing endpoint URLs or connection settings in the key dialog', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) =>
      jsonResponse({
        data: String(input).endsWith('/presets')
          ? [
              {
                id: 'deepseek',
                name: 'DeepSeek',
                protocol: 'openai',
                api_base: 'https://api.deepseek.com',
                website: 'https://platform.deepseek.com/api_keys',
                api_key_url: 'https://platform.deepseek.com/api_keys',
                api_key_url_kind: 'direct',
                model_families: ['deepseek'],
                known_model_names: [],
                price_support: 'official_markdown',
                price_source: 'https://api-docs.deepseek.com/quick_start/pricing.md',
                adapter_version: '2026-11-06.1',
                capabilities: [],
                price_currency: 'USD',
              },
            ]
          : [],
        pending_connect_jobs: [],
      }),
    ),
  );
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  const user = userEvent.setup();
  const connect = await screen.findByRole('button', { name: 'Set up DeepSeek' });
  expect(screen.queryByText('https://api.deepseek.com')).toBeNull();
  expect(screen.queryByRole('button', { name: 'Set up OpenRouter' })).toBeNull();
  connect.focus();
  await user.keyboard('{Enter}');
  const dialog = await screen.findByRole('dialog');
  expect(within(dialog).getByLabelText('API key')).toBeTruthy();
  expect(within(dialog).queryByText('Connection settings')).toBeNull();
  expect(within(dialog).queryByLabelText('API base URL')).toBeNull();
  await user.keyboard('{Escape}');
  await waitFor(() => expect(document.activeElement).toBe(connect));
});

it('shows configured Providers once with View models and excludes them from available presets', async () => {
  let releaseDirectory!: () => void;
  const directory = new Promise<void>(resolve => {
    releaseDirectory = resolve;
  });
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (!path.endsWith('/presets')) {
        await directory;
        return jsonResponse({
          data: [
            {
              id: 'prov-or',
              slug: 'openrouter',
              name: 'OpenRouter',
              integration_type: 'openrouter',
              members: 0,
              api_keys: 1,
              ready_models: 12,
              keys: [
                {
                  id: 'k-or-1',
                  name: 'OpenRouter',
                  adapter: 'openrouter',
                  api_base: 'https://openrouter.ai/api/v1',
                  enabled: true,
                  revision: 1,
                  has_credential: true,
                  key_ordinal: 1,
                  credential_hint: '•••• 4A2F',
                  verification_status: 'verified',
                },
              ],
            },
          ],
          pending_connect_jobs: [],
        });
      }
      return jsonResponse({
        data: [
          {
            id: 'openrouter',
            name: 'OpenRouter',
            protocol: 'openrouter',
            api_base: 'https://openrouter.ai/api/v1',
            website: 'https://openrouter.ai/settings/keys',
            api_key_url: 'https://openrouter.ai/settings/keys',
            api_key_url_kind: 'direct',
            model_families: ['openrouter'],
            known_model_names: [],
          },
          {
            id: 'deepseek',
            name: 'DeepSeek',
            protocol: 'openai',
            api_base: 'https://api.deepseek.com',
            website: 'https://platform.deepseek.com/api_keys',
            api_key_url: 'https://platform.deepseek.com/api_keys',
            api_key_url_kind: 'direct',
            model_families: ['deepseek'],
            known_model_names: [],
          },
        ],
      });
    }),
  );
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  releaseDirectory();
  const availableList = await screen.findByRole('list', { name: 'Available Providers' });
  expect(within(availableList).queryByText('OpenRouter')).toBeNull();
  const openLink = screen.getByRole('link', { name: 'OpenRouter', exact: true });
  expect(openLink.getAttribute('href')).toBe('/admin/providers/openrouter');
  expect(screen.getByRole('link', { name: 'View models' })).toBeTruthy();
  expect(within(availableList).queryByRole('button', { name: 'Set up OpenRouter' })).toBeNull();
  expect(within(availableList).getByRole('button', { name: 'Set up DeepSeek' })).toBeTruthy();
});

it('shows API key not configured when no API key is configured and distinguishes paused keys from unconfigured rows', async () => {
  const { providerAvailability } = await import('@/features/providers/provider-setup');
  expect(providerAvailability({ api_keys: 0, configured_api_keys: 0, enabled_api_keys: 0, models: 0, ready_offers: 0 })).toMatchObject({
    label: 'Pending setup',
    detail: 'API key not configured.',
    action: 'Configure API key',
    usable: false,
  });
  expect(providerAvailability({ api_keys: 1, configured_api_keys: 0, enabled_api_keys: 0, models: 0, ready_offers: 0 })).toMatchObject({
    label: 'Pending setup',
    detail: 'API key not configured.',
    action: 'Configure API key',
    usable: false,
  });
  expect(providerAvailability({ api_keys: 1, configured_api_keys: 1, enabled_api_keys: 0, models: 4, ready_offers: 0 })).toMatchObject({
    label: 'API keys disabled',
    detail: 'All configured API keys are disabled.',
    action: 'Enable API key',
    usable: false,
  });

  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) =>
      jsonResponse({
        data: String(input).endsWith('/presets')
          ? []
          : [
              {
                id: 'prov-babelark',
                slug: 'babelark',
                name: 'BabelArk',
                members: 0,
                api_keys: 1,
                configured_api_keys: 0,
                enabled_api_keys: 0,
                models: 0,
                offers: 0,
                ready_offers: 0,
                keys: [],
              },
            ],
        pending_connect_jobs: [],
      }),
    ),
  );
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  const babelarkSection = (await screen.findByRole('link', { name: 'BabelArk' })).closest('section')!;
  expect(within(babelarkSection).getByText('API key not configured')).toBeTruthy();
  expect(within(babelarkSection).queryByText(/paused/i)).toBeNull();
});

it('finds TypeSafe preset via TypeSafe, Jev, System One, and SystemOne with Set up accessible name (H1 .58/.61)', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) =>
      jsonResponse({
        data: String(input).endsWith('/presets')
          ? [
              {
                id: 'typesafe',
                name: 'TypeSafe',
                protocol: 'openai',
                api_base: 'https://api.typesafe.ai/v1',
                website: 'https://console.typesafe.ai/keys',
                api_key_url: 'https://console.typesafe.ai/keys',
                api_key_url_kind: 'direct',
                model_families: ['typesafe', 'jev', 'systemone', 'system one'],
                price_support: 'official_catalog_unqualified',
                price_source: 'https://typesafe.ai/pricing',
                adapter_version: '1',
                capabilities: ['models'],
                price_currency: null,
              },
              {
                id: 'google',
                name: 'Google AI Studio',
                protocol: 'gemini',
                api_base: 'https://generativelanguage.googleapis.com/v1beta',
                website: 'https://aistudio.google.com/apikey',
                api_key_url: 'https://aistudio.google.com/apikey',
                api_key_url_kind: 'direct',
                model_families: ['google', 'gemini'],
                price_support: 'official_catalog_unqualified',
                price_source: 'https://aistudio.google.com/docs/pricing',
                adapter_version: '1',
                capabilities: ['models'],
                price_currency: null,
              },
            ]
          : [],
        pending_connect_jobs: [],
      }),
    ),
  );
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  const search = await screen.findByRole('searchbox');
  for (const term of ['TypeSafe', 'Jev', 'System One', 'SystemOne']) {
    fireEvent.change(search, { target: { value: term } });
    const availableList = await screen.findByRole('list', { name: 'Available Providers' });
    expect(within(availableList).getByRole('button', { name: 'Set up TypeSafe' })).toBeTruthy();
    expect(within(availableList).queryByRole('button', { name: 'Set up Google AI Studio' })).toBeNull();
  }
});
