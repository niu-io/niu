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

it('connects a custom endpoint in one step with URL + API key and never asks for name or protocol (N1 .60)', async () => {
  const calls: Array<{ path: string; method: string; body?: unknown }> = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      const method = init?.method ?? 'GET';
      const body = typeof init?.body === 'string' ? JSON.parse(init.body) : undefined;
      calls.push({ path, method, body });
      if (path === '/api/v1/admin/providers/custom/connect' && method === 'POST') {
        return jsonResponse({
          outcome: 'connected',
          provider: { id: 'prov-local', slug: 'local-127', name: '127.0.0.1:8081' },
          data: { id: 'v-local-1', credential_hint: '•••• 7K2P' },
        }, 201);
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
  await user.click(await screen.findByRole('button', { name: 'Add custom endpoint' }));
  const dialog = screen.getByRole('dialog');
  expect(within(dialog).queryByLabelText('Provider name')).toBeNull();
  expect(within(dialog).queryByLabelText(/protocol/i)).toBeNull();
  await user.type(within(dialog).getByLabelText('Endpoint URL'), 'http://127.0.0.1:8081/v1');
  await user.type(within(dialog).getByLabelText('API key'), 'sk-local-secret-7K2P');
  await user.click(within(dialog).getByRole('button', { name: 'Confirm' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  const post = calls.find(c => c.path === '/api/v1/admin/providers/custom/connect' && c.method === 'POST');
  expect(post?.body).toEqual({
    api_base: 'http://127.0.0.1:8081/v1',
    api_key: 'sk-local-secret-7K2P',
  });
});

it('clears the API key input when changing the custom endpoint URL and preserves URL on validation error (N1 .60)', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/v1/admin/providers/custom/connect' && init?.method === 'POST') {
        return jsonResponse({ error: { message: 'The provider rejected this API key.' } }, 422);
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
  await user.click(await screen.findByRole('button', { name: 'Add custom endpoint' }));
  const dialog = screen.getByRole('dialog');
  const urlInput = within(dialog).getByLabelText('Endpoint URL') as HTMLInputElement;
  const keyInput = within(dialog).getByLabelText('API key') as HTMLInputElement;
  await user.type(urlInput, 'http://127.0.0.1:8081/v1');
  await user.type(keyInput, 'sk-wrong-key');
  await user.click(within(dialog).getByRole('button', { name: 'Confirm' }));
  await within(dialog).findByRole('alert');
  expect(urlInput.value).toBe('http://127.0.0.1:8081/v1');
  // Editing URL must immediately clear any entered secret so it is never sent to a different host.
  await user.type(urlInput, '/other');
  expect(keyInput.value).toBe('');
});

it('restores the opening control after cancelling custom endpoint and deletion dialogs', async () => {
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
  expect(document.activeElement).toBe(within(dialog).getByLabelText('Endpoint URL'));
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

it('matches an unknown URL search directly to the custom endpoint connect card and opens in place (N1 146)', async () => {
  const user = userEvent.setup();
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  const search = await screen.findByRole('searchbox');
  await user.type(search, 'http://127.0.0.1:9099/v1');
  expect(await screen.findByText('http://127.0.0.1:9099/v1')).toBeTruthy();
  await user.click(screen.getByRole('button', { name: 'Add custom endpoint' }));
  const dialog = await screen.findByRole('dialog');
  expect((within(dialog).getByLabelText('Endpoint URL') as HTMLInputElement).value).toBe('http://127.0.0.1:9099/v1');
});

it('shows exact saved model matches first and suppresses unrelated presets (.43)', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) =>
      jsonResponse({
        data: String(input).endsWith('/presets')
          ? [
              {
                id: 'qwen',
                name: 'Alibaba DashScope',
                protocol: 'openai',
                api_base: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
                model_families: ['qwen'],
                known_model_names: ['qwen-max'],
              },
            ]
          : [
              {
                id: 'prov-local',
                slug: 'local-qwen',
                name: 'Local Qwen',
                known_model_names: ['Qwen2.5-0.5B-Instruct'],
                discovery: {
                  status: 'ready',
                  ready_models: 1,
                  preparing_models: 0,
                  checking_pricing_models: 0,
                  verifying_models: 0,
                  unavailable_models: 0,
                  discovered_models: 1,
                  has_confirmed_receipt: true,
                  credential_status: 'verified',
                  last_attempt_at: null,
                  last_completed_at: null,
                  next_check_at: null,
                  error_code: null,
                  http_status: null,
                },
                keys: [],
              },
            ],
        pending_connect_jobs: [],
      }),
    ),
  );
  const user = userEvent.setup();
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );
  const search = await screen.findByRole('searchbox');
  await user.type(search, 'Qwen2.5-0.5B-Instruct');
  expect(await screen.findByRole('link', { name: 'Local Qwen' })).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'Set up Alibaba DashScope' })).toBeNull();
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

it('keeps exclusive focus in a newly opened preset dialog after immediate Esc switch in both directions (A1 .97)', async () => {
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
  const { default: userEvent } = await import('@testing-library/user-event');
  const user = userEvent.setup();
  render(
    <MemoryRouter>
      <ProviderList />
    </MemoryRouter>,
  );

  const typesafeBtn = await screen.findByRole('button', { name: 'Set up TypeSafe' });
  const googleBtn = screen.getByRole('button', { name: 'Set up Google AI Studio' });

  // Direction 1: Open TypeSafe -> Esc -> immediately open Google AI Studio -> wait frames -> type 4 chars.
  await user.click(typesafeBtn);
  expect(await screen.findByRole('dialog')).toBeTruthy();
  await user.keyboard('{Escape}');
  await user.click(googleBtn);
  await new Promise(resolve => window.setTimeout(resolve, 60));
  const googleInput = (await screen.findByLabelText('API key')) as HTMLInputElement;
  expect(document.activeElement).toBe(googleInput);
  await user.keyboard('abcd');
  expect(googleInput.value).toBe('abcd');

  // Closing Google must return focus to Google's trigger, never TypeSafe.
  await user.keyboard('{Escape}');
  await new Promise(resolve => window.setTimeout(resolve, 60));
  expect(document.activeElement).toBe(googleBtn);

  // Direction 2 (reverse): Open Google -> Esc -> immediately open TypeSafe -> wait frames -> type 4 chars.
  await user.click(googleBtn);
  expect(await screen.findByRole('dialog')).toBeTruthy();
  await user.keyboard('{Escape}');
  await user.click(typesafeBtn);
  await new Promise(resolve => window.setTimeout(resolve, 60));
  const typesafeInput = (await screen.findByLabelText('API key')) as HTMLInputElement;
  expect(document.activeElement).toBe(typesafeInput);
  await user.keyboard('wxyz');
  expect(typesafeInput.value).toBe('wxyz');
  await user.keyboard('{Escape}');
  await new Promise(resolve => window.setTimeout(resolve, 60));
  expect(document.activeElement).toBe(typesafeBtn);
});
