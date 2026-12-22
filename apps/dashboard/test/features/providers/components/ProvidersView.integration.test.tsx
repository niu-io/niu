import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';
import { render as renderView, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { AdminSession } from '../../../../app/shell/dashboard-context';
import ModelMappingForm from '../../../../app/features/providers/components/ModelMappingForm';
import ProvidersView from '../../../../app/features/providers/components/ProvidersView';
import type { ProviderConnection } from '../../../../app/features/providers/api';

vi.mock('../../../../app/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({ currency: 'USD', failed: false, reload: () => {} }),
}));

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
  name: 'OpenRouter primary',
  adapter: 'openrouter',
  api_base: 'https://openrouter.ai/api/v1',
  enabled: true,
  revision: 1,
  has_credential: true,
};

function jsonResponse(value: unknown, status = 200) {
  return new Response(JSON.stringify(value), { status, headers: { 'content-type': 'application/json' } });
}

function stubVendorApi({ existing = [] }: { existing?: ProviderConnection[] } = {}) {
  const vendors = [...existing];
  const calls: Array<{ path: string; method: string; body?: Record<string, unknown>; signal?: AbortSignal }> = [];
  const fetchMock = vi.fn<typeof fetch>(async (input, init) => {
    const path = String(input);
    const method = init?.method ?? 'GET';
    const body = typeof init?.body === 'string' ? JSON.parse(init.body) as Record<string, unknown> : undefined;
    calls.push({ path, method, body, signal: init?.signal ?? undefined });

    if (path === '/api/v1/admin/providers' && method === 'GET') {
      return jsonResponse({ data: [{ id: 'supplier-one', name: 'Existing business' }] });
    }
    if ((path === '/api/v1/admin/providers/connections' || path.startsWith('/api/v1/admin/providers/connections?supplier=')) && method === 'GET') {
      return jsonResponse({ data: vendors });
    }
    if (path === '/api/v1/admin/providers/connections/onboard' && method === 'POST') {
      const created: ProviderConnection = {
        ...openRouter,
        id: 'vendor-' + (vendors.length + 1),
        name: String(body?.key_alias ?? body?.name ?? 'New key'),
        provider: { id: String(body?.provider_id ?? 'supplier-one'), name: 'Existing business' },
        supplier: { id: String(body?.provider_id ?? 'supplier-one'), name: 'Existing business' },
        adapter: (body?.adapter as ProviderConnection['adapter']) ?? 'openai',
        api_base: String(body?.api_base ?? 'https://api.openai.com/v1'),
        revision: 1,
        enabled: true,
        has_credential: Boolean(body?.api_key),
      };
      vendors.push(created);
      return jsonResponse({
        data: {
          deduplicated: false,
          vendor: created,
          provider_id: created.provider?.id ?? 'supplier-one',
          provider_slug: 'existing-business',
          provider_name: 'Existing business',
          identity: null,
          job: null,
        },
      }, 201);
    }
    if (path.endsWith('/onboarding') && method === 'GET') {
      return jsonResponse({ data: { latest_job: null, recent_jobs: [], identity: null, models: [] } });
    }
    if (path.endsWith('/pause') && method === 'POST') {
      const vendorId = path.slice('/api/v1/admin/providers/connections/'.length).split('/')[0];
      const index = vendors.findIndex(vendor => vendor.id === vendorId);
      if (index < 0) return jsonResponse({ error: { message: 'Vendor not found' } }, 404);
      const previous = vendors[index];
      const updated: ProviderConnection = { ...previous, enabled: false, revision: previous.revision + 1 };
      vendors[index] = updated;
      return jsonResponse({ data: updated });
    }
    if (path.endsWith('/resume') && method === 'POST') {
      const vendorId = path.slice('/api/v1/admin/providers/connections/'.length).split('/')[0];
      const index = vendors.findIndex(vendor => vendor.id === vendorId);
      if (index < 0) return jsonResponse({ error: { message: 'Vendor not found' } }, 404);
      const previous = vendors[index];
      const updated: ProviderConnection = { ...previous, enabled: true, revision: previous.revision + 1 };
      vendors[index] = updated;
      return jsonResponse({ data: updated });
    }
    if (path.endsWith('/impact') && method === 'GET') {
      const vendorId = path.slice('/api/v1/admin/providers/connections/'.length).split('/')[0];
      const previous = vendors.find(vendor => vendor.id === vendorId);
      const norm = (url: string) => url.trim().toLowerCase().replace(/\/+$/, '');
      const remaining = previous
        ? vendors.filter(
            v =>
              v.id !== previous.id &&
              v.enabled &&
              v.has_credential &&
              v.adapter === previous.adapter &&
              norm(v.api_base) === norm(previous.api_base),
          ).length
        : 0;
      return jsonResponse({
        data: {
          vendor_id: vendorId,
          vendor_name: previous?.name ?? 'Vendor',
          vendor_revision: previous?.revision ?? 1,
          enabled: previous?.enabled ?? true,
          identity: previous?.identity ?? null,
          affected_models: [{ alias: 'openrouter/gpt-4o', upstream_model: 'openai/gpt-4o', remaining_healthy_sources: remaining, active_offers: 1, loses_all_coverage: remaining === 0 }],
          affected_model_count: 1,
          models_losing_all_coverage: remaining === 0 ? 1 : 0,
        },
      });
    }
    if (path.endsWith('/rotate') && method === 'POST') {
      const vendorId = path.slice('/api/v1/admin/providers/connections/'.length).split('/')[0];
      const index = vendors.findIndex(vendor => vendor.id === vendorId);
      if (index < 0) return jsonResponse({ error: { message: 'Vendor not found' } }, 404);
      const previous = vendors[index];
      const updated: ProviderConnection = { ...previous, revision: previous.revision + 1 };
      vendors[index] = updated;
      return jsonResponse({
        data: {
          id: 'rot-job-1',
          vendor_id: vendorId,
          provider_id: null,
          job_kind: 'rotate_candidate',
          expected_vendor_revision: previous.revision,
          candidate_revision: previous.revision + 1,
          candidate_last4: '9999',
          candidate_account_scope_key: null,
          status: 'succeeded',
          phase: 'done',
          claim_generation: 1,
          probe_budget_authorized: true,
          probe_budget_cap_nanos: 10_000_000,
          probe_spent_nanos: 2_000,
          probe_payer: 'platform',
          auto_publish_standard_price: true,
          auto_publish_retail_margin_bps: 0,
          discovered_count: 1,
          priced_count: 1,
          verified_count: 1,
          ready_count: 1,
          missing_pricing_count: 0,
          error_code: null,
          error_category: null,
          error_message: null,
          coverage_diff: {},
          attempt_count: 1,
          next_retry_at: null,
          created_at: '2026-12-15T10:00:00Z',
          updated_at: '2026-12-15T10:00:01Z',
          completed_at: '2026-12-15T10:00:01Z',
        },
      }, 202);
    }
    if (path.startsWith('/api/v1/admin/providers/connections/') && method === 'PATCH') {
      const vendorId = path.slice('/api/v1/admin/providers/connections/'.length).split('/')[0];
      const index = vendors.findIndex(vendor => vendor.id === vendorId);
      if (index < 0) return jsonResponse({ error: { message: 'Vendor not found' } }, 404);
      const updated: ProviderConnection = { ...vendors[index], name: String(body?.key_alias ?? vendors[index].name) };
      vendors[index] = updated;
      return jsonResponse({ data: { vendor_id: vendorId, key_alias: updated.name } });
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
        has_credential: previous.has_credential || Boolean(body?.api_key),
      };
      vendors[index] = updated;
      return jsonResponse({ data: updated });
    }
    if (path === '/api/v1/admin/providers/presets') return jsonResponse({ data: [] });
    return jsonResponse({ error: { message: `Not found: ${method} ${path}` } }, 404);
  });
  vi.stubGlobal('fetch', fetchMock);
  return { calls, fetchMock };
}

describe('provider API key administration workflow', () => {
  it('searches the Provider catalog and fills a mapping through the standard choice menu', async () => {
    const user = userEvent.setup();
    render(<ModelMappingForm model={null} catalog={[
      { id: 'provider/first', name: 'First model', context_length: null },
      { id: 'provider/second', name: 'Second model', context_length: null },
    ]} catalogLoading={false} catalogError="" disabled={false} onCancel={() => {}} onSave={async () => {}} />);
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
    render(<ModelMappingForm model={null} catalog={[{ id: 'provider/first', name: 'First model', context_length: 128000,
      catalog: { name: 'First model', description: 'First model description', context_length: 128000, input_price: '0.000001' } }]}
      catalogLoading={false} catalogError="" disabled={false} onCancel={() => {}} onSave={saved} />);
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

  it('keeps the keys surface focused on credentials and opens rate limit & cooldown in a dedicated dialog without inline details', async () => {
    const api = stubVendorApi({ existing: [openRouter] });
    const origImpl = api.fetchMock.getMockImplementation()!;
    api.fetchMock.mockImplementation(async (input, init) => {
      const path = String(input);
      if (path.endsWith('/request-rate-limit')) return jsonResponse({ data: { requests_per_minute: null, revision: '0' } });
      if (path.endsWith('/cooldown')) return jsonResponse({ data: { policy_revision: 'openrouter-auth-cooldown-v1', failure_threshold: 3, window_seconds: 60, cooldown_seconds: 60, active: false, qualifying_failures: 0, cooldown_until: null } });
      if (path.endsWith('/health')) return jsonResponse({ data: [] });
      return origImpl(input, init);
    });
    const user = userEvent.setup();
    const { container } = renderView(<MemoryRouter initialEntries={['/providers?supplier=openrouter-primary']}><ProvidersView token="installation-token" session={installationSession} refreshWorkspace={async () => {}} providerSlug="openrouter-primary" /></MemoryRouter>);
    await screen.findByRole('heading', { name: openRouter.name });
    expect(screen.getByRole('heading', { name: 'API keys' })).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Models' }).getAttribute('href')).toBe('/admin/providers/openrouter-primary');
    expect(container.querySelector('details')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Import models' })).toBeNull();
    expect(api.calls.some(call => call.path.endsWith('/models') || call.path.endsWith('/check') || call.path.endsWith('/catalog'))).toBe(false);

    await user.click(screen.getByRole('button', { name: `Actions for ${openRouter.name}` }));
    await user.click(screen.getByRole('menuitem', { name: 'Limits & health' }));
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('Unlimited')).toBeTruthy();
    expect(await within(dialog).findByText('No active cooldown')).toBeTruthy();
    expect(await within(dialog).findByText('Model health')).toBeTruthy();
    await user.click(within(dialog).getByRole('button', { name: 'Edit limit' }));
    expect(screen.getAllByRole('dialog')).toHaveLength(1);
    expect(within(dialog).getByLabelText('Limit')).toBeTruthy();
  });

  it('resumes a paused key through confirmation and prompts for a new key when credential was erased', async () => {
    const disabledWithKey = { ...openRouter, id: 'vendor-disabled', name: 'BabelArk key', adapter: 'openai' as const, api_base: 'https://api.babelark.ai/v1', enabled: false, has_credential: true };
    const erasedKey = { ...openRouter, id: 'vendor-erased', name: 'Disconnected key', adapter: 'openai' as const, api_base: 'https://api.babelark.ai/v1', enabled: false, has_credential: false };
    const api = stubVendorApi({ existing: [disabledWithKey, erasedKey] });
    const user = userEvent.setup();
    renderView(<MemoryRouter initialEntries={['/providers?supplier=babelark']}><ProvidersView token="installation-token" session={installationSession} refreshWorkspace={async () => {}} providerSlug="babelark" /></MemoryRouter>);

    await screen.findByRole('heading', { name: 'BabelArk key' });
    await user.click(screen.getByRole('button', { name: 'Resume' }));
    const resumeDialog = await screen.findByRole('dialog');
    await user.click(within(resumeDialog).getByRole('button', { name: 'Re-verify & resume' }));
    await waitFor(() => {
      const enableCall = api.calls.find(c => c.path === '/api/v1/admin/providers/connections/vendor-disabled/resume' && c.method === 'POST');
      expect(enableCall?.body).toMatchObject({ expected_revision: 1 });
      expect(enableCall?.body?.idempotency_key).toBeTruthy();
    });

    await user.click(screen.getByRole('button', { name: 'Enter API key' }));
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByLabelText('Provider API key'), 'fresh-secret-key');
    await user.click(within(dialog).getByRole('button', { name: 'Save & enable' }));
    await waitFor(() => {
      const reconnectCall = api.calls.find(c => c.path === '/api/v1/admin/providers/connections/vendor-erased' && c.method === 'PUT');
      expect(reconnectCall?.body).toMatchObject({ enabled: true, api_key: 'fresh-secret-key', expected_revision: 1 });
    });
  });

  it('denies scoped owners before requesting any installation vendor data', async () => {
    const fetchMock = vi.fn<typeof fetch>();
    vi.stubGlobal('fetch', fetchMock);
    render(<ProvidersView token="scoped-token" session={scopedOwnerSession} refreshWorkspace={async () => {}} />);

    expect(screen.getByRole('heading', { name: 'Platform administrator access required' })).toBeTruthy();
    expect(screen.getByText(/does not have permission to manage Providers/)).toBeTruthy();
    await waitFor(() => expect(fetchMock).not.toHaveBeenCalled());
  });

  it('separates Replace key, Rename, and Pause confirmation via the row menu', async () => {
    const api = stubVendorApi({ existing: [openRouter] });
    const user = userEvent.setup();
    const refreshWorkspace = vi.fn(async () => {});
    render(<ProvidersView token="installation-token" session={installationSession} refreshWorkspace={refreshWorkspace} />);

    await screen.findByRole('heading', { name: openRouter.name });
    await user.click(screen.getByRole('button', { name: `Actions for ${openRouter.name}` }));
    await user.click(screen.getByRole('menuitem', { name: 'Replace key' }));
    const rotateDialog = await screen.findByRole('dialog', { name: 'Replace API key' });
    expect(within(rotateDialog).queryByLabelText('API format')).toBeNull();
    expect(within(rotateDialog).queryByLabelText('API base URL')).toBeNull();
    await user.type(within(rotateDialog).getByLabelText('New provider API key'), 'vendor-secret-rotation');
    await user.click(rotateDialog.querySelector('button[type="submit"]')!);

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const rotateCall = api.calls.find(call => call.path === '/api/v1/admin/providers/connections/vendor-openrouter/rotate' && call.method === 'POST');
    expect(rotateCall?.body).toMatchObject({
      api_key: 'vendor-secret-rotation',
      expected_revision: 1,
      probe_budget_authorized: true,
    });
    expect(rotateCall?.body?.idempotency_key).toBeTruthy();

    await user.click(screen.getByRole('button', { name: `Actions for ${openRouter.name}` }));
    await user.click(screen.getByRole('menuitem', { name: 'Pause' }));
    const disableDialog = await screen.findByRole('dialog', { name: 'Disable this API key?' });
    expect(await within(disableDialog).findByText('openrouter/gpt-4o')).toBeTruthy();
    await user.click(within(disableDialog).getByRole('button', { name: 'Pause' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const pauseCall = api.calls.find(call => call.path === '/api/v1/admin/providers/connections/vendor-openrouter/pause' && call.method === 'POST');
    expect(pauseCall?.body).toMatchObject({ expected_revision: 2 });
    expect(localStorage.length).toBe(0);
  }, 20_000);

  it('lists all API keys directly under one Provider with individual status and actions', async () => {
    const first = { ...openRouter, name: 'General key', supplier: { id: 'business-one', name: 'Shared business' } };
    const second = { ...first, id: 'restricted-key', name: 'Restricted key', enabled: false };
    stubVendorApi({ existing: [first, second] });
    render(<ProvidersView token="installation-token" session={installationSession} refreshWorkspace={async () => {}} />);
    expect(await screen.findByRole('heading', { name: 'General key' })).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Restricted key' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Resume' })).toBeTruthy();
    expect(screen.queryByText('business-one')).toBeNull();
  });

  it('keeps a rejected key replacement visible for correction and retry', async () => {
    const api = stubVendorApi({ existing: [openRouter] });
    api.fetchMock.mockImplementation(async (input, init) => {
      const path = String(input);
      const method = init?.method ?? 'GET';
      if (path === `/api/v1/admin/providers/connections/${openRouter.id}/rotate` && method === 'POST') {
        return jsonResponse({ error: { message: 'Vendor revision conflict' } }, 409);
      }
      if (path === '/api/v1/admin/providers/connections') return jsonResponse({ data: [openRouter] });
      if (path.endsWith('/onboarding')) return jsonResponse({ data: { latest_job: null, recent_jobs: [], identity: null, models: [] } });
      return jsonResponse({ error: { message: 'Not found' } }, 404);
    });
    const user = userEvent.setup();
    render(<ProvidersView token="installation-token" session={installationSession} refreshWorkspace={async () => {}} />);

    await user.click(await screen.findByRole('button', { name: `Actions for ${openRouter.name}` }));
    await user.click(screen.getByRole('menuitem', { name: 'Replace key' }));
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByLabelText('New provider API key'), 'retry-this-credential');
    await user.click(dialog.querySelector('button[type="submit"]')!);

    expect(await screen.findByText(/This record changed in another session/)).toBeTruthy();
    expect((within(dialog).getByLabelText('New provider API key') as HTMLInputElement).value).toBe('retry-this-credential');
  });

  it('clears an unsaved credential draft when the session changes away from installation access', async () => {
    stubVendorApi({ existing: [openRouter] });
    const user = userEvent.setup();
    const view = render(<ProvidersView token="installation-token" session={installationSession} refreshWorkspace={async () => {}} />);

    await user.click(await screen.findByRole('button', { name: `Actions for ${openRouter.name}` }));
    await user.click(screen.getByRole('menuitem', { name: 'Replace key' }));
    const credential = await within(screen.getByRole('dialog')).findByLabelText('New provider API key');
    await user.type(credential, 'temporary-draft-only');
    view.rerender(<ProvidersView token="installation-token" session={scopedOwnerSession} refreshWorkspace={async () => {}} />);
    expect(screen.getByRole('heading', { name: 'Platform administrator access required' })).toBeTruthy();

    view.rerender(<ProvidersView token="installation-token" session={installationSession} refreshWorkspace={async () => {}} />);
    await user.click(await screen.findByRole('button', { name: `Actions for ${openRouter.name}` }));
    await user.click(screen.getByRole('menuitem', { name: 'Replace key' }));
    const resetInput = await within(screen.getByRole('dialog')).findByLabelText('New provider API key') as HTMLInputElement;
    expect(resetInput.value).toBe('');
  });

  it('reads explicitly linked configurations when returning from Provider pricing', async () => {
    const calls: string[] = [];
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input); calls.push(path);
      if (path === '/api/v1/admin/providers/connections?supplier=business-fixture') return jsonResponse({ data: [openRouter] });
      if (path.endsWith('/onboarding')) return jsonResponse({ data: { latest_job: null, recent_jobs: [], identity: null, models: [] } });
      if (path.startsWith('/api/v1/admin/providers/connections/') && path.endsWith('/request-rate-limit')) return jsonResponse({ data: { requests_per_minute: null, revision: '0' } });
      if (path.startsWith('/api/v1/admin/providers/connections/') && path.endsWith('/cooldown')) return jsonResponse({ data: { policy_revision: 'openrouter-auth-cooldown-v1', failure_threshold: 3, window_seconds: 60, cooldown_seconds: 60, active: false, qualifying_failures: 0, cooldown_until: null } });
      return jsonResponse({ error: { message: 'Unexpected unscoped read' } }, 400);
    }));
    renderView(<MemoryRouter initialEntries={['/providers?supplier=business-fixture']}><ProvidersView token="test-token" session={installationSession} refreshWorkspace={vi.fn()} /></MemoryRouter>);
    await screen.findByRole('heading', { name: openRouter.name });
    expect(calls).toContain('/api/v1/admin/providers/connections?supplier=business-fixture');
    expect(calls).not.toContain('/api/v1/admin/providers/connections');
    expect(screen.getByRole('heading', { name: 'API keys' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Add provider' })).toBeNull();
  });

  it('scopes ModelMappingForm protocol capabilities by adapter and enforces dependencies', async () => {
    const user = userEvent.setup();
    const onSave = vi.fn(async () => {});
    const { rerender } = render(
      <ModelMappingForm
        adapter="gemini"
        model={null}
        catalog={[]}
        catalogLoading={false}
        catalogError=""
        disabled={false}
        onCancel={vi.fn()}
        onSave={onSave}
      />,
    );
    expect(screen.getByText('Gemini API')).toBeTruthy();
    expect(screen.getByText('Gemini streaming')).toBeTruthy();
    expect(screen.queryByText('Messages API')).toBeNull();
    expect(screen.queryByText('Responses API')).toBeNull();
    expect(screen.queryByText('Embeddings')).toBeNull();

    await user.click(screen.getByLabelText('Route ID'));
    await user.type(screen.getByLabelText('Route ID'), 'google/gemini-2.5-flash');
    await user.click(screen.getByLabelText('Upstream model'));
    await user.type(screen.getByRole('textbox', { name: 'Search provider models' }), 'gemini-2.5-flash');
    await user.click(screen.getByRole('menuitem', { name: /Use model ID “/i }));

    const geminiStreaming = screen.getByRole('checkbox', { name: /Gemini streaming/i });
    expect((geminiStreaming as HTMLButtonElement).disabled).toBe(true);

    await user.click(screen.getByRole('checkbox', { name: /Gemini API/i }));
    expect((screen.getByRole('checkbox', { name: /Gemini streaming/i }) as HTMLButtonElement).disabled).toBe(false);
    await user.click(screen.getByRole('checkbox', { name: /Gemini streaming/i }));
    await user.click(screen.getByRole('checkbox', { name: /Function tools/i }));
    await user.click(screen.getByRole('checkbox', { name: /Streaming tools/i }));
    expect(screen.getByRole('checkbox', { name: /Streaming tools/i }).getAttribute('data-state')).toBe('checked');

    await user.click(screen.getByRole('checkbox', { name: /Gemini API/i }));
    expect(screen.getByRole('checkbox', { name: /Gemini streaming/i }).getAttribute('data-state')).toBe('unchecked');
    expect(screen.getByRole('checkbox', { name: /Function tools/i }).getAttribute('data-state')).toBe('unchecked');
    expect(screen.getByRole('checkbox', { name: /Streaming tools/i }).getAttribute('data-state')).toBe('unchecked');

    await user.click(screen.getByRole('checkbox', { name: /Gemini API/i }));
    await user.click(screen.getByRole('checkbox', { name: /Gemini streaming/i }));
    await user.click(screen.getByRole('checkbox', { name: /Function tools/i }));
    await user.click(screen.getByRole('checkbox', { name: /Streaming tools/i }));
    await user.click(screen.getByRole('button', { name: 'Add model', exact: true }));
    expect(onSave).toHaveBeenCalledTimes(1);
    expect((onSave.mock.calls[0][0] as { capabilities: Record<string, unknown> }).capabilities).toMatchObject({
      supports_generate_content: true,
      supports_generate_content_streaming: true,
      supports_tool_calls: true,
      supports_streaming_tool_calls: true,
    });

    rerender(
      <ModelMappingForm
        adapter="anthropic"
        model={null}
        catalog={[]}
        catalogLoading={false}
        catalogError=""
        disabled={false}
        onCancel={vi.fn()}
        onSave={onSave}
      />,
    );
    expect(screen.getByText('Messages API')).toBeTruthy();
    expect(screen.getByText('Messages streaming tools')).toBeTruthy();
    expect(screen.queryByText('Gemini API')).toBeNull();
  });

  it('shows pool-aware pause warnings for sibling keys sharing an endpoint versus an isolated endpoint', async () => {
    const providerRef = { id: 'prov-pool', name: 'DeepSeek Pool' };
    const key1 = { ...openRouter, id: 'key-1', name: 'DeepSeek Primary', adapter: 'openai' as const, api_base: 'https://api.deepseek.com/v1', supplier: providerRef };
    const key2 = { ...openRouter, id: 'key-2', name: 'DeepSeek Backup', adapter: 'openai' as const, api_base: 'https://api.deepseek.com/v1/', supplier: providerRef };
    const keyOtherEndpoint = { ...openRouter, id: 'key-3', name: 'DeepSeek Beta Endpoint', adapter: 'openai' as const, api_base: 'https://beta.deepseek.com/v1', supplier: providerRef };
    stubVendorApi({ existing: [key1, key2, keyOtherEndpoint] });
    const user = userEvent.setup();
    renderView(
      <MemoryRouter initialEntries={['/admin/providers/prov-pool/keys?supplier=prov-pool']}>
        <ProvidersView token="installation-token" session={installationSession} refreshWorkspace={async () => {}} />
      </MemoryRouter>,
    );

    await screen.findByRole('heading', { name: 'DeepSeek Primary' });
    await user.click(screen.getByRole('button', { name: 'Actions for DeepSeek Primary' }));
    await user.click(screen.getByRole('menuitem', { name: 'Pause' }));
    expect(await screen.findByText(/1 affected model\(s\) have backup keys/)).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Cancel' }));

    await user.click(screen.getByRole('button', { name: 'Actions for DeepSeek Beta Endpoint' }));
    await user.click(screen.getByRole('menuitem', { name: 'Pause' }));
    expect(await screen.findByText(/1 model\(s\) will have no backup/)).toBeTruthy();
  });

  it('scopes API key forms strictly to the owning Provider with standalone Rename and Edit endpoint dialogs', async () => {
    const qiniuUuid = '9cc6b65a-0b19-4f18-8828-89d6038973f0';
    const qiniuKey: ProviderConnection = {
      id: 'qiniu-key-1',
      name: 'Qiniu Primary',
      adapter: 'openai',
      api_base: 'https://api.qnaigc.com/v1',
      enabled: true,
      revision: 1,
      has_credential: true,
      provider: { id: qiniuUuid, name: 'Qiniu' },
      supplier: { id: qiniuUuid, name: 'Qiniu' },
    };
    const api = stubVendorApi({ existing: [qiniuKey] });
    const user = userEvent.setup();
    renderView(
      <MemoryRouter initialEntries={['/admin/providers/qiniu']}>
        <ProvidersView
          embedded
          token="installation-token-qiniu"
          session={installationSession}
          refreshWorkspace={async () => {}}
          providerId={qiniuUuid}
          providerSlug="qiniu"
        />
      </MemoryRouter>,
    );

    await screen.findByRole('heading', { name: 'Qiniu Primary' });
    const keyList = screen.getByRole('list', { name: 'Provider API keys' });
    expect(keyList.querySelectorAll('img')).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: 'Actions for Qiniu Primary' }));
    await user.click(screen.getByRole('menuitem', { name: 'Rename' }));
    const renameDialog = await screen.findByRole('dialog', { name: 'Rename API key' });
    const nameInput = within(renameDialog).getByLabelText('Display name');
    await user.clear(nameInput);
    await user.type(nameInput, 'Qiniu Renamed');
    await user.click(within(renameDialog).getByRole('button', { name: 'Save name' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.calls.find(c => c.path.endsWith('/qiniu-key-1') && c.method === 'PATCH')?.body).toEqual({ key_alias: 'Qiniu Renamed' });

    await user.click(screen.getByRole('button', { name: 'Actions for Qiniu Renamed' }));
    await user.click(screen.getByRole('menuitem', { name: 'Edit endpoint' }));
    const endpointDialog = await screen.findByRole('dialog', { name: 'Edit endpoint' });
    await user.clear(within(endpointDialog).getByLabelText('API base URL'));
    await user.type(within(endpointDialog).getByLabelText('API base URL'), 'https://api.qnaigc.com/v2');
    await user.click(within(endpointDialog).getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.calls.find(c => c.path.endsWith('/qiniu-key-1') && c.method === 'PUT')?.body).toMatchObject({
      api_base: 'https://api.qnaigc.com/v2',
      enabled: true,
      expected_revision: 1,
    });
  });

  it('prefills backend preset endpoint for a 0-key built-in Provider and leaves custom 0-key Provider api_base blank', async () => {
    const deepseekUuid = '11111111-2222-3333-4444-555555555555';
    const customUuid = 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee';
    vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
      const path = String(input);
      if (path.startsWith('/api/v1/admin/providers/connections')) return jsonResponse({ data: [] });
      if (path === '/api/v1/admin/providers/presets') {
        return jsonResponse({
          data: [{ id: 'deepseek', name: 'DeepSeek', protocol: 'openai', api_base: 'https://api.deepseek.com', website: 'https://platform.deepseek.com/api_keys' }],
        });
      }
      return jsonResponse({ data: [] });
    }));
    const user = userEvent.setup();

    const view = renderView(
      <MemoryRouter initialEntries={['/admin/providers/deepseek']}>
        <ProvidersView
          embedded
          token="preset-token"
          session={installationSession}
          refreshWorkspace={async () => {}}
          providerId={deepseekUuid}
          providerSlug="deepseek"
        />
      </MemoryRouter>,
    );
    await user.click(await screen.findByRole('button', { name: 'Configure API key' }));
    const deepseekDialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(deepseekDialog.textContent).toContain('https://api.deepseek.com');
    });
    view.unmount();

    renderView(
      <MemoryRouter initialEntries={['/admin/providers/custom-gateway']}>
        <ProvidersView
          embedded
          token="custom-token"
          session={installationSession}
          refreshWorkspace={async () => {}}
          providerId={customUuid}
          providerSlug="custom-gateway"
        />
      </MemoryRouter>,
    );
    await user.click(await screen.findByRole('button', { name: 'Configure API key' }));
    const customDialog = await screen.findByRole('dialog');
    expect((within(customDialog).getByLabelText('API base URL') as HTMLInputElement).value).toBe('');
  });
});
