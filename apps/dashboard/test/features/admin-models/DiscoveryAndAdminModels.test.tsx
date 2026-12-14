import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MemoryRouter, Outlet, Route, Routes } from 'react-router';
import { useState } from 'react';
import AdminModelsPage from '@/features/admin-models/page';
import ProviderDiscoveryDialog, {
  resolveProviderDiscoveryPresentation,
  type ProviderDiscoverySummary,
} from '@/features/providers/components/ProviderDiscoveryDialog';
import ProviderKeyRow from '@/features/providers/components/ProviderKeyRow';
import ModelTable from '@/features/models/components/ModelTable';
import { useLocale } from '@/shell/ui-locale';
import type { DashboardContext } from '@/shell/dashboard-context';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.clear();
});

function makeContext(overrides: Partial<DashboardContext> = {}): DashboardContext {
  return {
    appearance: { theme: 'light', setTheme: vi.fn() },
    sessionChecked: true,
    token: 'admin-token',
    session: {
      kind: 'installation',
      operating_mode: 'resale',
      permissions: { read: true, write: true, manage_operators: true, platform_admin: true, root_admin: true },
    },
    roleSwitch: { available: false, active: 'admin', switching: false, switchTo: vi.fn() },
    updateProfile: vi.fn(),
    providerDirectory: [],
    providerDirectoryLoading: false,
    providerDirectoryError: '',
    reloadProviderDirectory: vi.fn(),
    organizations: [{ id: 'org-1', name: 'Org', slug: 'org' }],
    organization: { id: 'org-1', name: 'Org', slug: 'org' },
    selectOrganization: vi.fn(),
    organizationSwitching: false,
    organizationSwitchError: '',
    createOrganization: vi.fn(),
    renameOrganization: vi.fn(),
    joinOrganization: vi.fn(),
    acceptInvitation: vi.fn(),
    openCreateOrganization: vi.fn(),
    workspaces: [{ id: 'ws-1', organization_id: 'org-1', name: 'Default', slug: 'default', active_key_count: 1 }],
    workspace: { id: 'ws-1', organization_id: 'org-1', name: 'Default', slug: 'default', active_key_count: 1 },
    workspaceLoading: false,
    reloadWorkspaces: vi.fn(),
    workspaceError: '',
    selectWorkspace: vi.fn(),
    createWorkspace: vi.fn(),
    applyWorkspaceRename: vi.fn(),
    deleteWorkspace: vi.fn(),
    chatKeys: [],
    rememberChatKey: vi.fn(),
    forgetChatKey: vi.fn(),
    draftToken: '',
    setDraftToken: vi.fn(),
    models: [],
    modelsCatalogState: 'no_visible_models',
    modelsLoading: false,
    modelsError: '',
    health: null,
    gatewayStatus: 'online',
    error: '',
    signOut: vi.fn(),
    connect: vi.fn(),
    connectWithToken: vi.fn(),
    refreshModels: vi.fn(),
    refreshWorkspace: vi.fn(),
    ...overrides,
  } as unknown as DashboardContext;
}

function LocaleStabilityProbe({
  refs,
}: {
  refs: Array<{ t: unknown; format: unknown; setLocale: unknown }>;
}) {
  const [count, setCount] = useState(0);
  const { t, format, setLocale } = useLocale();
  refs.push({ t, format, setLocale });
  return (
    <button type="button" onClick={() => setCount(c => c + 1)}>
      bump-{count}
    </button>
  );
}

describe('J1 / L1 discovery receipts, /admin/models, and .55/.56 regressions', () => {
  it('keeps useLocale callbacks referentially stable across re-renders (.55)', () => {
    const refs: Array<{ t: unknown; format: unknown; setLocale: unknown }> = [];
    render(<LocaleStabilityProbe refs={refs} />);
    fireEvent.click(screen.getByRole('button', { name: 'bump-0' }));
    expect(refs.length).toBeGreaterThanOrEqual(2);
    const last = refs[refs.length - 1];
    const prev = refs[refs.length - 2];
    expect(Object.is(prev.t, last.t)).toBe(true);
    expect(Object.is(prev.format, last.format)).toBe(true);
    expect(Object.is(prev.setLocale, last.setLocale)).toBe(true);
  });

  it('issues strictly one GET /api/v1/admin/models on mount and shows real multi-key status instead of unconfigured (.55/.56)', async () => {
    const fetchMock = vi.fn(async () =>
      new Response(
        JSON.stringify({
          provider: null,
          configured_sources: {
            configured_providers: 1,
            configured_keys: 2,
            active_keys: 2,
            affected_keys: 1,
            preparing_keys: 0,
            empty_keys: 1,
          },
          providers: [
            {
              id: 'prov-1',
              slug: 'niu-gateway',
              name: 'Niu Gateway',
              discovery: {
                status: 'auth_failed',
                ready_models: 0,
                preparing_models: 0,
                checking_pricing_models: 0,
                verifying_models: 0,
                unavailable_models: 0,
                discovered_models: null,
                has_confirmed_receipt: false,
                credential_status: 'mixed',
                active_keys: 2,
                affected_keys: 1,
                rejected_keys: 1,
                timeout_keys: 0,
                rate_limited_keys: 0,
                region_restricted_keys: 0,
                empty_keys: 1,
                confirmed_keys: 1,
                last_attempt_at: null,
                last_completed_at: null,
                next_check_at: null,
                error_code: null,
                http_status: null,
                receipts: [
                  {
                    vendor_id: 'v-1',
                    key_ordinal: 1,
                    credential_hint: '•••• 7K2P',
                    enabled: true,
                    verification_status: 'verified',
                    status: 'succeeded_empty',
                    discovered_count: 0,
                    error_code: null,
                    http_status: null,
                    last_attempt_at: '2026-12-14T15:57:03Z',
                    last_completed_at: '2026-12-14T15:57:03Z',
                    next_check_at: '2026-12-14T16:27:03Z',
                  },
                  {
                    vendor_id: 'v-2',
                    key_ordinal: 2,
                    credential_hint: '•••• 3D6W',
                    enabled: true,
                    verification_status: 'verified',
                    status: 'credential_rejected',
                    discovered_count: null,
                    error_code: 'credential_rejected',
                    http_status: 401,
                    last_attempt_at: '2026-12-14T15:56:26Z',
                    last_completed_at: null,
                    next_check_at: '2026-12-14T16:26:26Z',
                  },
                ],
              },
            },
          ],
          summary: { total: 0, ready: 0, preparing: 0, checking_pricing: 0, verifying: 0, unavailable: 0 },
          data: [],
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    );
    vi.stubGlobal('fetch', fetchMock);
    localStorage.setItem('niu-dashboard-locale', 'en');

    const ctx = makeContext();
    render(
      <MemoryRouter initialEntries={['/admin/models']}>
        <Routes>
          <Route element={<Outlet context={ctx} />}>
            <Route path="/admin/models" element={<AdminModelsPage />} />
          </Route>
        </Routes>
      </MemoryRouter>,
    );

    await screen.findByText('1 key failed auth during lookup');
    // Strictly one GET /api/v1/admin/models (no loop or duplicate aborted mount request).
    expect(fetchMock).toHaveBeenCalledTimes(1);
    // Must NEVER display API key not configured or duplicate Manage providers.
    expect(screen.queryByText(/API key not configured/i)).toBeNull();
    expect(screen.queryByText(/Connect a provider key/i)).toBeNull();
    expect(screen.getAllByRole('link', { name: 'Manage providers' })).toHaveLength(1);

    // Clicking View result opens the L1 per-key grouped dialog (135).
    fireEvent.click(screen.getByRole('button', { name: 'View result' }));
    expect(await screen.findByText('Model lookup results')).toBeTruthy();
    expect(screen.getByText(/Key 1 · •••• 7K2P/)).toBeTruthy();
    expect(screen.getByText(/Key 2 · •••• 3D6W/)).toBeTruthy();
    expect(screen.getByText('No models returned')).toBeTruthy();
    expect(screen.getByText('Auth failed')).toBeTruthy();
  });

  it('renders scoped /admin/models?provider=google with canonical Use link and single All models exit (127)', async () => {
    const fetchMock = vi.fn(async () =>
      new Response(
        JSON.stringify({
          provider: {
            id: 'prov-google',
            slug: 'google',
            name: 'Google AI Studio',
            discovery: {
              status: 'partial',
              ready_models: 1,
              preparing_models: 1,
              checking_pricing_models: 1,
              verifying_models: 0,
              unavailable_models: 0,
              discovered_models: 2,
              has_confirmed_receipt: true,
              credential_status: 'verified',
              active_keys: 1,
              last_attempt_at: '2026-12-14T10:30:00Z',
              last_completed_at: '2026-12-14T10:30:00Z',
              next_check_at: '2026-12-14T16:30:00Z',
              error_code: null,
              http_status: null,
              receipts: [],
            },
          },
          configured_sources: { configured_providers: 1, configured_keys: 1, active_keys: 1, affected_keys: 0, preparing_keys: 0, empty_keys: 0 },
          providers: [],
          summary: { total: 2, ready: 1, preparing: 1, checking_pricing: 1, verifying: 0, unavailable: 0 },
          data: [
            {
              canonical_model_id: 'google/gemini-3.8-flash',
              display_name: 'Gemini 3.8 Flash',
              stage: 'ready',
              ready_on_scope: true,
              served_elsewhere: false,
              ready_providers_globally: 1,
              provider_count: 1,
              ready_provider_count: 1,
              billing_summary: 'pay_as_you_go',
              sources: [
                {
                  provider_id: 'prov-google',
                  provider_slug: 'google',
                  provider_name: 'Google AI Studio',
                  vendor_id: 'v-g1',
                  key_ordinal: 1,
                  credential_hint: '7K2P',
                  upstream_model: 'gemini-3.8-flash',
                  stage: 'ready',
                },
              ],
            },
            {
              canonical_model_id: 'google/gemini-3.1-flash-lite',
              display_name: 'Gemini 3.1 Flash-Lite',
              stage: 'checking_pricing',
              ready_on_scope: false,
              served_elsewhere: true,
              ready_providers_globally: 1,
              provider_count: 1,
              ready_provider_count: 0,
              billing_summary: 'pricing_pending',
              sources: [
                {
                  provider_id: 'prov-google',
                  provider_slug: 'google',
                  provider_name: 'Google AI Studio',
                  vendor_id: 'v-g1',
                  key_ordinal: 1,
                  credential_hint: '7K2P',
                  upstream_model: 'gemini-3.1-flash-lite',
                  stage: 'checking_pricing',
                  error_code: 'missing_procurement_basis',
                },
              ],
            },
          ],
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    );
    vi.stubGlobal('fetch', fetchMock);
    localStorage.setItem('niu-dashboard-locale', 'en');

    const ctx = makeContext();
    render(
      <MemoryRouter initialEntries={['/admin/models?provider=google']}>
        <Routes>
          <Route element={<Outlet context={ctx} />}>
            <Route path="/admin/models" element={<AdminModelsPage />} />
          </Route>
        </Routes>
      </MemoryRouter>,
    );

    await screen.findByText('Gemini 3.8 Flash');
    expect(screen.getAllByRole('button', { name: 'All models' })).toHaveLength(1);
    const useLink = screen.getByRole('link', { name: 'Use' });
    expect(useLink.getAttribute('href')).toBe('/generations?new=1&model=google%2Fgemini-3.8-flash&workspace=default');
    expect(screen.getByText(/Available via another provider/)).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: 'View progress' }));
    expect(await screen.findByText(/Checking procurement pricing terms/)).toBeTruthy();
  });

  it('distinguishes empty catalog (0) from timeout (no 0) and renders per-key row status in L1', () => {
    const emptyDiscovery: ProviderDiscoverySummary = {
      status: 'empty',
      ready_models: 0,
      preparing_models: 0,
      checking_pricing_models: 0,
      verifying_models: 0,
      unavailable_models: 0,
      discovered_models: 0,
      has_confirmed_receipt: true,
      credential_status: 'verified',
      active_keys: 1,
      last_attempt_at: '2026-12-14T10:30:00Z',
      last_completed_at: '2026-12-14T10:30:00Z',
      next_check_at: '2026-12-14T11:00:00Z',
      error_code: null,
      http_status: null,
      receipts: [
        {
          vendor_id: 'v-1',
          key_ordinal: 1,
          credential_hint: '7K2P',
          enabled: true,
          verification_status: 'verified',
          status: 'succeeded_empty',
          discovered_count: 0,
          error_code: null,
          http_status: null,
          last_attempt_at: '2026-12-14T10:30:00Z',
          last_completed_at: '2026-12-14T10:30:00Z',
          next_check_at: '2026-12-14T11:00:00Z',
        },
      ],
    };
    const timeoutDiscovery: ProviderDiscoverySummary = {
      ...emptyDiscovery,
      status: 'timeout',
      discovered_models: null,
      has_confirmed_receipt: false,
      last_completed_at: null,
      error_code: 'timeout',
      receipts: [
        {
          ...emptyDiscovery.receipts![0],
          status: 'timeout',
          discovered_count: null,
          last_completed_at: null,
          error_code: 'timeout',
        },
      ],
    };

    const t = (en: string) => en;
    const fmt = (en: string, vals: ReadonlyArray<string | number>) =>
      en.replace('{0}', String(vals[0] ?? ''));

    const emptyPres = resolveProviderDiscoveryPresentation({
      providerSlugOrId: 'google',
      discovery: emptyDiscovery,
      keys: [],
      t,
      format: fmt,
    });
    expect(emptyPres.subtitle).toBe('No models discovered yet');
    expect(emptyPres.actionKind).toBe('result');

    const timeoutPres = resolveProviderDiscoveryPresentation({
      providerSlugOrId: 'google',
      discovery: timeoutDiscovery,
      keys: [],
      t,
      format: fmt,
    });
    expect(timeoutPres.subtitle).toBe('Lookup timed out · retrying automatically');
    expect(timeoutPres.actionKind).toBe('progress');

    localStorage.setItem('niu-dashboard-locale', 'en');
    const { rerender } = render(
      <MemoryRouter>
        <ProviderDiscoveryDialog
          open
          providerName="Google AI Studio"
          providerSlugOrId="google"
          discovery={emptyDiscovery}
          onClose={vi.fn()}
        />
      </MemoryRouter>,
    );
    expect(screen.getByText('Returned models')).toBeTruthy();
    expect(screen.getByText('0')).toBeTruthy();

    rerender(
      <MemoryRouter>
        <ProviderDiscoveryDialog
          open
          providerName="Google AI Studio"
          providerSlugOrId="google"
          discovery={timeoutDiscovery}
          onClose={vi.fn()}
        />
      </MemoryRouter>,
    );
    expect(screen.queryByText('Returned models')).toBeNull();
    expect(screen.getByText(/Timed out/)).toBeTruthy();
  });

  it('never asks customers to connect a provider in workspace ModelTable and separates discovery_pending vs no_configured_sources', async () => {
    localStorage.setItem('niu-dashboard-locale', 'en');
    const customerCtx = makeContext({
      session: {
        kind: 'operator',
        operating_mode: 'resale',
        permissions: { read: true, write: true, manage_operators: false, platform_admin: false, root_admin: false },
      } as unknown as DashboardContext['session'],
      modelsCatalogState: 'no_grant',
    });
    const { unmount } = render(
      <MemoryRouter initialEntries={['/workspaces/default/models']}>
        <Routes>
          <Route element={<Outlet context={customerCtx} />}>
            <Route path="/workspaces/:workspace/models" element={<ModelTable models={[]} />} />
          </Route>
        </Routes>
      </MemoryRouter>,
    );
    expect(screen.getByText('No models granted to this workspace')).toBeTruthy();
    expect(screen.queryByRole('link', { name: /Connect a provider/i })).toBeNull();
    unmount();

    // Admin with configured keys pending discovery sees View models -> /admin/models, NOT Connect a provider loop!
    const adminPendingCtx = makeContext({ modelsCatalogState: 'discovery_pending' });
    render(
      <MemoryRouter initialEntries={['/workspaces/default/models']}>
        <Routes>
          <Route element={<Outlet context={adminPendingCtx} />}>
            <Route path="/workspaces/:workspace/models" element={<ModelTable models={[]} />} />
          </Route>
        </Routes>
      </MemoryRouter>,
    );
    expect(screen.getByText('Models are being prepared')).toBeTruthy();
    expect(screen.queryByRole('link', { name: /Connect a provider/i })).toBeNull();
    expect(screen.getByRole('link', { name: 'View models' }).getAttribute('href')).toBe('/admin/models');

    // Per-key row opens discovery dialog on clickable timeout status (L1 138).
    const onOpen = vi.fn();
    render(
      <ul>
        <ProviderKeyRow
          connection={{
            id: 'v-2',
            name: 'Key 2',
            adapter: 'openai',
            api_base: 'https://example.com/v1',
            enabled: true,
            revision: 1,
            has_credential: true,
            key_ordinal: 2,
            credential_hint: '3D6W',
            verification_status: 'verified',
          }}
          siblings={[]}
          discoveryReceipt={{
            vendor_id: 'v-2',
            key_ordinal: 2,
            credential_hint: '3D6W',
            enabled: true,
            verification_status: 'verified',
            status: 'timeout',
            discovered_count: null,
            error_code: 'timeout',
            http_status: 504,
            last_attempt_at: '2026-12-14T10:26:00Z',
            last_completed_at: null,
            next_check_at: '2026-12-14T10:28:00Z',
          }}
          onOpenDiscoveryResult={onOpen}
          onReplace={vi.fn()}
          onPause={vi.fn()}
          onResume={vi.fn()}
        />
      </ul>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Lookup timed out · retrying automatically' }));
    await waitFor(() => expect(onOpen).toHaveBeenCalledTimes(1));
  });
});
