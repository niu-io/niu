// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MemoryRouter, Route, Routes } from 'react-router';
import { markCachedStale } from '@/features/providers/api';
import ProviderConfigurationPage from '@/features/provider-business/ProviderConfigurationPage';
import { saveLocale } from '@/shell/ui-locale';

let activeDashboardContext: Record<string, unknown> = {};
vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => activeDashboardContext,
}));
vi.mock('@/features/providers/components/ProvidersView', () => ({
  default: () => <div data-testid="providers-view-stub" />,
}));
vi.mock('@/shell/ConnectGate', () => ({
  default: ({ children }: { children: (v: Record<string, unknown>) => unknown }) =>
    children({
      token: 'tok-admin',
      session: { kind: 'installation', permissions: { platform_admin: true, write: true } },
      refreshWorkspace: () => {},
    }),
}));

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function renderProviderPage(providerId: string, slug: string, name: string) {
  activeDashboardContext = {
    token: 'tok-admin',
    session: {
      kind: 'installation' as const,
      permissions: { platform_admin: true, write: true },
    },
    organization: { id: 'org-1', name: 'Demo', slug: 'demo' },
    providerDirectory: [{ id: providerId, slug, name }],
  };
  return render(
    <MemoryRouter initialEntries={[`/admin/providers/${slug}/keys`]}>
      <Routes>
        <Route
          path="/admin/providers/:providerId/keys"
          element={<ProviderConfigurationPage resolvedProviderId={providerId} />}
        />
        <Route path="/admin/models" element={<div>Models Index</div>} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('BJ1 + BM1 provider identity, connection details, rename conflict & in-place profile (.147, .148, .152)', () => {
  beforeEach(() => {
    localStorage.clear();
    saveLocale('zh-CN');
    markCachedStale('/api/v1/admin/providers');
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    markCachedStale('/api/v1/admin/providers');
  });

  it('412–413, 418–419: shows sanitized destination, verified availability, latest customer charge with durable key ordinal, and refresh-failure retry time with zero probes on open', async () => {
    const providerId = '11111111-1111-4111-8111-111111111111';
    const calls: Array<{ method: string; url: string }> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = (init?.method ?? 'GET').toUpperCase();
        calls.push({ method, url });
        if (url === '/api/v1/admin/providers' && method === 'GET') {
          return jsonResponse({
            data: [
              {
                id: providerId,
                slug: 'star-river-cloud',
                name: '星河云',
                integration_type: 'custom',
                ready_models: 1,
                configured_api_keys: 2,
                keys: [
                  {
                    id: 'k-1',
                    key_ordinal: 1,
                    name: '密钥 1',
                    api_base: 'https://user:secret@api.star-river.example/v1?token=leak#frag',
                    enabled: true,
                    has_credential: true,
                    key_hint: 'zzJQ',
                    cooling_down: false,
                    requires_recovery_evidence: false,
                  },
                ],
                discovery: {
                  status: 'ready',
                  ready_models: 1,
                  preparing_models: 0,
                  discovered_models_detail: [
                    {
                      canonical_model_id: 'qwen3-0.6b',
                      display_name: 'Qwen3-0.6B',
                      stage: 'ready',
                    },
                  ],
                  receipts: [
                    {
                      vendor_id: 'k-1',
                      enabled: true,
                      status: 'timeout',
                      last_attempt_at: '2026-12-15T07:15:00Z',
                      next_check_at: '2026-12-15T07:45:00Z',
                    },
                  ],
                },
                latest_settled_billing_event: {
                  vendor_id: 'k-1',
                  key_ordinal: 1,
                  attempt_reference: 'run-42',
                  workspace_name: 'Default',
                  occurred_at: '2026-12-15T07:17:00Z',
                  model_id: 'qwen3-0.6b',
                  prompt_tokens: 42,
                  completion_tokens: 6,
                  currency: 'USD',
                  amount_nanos: '54000',
                  waived: false,
                },
              },
            ],
          });
        }
        return jsonResponse({ data: [] });
      }),
    );

    renderProviderPage(providerId, 'star-river-cloud', '星河云');

    expect(await screen.findByRole('heading', { name: '星河云' })).toBeTruthy();
    // 418: Refresh failure notice preserves existing service and shows scheduled retry time
    expect(screen.getByText('暂时无法更新模型列表')).toBeTruthy();
    expect(screen.getByText(/原有模型可用.*自动重试/)).toBeTruthy();
    // 412: Never show Custom / New API / LiteLLM technical integration selector
    expect(screen.queryByText(/New API|LiteLLM/)).toBeNull();

    const callsBeforeOpen = calls.length;
    fireEvent.click(screen.getByRole('button', { name: '接入详情' }));

    // 413 & 419: Dialog shows sanitized destination (no userinfo/query/fragment), ready model, existing connection available, customer debit with Key 1
    expect(await screen.findByText('api.star-river.example/v1')).toBeTruthy();
    expect(screen.queryByText(/secret|token=leak|frag/)).toBeNull();
    expect(screen.getByText('Qwen3-0.6B')).toBeTruthy();
    expect(screen.getByText('原有连接可用')).toBeTruthy();
    expect(screen.getByText('最近一次客户扣款')).toBeTruthy();
    expect(screen.getByText(/密钥 1/)).toBeTruthy();
    expect(screen.getByText('$0.000054')).toBeTruthy();
    // Zero network probes or mutations triggered by opening details
    expect(calls.length).toBe(callsBeforeOpen);
  });

  it('416–417: built-in preset shows only Connection details (no Rename or Edit profile menu)', async () => {
    const providerId = '22222222-2222-4222-8222-222222222222';
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url === '/api/v1/admin/providers') {
          return jsonResponse({
            data: [
              {
                id: providerId,
                slug: 'google-ai-studio',
                name: 'Google AI Studio',
                integration_type: 'google-ai-studio',
                ready_models: 1,
                configured_api_keys: 1,
                keys: [],
              },
            ],
          });
        }
        return jsonResponse({ data: [] });
      }),
    );

    renderProviderPage(providerId, 'google-ai-studio', 'Google AI Studio');
    expect(await screen.findByRole('button', { name: '接入详情' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: '修改显示名称' })).toBeNull();
    expect(screen.queryByRole('button', { name: '更多操作' })).toBeNull();
  });

  it('423–424 (BM1): automatically resolves concurrent rename conflict without overwriting user input, repeats comparison on a 3rd write, and supports Keep current without writing', async () => {
    const providerId = '33333333-3333-4333-8333-333333333333';
    let serverProfile = {
      id: providerId,
      slug: 'star-river-cloud',
      name: '星河云',
      description: '原描述',
      website_url: 'https://star.example',
      logo_url: '',
      revision: 1,
    };
    const patches: Array<Record<string, unknown>> = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = (init?.method ?? 'GET').toUpperCase();
        if (url === '/api/v1/admin/providers' && method === 'GET') {
          return jsonResponse({
            data: [
              {
                id: providerId,
                slug: serverProfile.slug,
                name: serverProfile.name,
                integration_type: 'custom',
                ready_models: 1,
                configured_api_keys: 1,
                keys: [],
              },
            ],
          });
        }
        if (url === `/api/v1/admin/providers/${providerId}` && method === 'GET') {
          return jsonResponse({ data: serverProfile });
        }
        if (url === `/api/v1/admin/providers/${providerId}` && method === 'PATCH') {
          const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
          patches.push(body);
          if (body.expected_revision !== serverProfile.revision) {
            return jsonResponse({ error: { message: 'conflict' } }, 409);
          }
          serverProfile = {
            ...serverProfile,
            name: typeof body.name === 'string' ? body.name : serverProfile.name,
            revision: serverProfile.revision + 1,
          };
          return jsonResponse({ data: serverProfile });
        }
        return jsonResponse({ data: [] });
      }),
    );

    renderProviderPage(providerId, 'star-river-cloud', '星河云');
    fireEvent.click(await screen.findByRole('button', { name: '修改显示名称' }));

    const input = (await screen.findByLabelText('显示名称')) as HTMLInputElement;
    await waitFor(() => expect(input.value).toBe('星河云'));

    // Reject verified official brand impersonation before sending PATCH
    fireEvent.change(input, { target: { value: 'Google AI Studio' } });
    fireEvent.click(screen.getByRole('button', { name: '保存' }));
    expect(await screen.findByRole('alert')).toBeTruthy();
    expect(patches).toHaveLength(0);

    // Tab 1 saves a concurrent name change -> revision 2
    serverProfile = { ...serverProfile, name: '星河云 · 2917', revision: 2 };

    // Tab 2 proposes a different name, selects [2, 6], clicks Save button with pointer (moving focus off input!)
    fireEvent.change(input, { target: { value: '星河专线 · 2917' } });
    input.focus();
    input.setSelectionRange(2, 6);
    fireEvent.select(input);
    const saveBtn = screen.getByRole('button', { name: '保存' });
    fireEvent.blur(input);
    saveBtn.focus();
    fireEvent.click(saveBtn);

    // BO1 (.152): Automatically fetches current name while returning focus AND full selection [2, 6] to input!
    expect(await screen.findByText('名称刚刚被修改')).toBeTruthy();
    expect(screen.getByText('当前名称：星河云 · 2917')).toBeTruthy();
    expect(input.value).toBe('星河专线 · 2917');
    expect(document.activeElement).toBe(input);
    expect(input.selectionStart).toBe(2);
    expect(input.selectionEnd).toBe(6);
    expect(patches[0]).toEqual({ name: '星河专线 · 2917', expected_revision: 1 });

    // BO1 (.154): Pressing Enter or form-submit inside input during conflict comparison MUST NOT write!
    fireEvent.keyDown(input, { key: 'Enter' });
    fireEvent.submit(input.form!);
    await new Promise(resolve => setTimeout(resolve, 60));
    expect(patches).toHaveLength(1);
    expect(serverProfile.name).toBe('星河云 · 2917');
    expect(document.activeElement).toBe(input);

    // Even if parent refreshes and updates initialName prop while dialog is open, typed input & conflict comparison stay intact!
    window.dispatchEvent(new Event('niu:provider-profile-updated'));
    await new Promise(resolve => setTimeout(resolve, 100));
    expect(screen.getByText('当前名称：星河云 · 2917')).toBeTruthy();
    expect(input.value).toBe('星河专线 · 2917');
    expect(screen.getByRole('button', { name: '保存新名称' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '保留当前名称' })).toBeTruthy();

    // A concurrent 3rd change happens before user confirms -> repeats comparison with 3rd name!
    serverProfile = { ...serverProfile, name: '星河三号 · 2917', revision: 3 };
    fireEvent.click(screen.getByRole('button', { name: '保存新名称' }));
    expect(await screen.findByText('当前名称：星河三号 · 2917')).toBeTruthy();
    expect(input.value).toBe('星河专线 · 2917');
    expect(patches[1]).toEqual({ name: '星河专线 · 2917', expected_revision: 2 });

    // Confirming Save new name against revision 3 succeeds and sends ONLY name + expected_revision!
    fireEvent.click(screen.getByRole('button', { name: '保存新名称' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(patches[2]).toEqual({ name: '星河专线 · 2917', expected_revision: 3 });
    expect(serverProfile.name).toBe('星河专线 · 2917');
    expect(serverProfile.description).toBe('原描述');
    expect(serverProfile.website_url).toBe('https://star.example');

    // Reopen and verify Keep current closes without writing
    fireEvent.click(screen.getByRole('button', { name: '修改显示名称' }));
    const input2 = (await screen.findByLabelText('显示名称')) as HTMLInputElement;
    await waitFor(() => expect(input2.value).toBe('星河专线 · 2917'));
    serverProfile = { ...serverProfile, name: '星河确认名', revision: 5 };
    fireEvent.change(input2, { target: { value: '我的临时草稿' } });
    fireEvent.click(screen.getByRole('button', { name: '保存' }));
    expect(await screen.findByText('当前名称：星河确认名')).toBeTruthy();
    const patchCountBeforeKeep = patches.length;
    fireEvent.click(screen.getByRole('button', { name: '保留当前名称' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(patches.length).toBe(patchCountBeforeKeep);
    expect(await screen.findByRole('heading', { name: '星河确认名' })).toBeTruthy();
  });

  it('423 & 425–426 (BM1): auto-merges unrelated-field edits and opens in-place Edit profile sending only changed fields', async () => {
    const providerId = '44444444-4444-4444-8444-444444444444';
    let serverProfile = {
      id: providerId,
      slug: 'star-river-cloud',
      name: '星河云',
      description: '旧描述',
      website_url: 'https://old.example',
      logo_url: 'https://old.example/logo.png',
      revision: 1,
    };
    const patches: Array<Record<string, unknown>> = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = (init?.method ?? 'GET').toUpperCase();
        if (url === '/api/v1/admin/providers' && method === 'GET') {
          return jsonResponse({
            data: [
              {
                id: providerId,
                slug: serverProfile.slug,
                name: serverProfile.name,
                integration_type: 'custom',
                ready_models: 1,
                configured_api_keys: 1,
                keys: [],
              },
            ],
          });
        }
        if (url === `/api/v1/admin/providers/${providerId}` && method === 'GET') {
          return jsonResponse({ data: serverProfile });
        }
        if (url === `/api/v1/admin/providers/${providerId}` && method === 'PATCH') {
          const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
          patches.push(body);
          if (body.expected_revision !== serverProfile.revision) {
            return jsonResponse({ error: { message: 'conflict' } }, 409);
          }
          serverProfile = {
            ...serverProfile,
            name: typeof body.name === 'string' ? body.name : serverProfile.name,
            description:
              typeof body.description === 'string' ? body.description : serverProfile.description,
            website_url:
              typeof body.website_url === 'string' ? body.website_url : serverProfile.website_url,
            logo_url: typeof body.logo_url === 'string' ? body.logo_url : serverProfile.logo_url,
            revision: serverProfile.revision + 1,
          };
          return jsonResponse({ data: serverProfile });
        }
        return jsonResponse({ data: [] });
      }),
    );

    renderProviderPage(providerId, 'star-river-cloud', '星河云');

    // Open More menu -> Edit profile in-place (never navigates to /settings)
    const moreBtn = await screen.findByRole('button', { name: '更多操作' });
    fireEvent.pointerDown(moreBtn);
    fireEvent.click(moreBtn);
    const editProfileItem = await screen.findByRole('menuitem', { name: '编辑资料' });
    fireEvent.click(editProfileItem);

    const websiteInput = (await screen.findByLabelText('网站')) as HTMLInputElement;
    const logoInput = screen.getByLabelText('标志图片地址') as HTMLInputElement;
    await waitFor(() => expect(websiteInput.value).toBe('https://old.example'));
    // No display name or integration selector in Edit profile dialog
    expect(screen.queryByLabelText('显示名称')).toBeNull();
    expect(screen.queryByText(/New API|LiteLLM/)).toBeNull();

    // Concurrent unrelated edit: another tab renames display name -> revision 2
    serverProfile = { ...serverProfile, name: '星河专线', revision: 2 };

    // User changes ONLY website and clears logo -> sends ONLY website_url + logo_url (no name, no description)
    fireEvent.change(websiteInput, { target: { value: 'https://example.org' } });
    fireEvent.change(logoInput, { target: { value: '' } });
    fireEvent.click(screen.getByRole('button', { name: '保存' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    // 1st PATCH hit 409 at rev 1; auto-fetched rev 2, saw only name changed, auto-retried narrow patch at rev 2!
    expect(patches).toEqual([
      {
        website_url: 'https://example.org',
        logo_url: '',
        expected_revision: 1,
      },
      {
        website_url: 'https://example.org',
        logo_url: '',
        expected_revision: 2,
      },
    ]);
    expect(serverProfile.name).toBe('星河专线');
    expect(serverProfile.website_url).toBe('https://example.org');
    expect(serverProfile.logo_url).toBe('');
    expect(serverProfile.description).toBe('旧描述');
  });

  it('423 & 425–426 (BM1): Edit profile preserves typed text on same-field conflict, repeats comparison on 3rd write, and supports preset logos', async () => {
    const providerId = '55555555-5555-4555-8555-555555555555';
    let serverProfile = {
      id: providerId,
      slug: 'star-river-cloud',
      name: '星河云',
      description: '原说明',
      website_url: 'https://v1.example',
      logo_url: '',
      revision: 1,
    };
    const patches: Array<Record<string, unknown>> = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = (init?.method ?? 'GET').toUpperCase();
        if (url === '/api/v1/admin/providers' && method === 'GET') {
          return jsonResponse({
            data: [
              {
                id: providerId,
                slug: serverProfile.slug,
                name: serverProfile.name,
                integration_type: 'custom',
                ready_models: 1,
                configured_api_keys: 1,
                keys: [],
              },
            ],
          });
        }
        if (url === `/api/v1/admin/providers/${providerId}` && method === 'GET') {
          return jsonResponse({ data: serverProfile });
        }
        if (url === `/api/v1/admin/providers/${providerId}` && method === 'PATCH') {
          const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
          patches.push(body);
          if (body.expected_revision !== serverProfile.revision) {
            return jsonResponse({ error: { message: 'conflict' } }, 409);
          }
          serverProfile = {
            ...serverProfile,
            website_url:
              typeof body.website_url === 'string' ? body.website_url : serverProfile.website_url,
            description:
              typeof body.description === 'string' ? body.description : serverProfile.description,
            logo_url: typeof body.logo_url === 'string' ? body.logo_url : serverProfile.logo_url,
            revision: serverProfile.revision + 1,
          };
          return jsonResponse({ data: serverProfile });
        }
        return jsonResponse({ data: [] });
      }),
    );

    renderProviderPage(providerId, 'star-river-cloud', '星河云');

    const moreBtn = await screen.findByRole('button', { name: '更多操作' });
    fireEvent.pointerDown(moreBtn);
    fireEvent.click(moreBtn);
    fireEvent.click(await screen.findByRole('menuitem', { name: '编辑资料' }));

    const websiteInput = (await screen.findByLabelText('网站')) as HTMLInputElement;
    await waitFor(() => expect(websiteInput.value).toBe('https://v1.example'));

    // Logo preset dropdown is preserved inside Edit profile dialog
    expect(screen.getByRole('button', { name: '默认标志' })).toBeTruthy();

    // Concurrent same-field edit on website -> revision 2; select [8, 12] and click Save with pointer
    serverProfile = { ...serverProfile, website_url: 'https://v2.example', revision: 2 };
    fireEvent.change(websiteInput, { target: { value: 'https://mine.example' } });
    websiteInput.focus();
    websiteInput.setSelectionRange(8, 12);
    fireEvent.select(websiteInput);
    const metaSaveBtn = screen.getByRole('button', { name: '保存' });
    fireEvent.blur(websiteInput);
    metaSaveBtn.focus();
    fireEvent.click(metaSaveBtn);

    // BO1 (.152): Shows comparison while returning focus and full selection [8, 12] to last edited field
    expect(await screen.findByText('资料刚刚被修改')).toBeTruthy();
    expect(screen.getByText('当前网站：https://v2.example')).toBeTruthy();
    expect(websiteInput.value).toBe('https://mine.example');
    expect(document.activeElement).toBe(websiteInput);
    expect(websiteInput.selectionStart).toBe(8);
    expect(websiteInput.selectionEnd).toBe(12);

    // BO1 (.154): Pressing Enter or form-submit inside website input while conflict is open MUST NOT write!
    const patchesBeforeEnter = patches.length;
    fireEvent.keyDown(websiteInput, { key: 'Enter' });
    fireEvent.submit(websiteInput.form!);
    await new Promise(resolve => setTimeout(resolve, 60));
    expect(patches.length).toBe(patchesBeforeEnter);
    expect(serverProfile.website_url).toBe('https://v2.example');

    window.dispatchEvent(new Event('niu:provider-profile-updated'));
    await new Promise(resolve => setTimeout(resolve, 80));
    expect(websiteInput.value).toBe('https://mine.example');
    expect(screen.getByText('当前网站：https://v2.example')).toBeTruthy();

    // 3rd concurrent change on website -> repeats comparison showing v3
    serverProfile = { ...serverProfile, website_url: 'https://v3.example', revision: 3 };
    fireEvent.click(screen.getByRole('button', { name: '保存新资料' }));
    expect(await screen.findByText('当前网站：https://v3.example')).toBeTruthy();
    expect(websiteInput.value).toBe('https://mine.example');

    // Deliberate save confirms against rev 3 with ONLY website_url
    fireEvent.click(screen.getByRole('button', { name: '保存新资料' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(patches[patches.length - 1]).toEqual({
      website_url: 'https://mine.example',
      expected_revision: 3,
    });
    expect(serverProfile.website_url).toBe('https://mine.example');
    expect(serverProfile.name).toBe('星河云');
  });
});
