import { beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router';
import { PlatformAdministratorsSection } from '@/features/platform-settings/administrators';
import LoginRoute from '@/features/login/page';
import { invalidateAuthConfigCache } from '@/lib/auth-config';
import { invalidateQueries } from '@/lib/query-cache';
import { saveLocale } from '@/shell/locale';
import type { AdminSession } from '@/shell/dashboard-context';

let mockContext: {
  token: string;
  sessionChecked: boolean;
  session: AdminSession | null;
  error: string;
  connectWithToken: ReturnType<typeof vi.fn>;
};

vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => mockContext,
  canManagePlatform: (s: AdminSession | null | undefined) => Boolean(s?.permissions?.platform_admin),
}));

vi.mock('@/features/models/public-catalog', () => ({
  loadPublicCatalogModels: vi.fn(async () => ({ models: [] })),
}));

vi.mock('@/shell/branding', () => ({
  useBranding: () => ({
    settings: { display_name: 'Niu', logo_data_url: null },
    logo: '/favicon.ico',
  }),
}));

describe('Platform administrators management and root admin-first login', () => {
  beforeEach(() => {
    saveLocale('zh-CN');
    invalidateAuthConfigCache();
    invalidateQueries(() => true);
    mockContext = {
      token: 'niu-browser-member-session',
      sessionChecked: true,
      session: {
        kind: 'operator',
        operator: {
          id: '11111111-1111-4111-8111-111111111111',
          role: 'owner',
          organization_id: 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
          project_id: null,
        },
        permissions: {
          read: true,
          write: true,
          manage_operators: true,
          platform_admin: true,
          root_admin: true,
        },
      },
      error: '',
      connectWithToken: vi.fn(async () => {}),
    };
    vi.stubGlobal(
      'matchMedia',
      vi.fn(() => ({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() })),
    );
  });

  it('lets a root admin view administrators and grant a delegated platform admin with password confirmation', async () => {
    const user = userEvent.setup();
    const calls: Array<{ url: string; method: string; body?: unknown }> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        calls.push({ url, method, body: init?.body ? JSON.parse(String(init.body)) : undefined });
        if (url === '/api/v1/admin/administrators' && method === 'GET') {
          return Response.json({
            data: {
              can_manage: true,
              requires_password_confirmation: true,
              root_admin_count: 1,
              administrators: [
                {
                  operator_id: '11111111-1111-4111-8111-111111111111',
                  name: 'Alice Root',
                  email: 'root@example.test',
                  level: 'root_admin',
                  root_admin: true,
                  organization_id: 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
                  organization_name: 'Default',
                  created_at: '2026-01-01T00:00:00Z',
                  granted_at: '2026-01-01T00:00:00Z',
                  granted_by: 'Installation administrator',
                  granted_reason: null,
                },
              ],
              events: [],
            },
          });
        }
        if (url === '/api/v1/admin/administrators' && method === 'POST') {
          return Response.json({
            data: {
              administrator: {
                operator_id: '22222222-2222-4222-8222-222222222222',
                name: 'Bob Ops',
                email: 'ops@example.test',
                level: 'platform_admin',
                root_admin: false,
                organization_id: 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
                organization_name: 'Default',
                created_at: '2026-01-02T00:00:00Z',
                granted_at: '2026-01-02T00:00:00Z',
                granted_by: 'Alice Root',
                granted_reason: '日常供应商运维',
              },
            },
          });
        }
        return Response.json({}, { status: 404 });
      }),
    );

    render(<PlatformAdministratorsSection token={mockContext.token} />);

    expect(await screen.findByText('Alice Root')).toBeTruthy();
    expect(screen.getByText('根管理员')).toBeTruthy();

    await user.click(screen.getByRole('button', { name: '添加管理员' }));
    await user.type(screen.getByLabelText('账号邮箱'), 'ops@example.test');
    await user.type(screen.getByLabelText('备注原因（可选）'), '日常供应商运维');
    await user.type(screen.getByLabelText('输入当前密码确认'), 'RootPass123!');
    await user.click(screen.getByRole('button', { name: '确认授予' }));

    await waitFor(() => {
      expect(calls.some(c => c.url === '/api/v1/admin/administrators' && c.method === 'POST')).toBe(
        true,
      );
    });
    const post = calls.find(c => c.url === '/api/v1/admin/administrators' && c.method === 'POST');
    expect(post?.body).toEqual({
      email: 'ops@example.test',
      level: 'platform_admin',
      reason: '日常供应商运维',
      current_password: 'RootPass123!',
    });
  });

  it('shows read-only state without mutation controls for delegated platform administrators', async () => {
    mockContext.session = {
      kind: 'operator',
      operator: {
        id: '11111111-1111-4111-8111-111111111111',
        role: 'owner',
        organization_id: 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
        project_id: null,
      },
      permissions: {
        read: true,
        write: true,
        manage_operators: true,
        platform_admin: true,
        root_admin: false,
      },
    };
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        if (String(input) === '/api/v1/admin/administrators') {
          return Response.json({
            data: {
              can_manage: false,
              requires_password_confirmation: false,
              root_admin_count: 1,
              administrators: [
                {
                  operator_id: '11111111-1111-4111-8111-111111111111',
                  name: 'Alice Root',
                  email: 'root@example.test',
                  level: 'root_admin',
                  root_admin: true,
                  organization_id: null,
                  organization_name: null,
                  created_at: '2026-01-01T00:00:00Z',
                  granted_at: null,
                  granted_by: null,
                  granted_reason: null,
                },
              ],
              events: [],
            },
          });
        }
        return Response.json({}, { status: 404 });
      }),
    );

    render(<PlatformAdministratorsSection token={mockContext.token} />);

    expect(await screen.findByText('Alice Root')).toBeTruthy();
    expect(screen.getByText('只读')).toBeTruthy();
    expect(screen.queryByRole('button', { name: '添加管理员' })).toBeNull();
  });

  it('lands signed-in root administrators on /admin by default when no returnTo was requested', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        if (String(input) === '/api/v1/auth/config') {
          return Response.json({ password_login: true, browser_token_login: true, registration_mode: 'disabled' });
        }
        return Response.json({}, { status: 404 });
      }),
    );

    render(
      <MemoryRouter initialEntries={['/login']}>
        <Routes>
          <Route path="/login" element={<LoginRoute />} />
          <Route path="/admin" element={<div>Admin Console Landed</div>} />
          <Route path="/workspaces/default/" element={<div>Workspace Landed</div>} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Admin Console Landed')).toBeTruthy();
  });

  it('honors explicit returnTo even for root administrators', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        if (String(input) === '/api/v1/auth/config') {
          return Response.json({ password_login: true, browser_token_login: true, registration_mode: 'disabled' });
        }
        return Response.json({}, { status: 404 });
      }),
    );

    render(
      <MemoryRouter initialEntries={['/login?returnTo=%2Fconnect']}>
        <Routes>
          <Route path="/login" element={<LoginRoute />} />
          <Route path="/admin" element={<div>Admin Console Landed</div>} />
          <Route path="/connect" element={<div>Connect Landed</div>} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Connect Landed')).toBeTruthy();
  });
});
