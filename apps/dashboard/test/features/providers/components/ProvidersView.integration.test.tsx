import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { render as renderView, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { AdminSession } from '../../../../app/shell/dashboard-context';
import { clearSessionCache } from '../../../../app/lib/query-cache';
import ModelMappingForm from '../../../../app/features/providers/components/ModelMappingForm';
import ProvidersView from '../../../../app/features/providers/components/ProvidersView';
import type { ProviderConnection } from '../../../../app/features/providers/api';

const render = (ui: Parameters<typeof renderView>[0]) => renderView(ui, { wrapper: MemoryRouter });

const installationSession: AdminSession = {
  kind: 'installation',
  operator: null,
  permissions: { read: true, write: true, manage_operators: true },
};

const scopedOwnerSession: AdminSession = {
  kind: 'operator',
  operator: { id: 'operator-1', role: 'owner', organization_id: 'org-1', project_id: null },
  permissions: { read: true, write: true, manage_operators: true },
};

const openRouter: ProviderConnection = {
  id: 'vendor-openrouter',
  name: 'OpenRouter',
  adapter: 'openrouter',
  api_base: 'https://openrouter.ai/api/v1',
  enabled: true,
  revision: 1,
  has_credential: true,
  key_ordinal: 1,
  credential_hint: '•••• 4A2F',
  verification_status: 'verified',
  integration_type: 'openrouter',
};

const customConn: ProviderConnection = {
  id: 'vendor-custom-1',
  name: 'Custom gateway primary',
  adapter: 'openai',
  api_base: 'https://relay.example.com/v1',
  enabled: true,
  revision: 1,
  has_credential: true,
  key_ordinal: 1,
  credential_hint: '•••• 8899',
  verification_status: 'verified',
  integration_type: 'custom',
};

const presetsPayload = [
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
    price_support: 'model_catalog',
    price_source: 'https://openrouter.ai/api/v1/models',
    adapter_version: '2026-11-06.1',
    capabilities: [],
    price_currency: 'USD',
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
    known_model_names: [],
    price_support: 'official_catalog_unqualified',
    price_source: 'https://ai.google.dev/gemini-api/docs/pricing',
    adapter_version: '2026-11-06.1',
    capabilities: [],
    price_currency: null,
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
    price_support: 'official_markdown',
    price_source: 'https://api-docs.deepseek.com/quick_start/pricing.md',
    adapter_version: '2026-11-06.1',
    capabilities: [],
    price_currency: 'USD',
  },
];

function jsonResponse(value: unknown, status = 200) {
  return new Response(JSON.stringify(value), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

function stubVendorApi({ existing = [] }: { existing?: ProviderConnection[] } = {}) {
  const vendors = [...existing];
  const calls: Array<{ path: string; method: string; body?: Record<string, unknown>; signal?: AbortSignal }> = [];
  const fetchMock = vi.fn<typeof fetch>(async (input, init) => {
    const path = String(input);
    const method = init?.method ?? 'GET';
    const body =
      typeof init?.body === 'string' && init.body
        ? (JSON.parse(init.body) as Record<string, unknown>)
        : undefined;
    calls.push({ path, method, body, signal: init?.signal ?? undefined });

    if (path === '/api/v1/admin/providers/presets' && method === 'GET') {
      return jsonResponse({ data: presetsPayload });
    }
    if (path === '/api/v1/admin/providers' && method === 'GET') {
      return jsonResponse({ data: [{ id: 'supplier-one', name: 'Existing business' }] });
    }
    if (
      (path === '/api/v1/admin/providers/connections' ||
        path.startsWith('/api/v1/admin/providers/connections?supplier=')) &&
      method === 'GET'
    ) {
      return jsonResponse({ data: vendors });
    }
    if (path.startsWith('/api/v1/admin/providers/presets/') && path.endsWith('/keys') && method === 'POST') {
      const created: ProviderConnection = {
        ...openRouter,
        id: 'vendor-' + (vendors.length + 1),
        key_ordinal: vendors.length + 1,
        credential_hint: '•••• 9999',
        revision: 1,
      };
      vendors.push(created);
      return jsonResponse({ outcome: 'created', data: created }, 201);
    }
    if (path === '/api/v1/admin/providers/connections' && method === 'POST') {
      const created: ProviderConnection = {
        ...customConn,
        id: 'vendor-' + (vendors.length + 1),
        name: String(body?.name ?? 'Custom key'),
        adapter: (body?.adapter as ProviderConnection['adapter']) ?? 'openai',
        api_base: String(body?.api_base ?? 'https://relay.example.com/v1'),
        revision: 1,
        enabled: true,
        has_credential: Boolean(body?.api_key),
        key_ordinal: vendors.length + 1,
        credential_hint: '•••• 1234',
      };
      vendors.push(created);
      return jsonResponse({ data: created }, 201);
    }
    if (path.endsWith('/replace') && method === 'POST') {
      const vendorId = path.split('/connections/')[1]?.split('/')[0];
      const index = vendors.findIndex(v => v.id === vendorId);
      if (index < 0) return jsonResponse({ error: { message: 'Not found' } }, 404);
      vendors[index] = {
        ...vendors[index],
        credential_hint: '•••• 5678',
        revision: vendors[index].revision + 1,
      };
      return jsonResponse({ outcome: 'replaced', data: vendors[index] });
    }
    if (path.endsWith('/impact') && method === 'GET') {
      const vendorId = path.split('/connections/')[1]?.split('/')[0];
      const target = vendors.find(v => v.id === vendorId);
      return jsonResponse({
        data: {
          vendor_id: vendorId,
          revision: target?.revision ?? 1,
          key_ordinal: target?.key_ordinal ?? 1,
          credential_hint: target?.credential_hint ?? '•••• 4A2F',
          enabled: target?.enabled ?? true,
          remaining_active_keys: vendors.filter(v => v.id !== vendorId && v.enabled).length,
          taken_over_models: [],
          interrupted_models: [{ model_id: 'openai/gpt-4o', backup_count: 0 }],
          has_interruption: true,
        },
      });
    }
    if (path.endsWith('/pause') && method === 'POST') {
      const vendorId = path.split('/connections/')[1]?.split('/')[0];
      const index = vendors.findIndex(v => v.id === vendorId);
      if (index < 0) return jsonResponse({ error: { message: 'Not found' } }, 404);
      vendors[index] = { ...vendors[index], enabled: false, revision: vendors[index].revision + 1 };
      return jsonResponse({ data: vendors[index] });
    }
    if (path.endsWith('/resume') && method === 'POST') {
      const vendorId = path.split('/connections/')[1]?.split('/')[0];
      const index = vendors.findIndex(v => v.id === vendorId);
      if (index < 0) return jsonResponse({ error: { message: 'Not found' } }, 404);
      vendors[index] = { ...vendors[index], enabled: true, revision: vendors[index].revision + 1 };
      return jsonResponse({ outcome: 'resumed', data: vendors[index], recovered_models: ['openai/gpt-4o'] });
    }
    if (path.endsWith('/retire') && method === 'POST') {
      const vendorId = path.split('/connections/')[1]?.split('/')[0];
      const index = vendors.findIndex(v => v.id === vendorId);
      if (index >= 0) {
        vendors[index] = { ...vendors[index], enabled: false, has_credential: false };
      }
      return jsonResponse({ data: vendors[index] });
    }
    if (path.startsWith('/api/v1/admin/providers/connections/') && method === 'PUT') {
      const vendorId = path.slice('/api/v1/admin/providers/connections/'.length).split('/')[0];
      const index = vendors.findIndex(vendor => vendor.id === vendorId);
      if (index < 0) return jsonResponse({ error: { message: 'Vendor not found' } }, 404);
      const previous = vendors[index];
      const updated: ProviderConnection = {
        ...previous,
        name: String(body?.name ?? previous.name),
        api_base: String(body?.api_base ?? previous.api_base),
        enabled: Boolean(body?.enabled),
        revision: previous.revision + 1,
      };
      vendors[index] = updated;
      return jsonResponse({ data: updated });
    }
    if (path.endsWith('/request-rate-limit')) {
      return jsonResponse({ data: { requests_per_minute: null, revision: '0' } });
    }
    if (path.endsWith('/cooldown')) {
      return jsonResponse({
        data: {
          policy_revision: 'openrouter-auth-cooldown-v1',
          failure_threshold: 3,
          window_seconds: 60,
          cooldown_seconds: 60,
          active: false,
          qualifying_failures: 0,
          cooldown_until: null,
        },
      });
    }
    if (path.endsWith('/health')) {
      return jsonResponse({ data: [] });
    }
    return jsonResponse({ error: { message: `Not found: ${method} ${path}` } }, 404);
  });
  vi.stubGlobal('fetch', fetchMock);
  return { calls, fetchMock };
}

beforeEach(() => {
  clearSessionCache();
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('provider API key administration workflow', () => {
  it('searches the Provider catalog and fills a mapping through the standard choice menu', async () => {
    const user = userEvent.setup();
    render(
      <ModelMappingForm
        model={null}
        catalog={[
          { id: 'provider/first', name: 'First model', context_length: null },
          { id: 'provider/second', name: 'Second model', context_length: null },
        ]}
        catalogLoading={false}
        catalogError=""
        disabled={false}
        onCancel={() => {}}
        onSave={async () => {}}
      />,
    );
    await user.click(screen.getByLabelText('Upstream model'));
    await user.type(screen.getByRole('textbox', { name: 'Search provider models' }), 'Second');
    expect(screen.queryByRole('menuitemradio', { name: /First model/ })).toBeNull();
    await user.click(screen.getByRole('menuitemradio', { name: /Second model/ }));
    expect((screen.getByLabelText('Route ID') as HTMLInputElement).value).toBe('provider/second');
    expect(screen.getByLabelText('Upstream model').textContent).toContain('provider/second');
    expect(screen.queryByRole('menu')).toBeNull();
    await user.clear(screen.getByLabelText('Route ID'));
    await user.type(screen.getByLabelText('Route ID'), 'team/custom');
    await user.click(screen.getByLabelText('Upstream model'));
    await user.type(screen.getByRole('textbox', { name: 'Search provider models' }), 'First');
    await user.keyboard('{ArrowDown}{Enter}');
    expect(screen.getByLabelText('Upstream model').textContent).toContain('provider/first');
    expect((screen.getByLabelText('Route ID') as HTMLInputElement).value).toBe('team/custom');
  });

  it('clears the previous model facts when the upstream mapping changes', async () => {
    const user = userEvent.setup();
    const saved = vi.fn(async (_input: import('@/features/providers/api').ModelWrite) => {});
    render(
      <ModelMappingForm
        model={null}
        catalog={[
          {
            id: 'provider/first',
            name: 'First model',
            context_length: 128000,
            catalog: {
              name: 'First model',
              description: 'First model description',
              context_length: 128000,
              input_price: '0.000001',
            },
          },
        ]}
        catalogLoading={false}
        catalogError=""
        disabled={false}
        onCancel={() => {}}
        onSave={saved}
      />,
    );
    await user.click(screen.getByLabelText('Upstream model'));
    await user.click(screen.getByRole('menuitemradio', { name: /First model/ }));
    await user.click(screen.getByLabelText('Upstream model'));
    await user.type(screen.getByRole('textbox', { name: 'Search provider models' }), 'provider/different');
    await user.click(screen.getByRole('menuitem', { name: 'Use model ID “provider/different”' }));
    await user.click(screen.getByRole('button', { name: 'Add model', exact: true }));
    expect(saved).toHaveBeenCalledTimes(1);
    const input = saved.mock.calls[0][0];
    expect(input.upstream_model).toBe('provider/different');
    expect(input.capabilities.catalog).toBeUndefined();
  });

  it('renders built-in preset keys with ProviderKeyRow, opens Limits & health cleanly, and hides Edit endpoint', async () => {
    const api = stubVendorApi({ existing: [openRouter] });
    const user = userEvent.setup();
    renderView(
      <MemoryRouter initialEntries={['/admin/providers/openrouter']}>
        <ProvidersView
          embedded
          token="installation-token"
          session={installationSession}
          refreshWorkspace={async () => {}}
          providerId="prov-openrouter"
          providerSlug="openrouter"
          providerName="OpenRouter"
        />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Key 1 · •••• 4A2F')).toBeTruthy();
    expect(screen.queryByText('https://openrouter.ai/api/v1')).toBeNull();
    expect(api.calls.some(call => call.path.endsWith('/models') || call.path.endsWith('/catalog'))).toBe(false);

    await user.click(screen.getByRole('button', { name: 'More actions for Key 1 · •••• 4A2F' }));
    expect(screen.queryByRole('menuitem', { name: 'Edit endpoint' })).toBeNull();
    expect(screen.getByRole('menuitem', { name: 'Pause' })).toBeTruthy();
    await user.click(screen.getByRole('menuitem', { name: 'Limits & health' }));

    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('Unlimited')).toBeTruthy();
    expect(await within(dialog).findByText('No active cooldown')).toBeTruthy();
    expect(await within(dialog).findByText('Per-model upstream health')).toBeTruthy();
  });

  it('pauses via live impact confirmation and resumes via dedicated /resume endpoint', async () => {
    const api = stubVendorApi({ existing: [openRouter] });
    const user = userEvent.setup();
    renderView(
      <MemoryRouter initialEntries={['/admin/providers/openrouter']}>
        <ProvidersView
          embedded
          token="installation-token"
          session={installationSession}
          refreshWorkspace={async () => {}}
          providerId="prov-openrouter"
          providerSlug="openrouter"
          providerName="OpenRouter"
        />
      </MemoryRouter>,
    );

    await screen.findByText('Key 1 · •••• 4A2F');
    await user.click(screen.getByRole('button', { name: 'More actions for Key 1 · •••• 4A2F' }));
    await user.click(screen.getByRole('menuitem', { name: 'Pause' }));

    const pauseDialog = await screen.findByRole('dialog');
    expect(await within(pauseDialog).findByText(/openai\/gpt-4o/)).toBeTruthy();
    await user.click(within(pauseDialog).getByRole('button', { name: 'Pause' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.calls.some(c => c.path.endsWith('/pause') && c.method === 'POST')).toBe(true);

    // Resumed via dedicated /resume endpoint!
    await user.click(await screen.findByRole('button', { name: 'Resume' }));
    await waitFor(() =>
      expect(api.calls.some(c => c.path.endsWith('/resume') && c.method === 'POST')).toBe(true),
    );
  });

  it('opens key-only PresetKeyDialog for built-in presets (including google-ai-studio slug alias) when adding or replacing keys', async () => {
    const googleConn: ProviderConnection = {
      id: 'vendor-google-1',
      name: 'Google AI Studio',
      adapter: 'gemini',
      api_base: 'https://generativelanguage.googleapis.com/v1beta',
      enabled: true,
      revision: 2,
      has_credential: true,
      key_ordinal: 1,
      credential_hint: '•••• 7K2P',
      verification_status: 'verified',
      integration_type: 'google',
    };
    const api = stubVendorApi({ existing: [googleConn] });
    const user = userEvent.setup();
    renderView(
      <MemoryRouter initialEntries={['/admin/providers/google-ai-studio']}>
        <ProvidersView
          embedded
          token="installation-token"
          session={installationSession}
          refreshWorkspace={async () => {}}
          providerId="prov-google"
          providerSlug="google-ai-studio"
          providerName="Google AI Studio"
        />
      </MemoryRouter>,
    );

    await screen.findByText('Key 1 · •••• 7K2P');

    // Add key -> single-field PresetKeyDialog!
    await user.click(screen.getByRole('button', { name: 'Add key' }));
    const addDialog = await screen.findByRole('dialog');
    expect(within(addDialog).getByLabelText('API key')).toBeTruthy();
    expect(within(addDialog).queryByLabelText('API base URL')).toBeNull();
    await user.click(within(addDialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    // Replace -> key-only replacement via POST /replace!
    await user.click(screen.getByRole('button', { name: 'Replace' }));
    const replaceDialog = await screen.findByRole('dialog');
    expect(within(replaceDialog).getByRole('link', { name: 'Get key' }).getAttribute('href')).toBe(
      'https://aistudio.google.com/apikey',
    );
    await user.type(within(replaceDialog).getByLabelText('New API key'), 'AIzaSyReplaced5678');
    await user.click(within(replaceDialog).getByRole('button', { name: 'Confirm' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.calls.some(c => c.path.endsWith('/replace') && c.method === 'POST')).toBe(true);
  });

  it('keeps Edit endpoint and Disconnect available for custom non-preset providers and blocks non-admin operators', async () => {
    const api = stubVendorApi({ existing: [customConn] });
    const user = userEvent.setup();
    const view = renderView(
      <MemoryRouter initialEntries={['/admin/providers/my-relay']}>
        <ProvidersView
          embedded
          token="installation-token"
          session={installationSession}
          refreshWorkspace={async () => {}}
          providerId="prov-custom"
          providerSlug="my-relay"
          providerName="My Relay"
        />
      </MemoryRouter>,
    );

    await screen.findByText('Key 1 · •••• 8899');
    await user.click(screen.getByRole('button', { name: 'More actions for Key 1 · •••• 8899' }));
    await user.click(screen.getByRole('menuitem', { name: 'Edit endpoint' }));

    const endpointDialog = await screen.findByRole('dialog');
    const urlInput = within(endpointDialog).getByLabelText('API base URL') as HTMLInputElement;
    expect(urlInput.value).toBe('https://relay.example.com/v1');
    await user.clear(urlInput);
    await user.type(urlInput, 'https://relay-v2.example.com/v1');
    await user.click(within(endpointDialog).getByRole('button', { name: 'Save changes' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(
      api.calls.some(
        c =>
          c.method === 'PUT' &&
          c.path.endsWith('/connections/vendor-custom-1') &&
          c.body?.api_base === 'https://relay-v2.example.com/v1',
      ),
    ).toBe(true);

    // Non-admin scoped operator is denied access cleanly.
    view.rerender(
      <MemoryRouter initialEntries={['/admin/providers/my-relay']}>
        <ProvidersView
          embedded
          token="scoped-token"
          session={scopedOwnerSession}
          refreshWorkspace={async () => {}}
          providerId="prov-custom"
          providerSlug="my-relay"
          providerName="My Relay"
        />
      </MemoryRouter>,
    );
    expect(await screen.findByText('Platform administrator access required')).toBeTruthy();
  });
});
