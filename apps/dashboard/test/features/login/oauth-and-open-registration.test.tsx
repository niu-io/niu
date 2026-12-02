import { beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router';
import LoginRoute from '@/features/login/page';
import RegisterRoute from '@/features/login/register-page';
import { RegistrationPolicySection } from '@/features/platform-settings/registration-review';
import { invalidateAuthConfigCache } from '@/lib/auth-config';
import { invalidateQueries } from '@/lib/query-cache';
import { saveLocale } from '@/shell/locale';

vi.mock('@/features/models/public-catalog', () => ({
  loadPublicCatalogModels: vi.fn(async () => ({ models: [] })),
}));

vi.mock('@/shell/branding', () => ({
  useBranding: () => ({
    settings: { display_name: 'Niu', logo_data_url: null },
    logo: '/favicon.ico',
  }),
}));

const connectWithToken = vi.fn(async () => {});

vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    token: '',
    sessionChecked: true,
    session: null,
    error: '',
    connectWithToken,
  }),
}));

describe('OAuth sign-in and open self-serve registration', () => {
  beforeEach(() => {
    saveLocale('en');
    connectWithToken.mockClear();
    invalidateAuthConfigCache();
    invalidateQueries(() => true);
    vi.stubGlobal(
      'matchMedia',
      vi.fn(() => ({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() })),
    );
  });

  it('renders GitHub and Google OAuth buttons, safe error notice, and Create account link on /login', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        if (String(input) === '/api/v1/auth/config') {
          return Response.json({
            password_login: true,
            browser_token_login: true,
            registration_mode: 'open',
            oauth_providers: ['github', 'google'],
          });
        }
        return Response.json({}, { status: 404 });
      }),
    );

    render(
      <MemoryRouter initialEntries={['/login?returnTo=%2Fconnect&oauth_error=registration_closed']}>
        <Routes>
          <Route path="/login" element={<LoginRoute />} />
        </Routes>
      </MemoryRouter>,
    );

    const ghLink = await screen.findByRole('link', { name: /Continue with GitHub/i });
    const googleLink = screen.getByRole('link', { name: /Continue with Google/i });
    expect(ghLink.getAttribute('href')).toBe('/api/v1/auth/oauth/github/start?return_to=%2Fconnect');
    expect(googleLink.getAttribute('href')).toBe('/api/v1/auth/oauth/google/start?return_to=%2Fconnect');
    expect(screen.getByRole('alert').textContent).toContain('open self-registration is not enabled');
    expect(screen.getByRole('link', { name: 'Create account' })).toBeTruthy();
  });

  it('creates an account immediately on /register in open mode and signs the browser session in', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url === '/api/v1/auth/config') {
        return Response.json({
          password_login: true,
          browser_token_login: true,
          registration_mode: 'open',
          oauth_providers: ['github'],
        });
      }
      if (url === '/api/v1/auth/registrations' && init?.method === 'POST') {
        return Response.json(
          {
            status: 'active',
            data: {
              session: {
                id: '11111111-1111-4111-8111-111111111111',
                operator_id: '22222222-2222-4222-8222-222222222222',
                expires_at_unix: 1999999999,
                revoked: false,
              },
            },
          },
          { status: 201 },
        );
      }
      return Response.json({}, { status: 404 });
    });
    vi.stubGlobal('fetch', fetchMock);

    const user = userEvent.setup();
    render(
      <MemoryRouter initialEntries={['/register']}>
        <Routes>
          <Route path="/register" element={<RegisterRoute />} />
          <Route path="/login" element={<LoginRoute />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Create an account' })).toBeTruthy();
    expect(screen.queryByText('Limited Preview')).toBeNull();
    expect(screen.queryByLabelText('Intended use (optional)')).toBeNull();
    expect(screen.getByRole('link', { name: /Continue with GitHub/i })).toBeTruthy();

    await user.type(screen.getByLabelText('Full name'), 'Grace Hopper');
    await user.type(screen.getByLabelText('Work email'), 'grace@example.test');
    await user.type(screen.getByLabelText('Password'), 'CompilerPass123!');
    await user.click(screen.getByRole('button', { name: 'Create account' }));

    await waitFor(() => {
      expect(connectWithToken).toHaveBeenCalledWith('niu-browser-member-session');
    });
  });

  it('allows platform administrators to switch registration policy to open mode via DropdownMenu', async () => {
    let currentMode: 'approval_required' | 'open' | 'disabled' = 'approval_required';
    let currentRevision = '1';
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url === '/api/v1/admin/registration' && (!init?.method || init.method === 'GET')) {
        return Response.json({
          data: {
            mode: currentMode,
            revision: currentRevision,
            updated_at: '2026-12-01T00:00:00Z',
            password_login_configured: true,
          },
        });
      }
      if (url === '/api/v1/admin/registration' && init?.method === 'PUT') {
        const body = JSON.parse(String(init.body));
        currentMode = body.mode;
        currentRevision = '2';
        return Response.json({
          data: {
            mode: currentMode,
            revision: currentRevision,
            updated_at: '2026-12-01T00:01:00Z',
            password_login_configured: true,
          },
        });
      }
      return Response.json({}, { status: 404 });
    });
    vi.stubGlobal('fetch', fetchMock);

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <RegistrationPolicySection token="admin-token" />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Limited Preview · Administrator approval required')).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Edit policy' }));
    await user.click(await screen.findByRole('button', { name: 'Registration mode' }));
    await user.click(await screen.findByRole('menuitemradio', { name: 'Open · Instant self-serve sign-up' }));
    await user.click(screen.getByRole('button', { name: 'Save policy' }));

    expect(await screen.findByText('Open · Instant self-serve sign-up')).toBeTruthy();
    expect(document.querySelector('select')).toBeNull();
  });
});
