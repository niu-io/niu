// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import AdminOverviewPage from '../../../app/features/admin-overview/page';
import type { DashboardContext } from '../../../app/shell/dashboard-context';
import { saveLocale } from '../../../app/shell/ui-locale';

const fixture = vi.hoisted(() => ({
  context: {} as DashboardContext,
  currency: {
    currency: 'USD',
    billingMode: 'currency' as 'currency' | 'credits',
    ready: true,
    failed: false,
    reload: vi.fn(),
  },
}));

vi.mock('../../../app/shell/dashboard-context', () => ({
  useDashboardContext: () => fixture.context,
}));

vi.mock('../../../app/shell/platform-currency', () => ({
  usePlatformCurrency: () => fixture.currency,
}));

describe('AdminOverviewPage (B1 图14 · .1/.2)', () => {
  beforeEach(() => {
    localStorage.clear();
    saveLocale('zh-CN');
    fixture.context = {
      token: 'admin-token',
      session: {
        kind: 'installation',
        operating_mode: 'resale',
        operator: null,
        permissions: { read: true, write: true, platform_admin: true },
      },
      workspace: { id: 'ws-1', slug: 'default', organization_id: 'org-1', name: 'Default' },
      workspaces: [{ id: 'ws-1', slug: 'default', organization_id: 'org-1', name: 'Default' }],
    } as unknown as DashboardContext;
    fixture.currency = {
      currency: 'USD',
      billingMode: 'currency',
      ready: true,
      failed: false,
      reload: vi.fn(),
    };
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('distinguishes 2 serving models from 1 key missing purchase price among 5 keys, and displays 176 real settled calls instead of saying no calls', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const path = String(input);
        if (path === '/api/v1/admin/providers') {
          return Response.json({
            data: [
              {
                id: 'prov-1',
                slug: 'starcloud',
                name: '星河云',
                enabled_api_keys: 3,
                configured_api_keys: 3,
                enabled_model_routes: 3,
                offers: 2,
                ready_offers: 2,
                keys: [
                  // Older keys whose historical connect job had ready_count=0 MUST still count as
                  // covered when their current credential version is ready in /api/v1/admin/models!
                  {
                    id: 'k1',
                    name: 'k1',
                    enabled: true,
                    has_credential: true,
                    revision: 1,
                    key_ordinal: 1,
                    credential_hint: '•••• 7K2P',
                    verification_status: 'verified',
                    active_job: { id: 'j1', operation: 'connect', status: 'succeeded', ready_count: 0 },
                  },
                  {
                    id: 'k2',
                    name: 'k2',
                    enabled: true,
                    has_credential: true,
                    revision: 1,
                    key_ordinal: 2,
                    credential_hint: '•••• 3L8J',
                    verification_status: 'verified',
                    active_job: { id: 'j2', operation: 'connect', status: 'succeeded', ready_count: 0 },
                  },
                  {
                    id: 'k3',
                    name: 'k3',
                    enabled: true,
                    has_credential: true,
                    revision: 1,
                    key_ordinal: 3,
                    credential_hint: '•••• 7K2P',
                    verification_status: 'verified',
                    active_job: { id: 'j3', operation: 'connect', status: 'succeeded', ready_count: 0 },
                  },
                ],
              },
              {
                id: 'prov-2',
                slug: 'qwen-local',
                name: '通义自建',
                enabled_api_keys: 2,
                configured_api_keys: 2,
                enabled_model_routes: 2,
                offers: 2,
                ready_offers: 2,
                keys: [
                  { id: 'k4', name: 'k4', enabled: true, has_credential: true, revision: 1, key_ordinal: 1, credential_hint: '•••• 4A1B', verification_status: 'verified' },
                  { id: 'k5', name: 'k5', enabled: true, has_credential: true, revision: 1, key_ordinal: 2, credential_hint: '•••• 9C2D', verification_status: 'verified' },
                ],
              },
            ],
          });
        }
        if (path === '/api/v1/admin/models') {
          return Response.json({
            data: [
              {
                canonical_model_id: 'Qwen2.5-0.5B-Instruct',
                display_name: 'Qwen2.5-0.5B-Instruct',
                stage: 'ready',
                combined_stage: 'ready',
                ready_on_scope: true,
                served_elsewhere: false,
                ready_providers_globally: 2,
                provider_count: 2,
                ready_provider_count: 2,
                billing_summary: '$1.00 / $2.00',
                sources: [
                  { provider_id: 'prov-1', provider_slug: 'starcloud', provider_name: '星河云', vendor_id: 'k1', upstream_model: 'Qwen2.5-0.5B-Instruct', stage: 'ready' },
                  { provider_id: 'prov-1', provider_slug: 'starcloud', provider_name: '星河云', vendor_id: 'k3', upstream_model: 'Qwen2.5-0.5B-Instruct', stage: 'awaiting_pricing' },
                  { provider_id: 'prov-2', provider_slug: 'qwen-local', provider_name: '通义自建', vendor_id: 'k4', upstream_model: 'Qwen2.5-0.5B-Instruct', stage: 'ready' },
                ],
              },
              {
                canonical_model_id: 'Qwen3-0.6B',
                display_name: 'Qwen3-0.6B',
                stage: 'ready',
                combined_stage: 'ready',
                ready_on_scope: true,
                served_elsewhere: false,
                ready_providers_globally: 2,
                provider_count: 2,
                ready_provider_count: 2,
                billing_summary: '$0.50 / $1.50',
                sources: [
                  { provider_id: 'prov-1', provider_slug: 'starcloud', provider_name: '星河云', vendor_id: 'k2', upstream_model: 'Qwen3-0.6B', stage: 'ready' },
                  { provider_id: 'prov-2', provider_slug: 'qwen-local', provider_name: '通义自建', vendor_id: 'k5', upstream_model: 'Qwen3-0.6B', stage: 'ready' },
                ],
              },
            ],
          });
        }
        if (path.startsWith('/api/v1/admin/incidents')) {
          return Response.json({ data: [], next_before: null });
        }
        if (path.startsWith('/api/v1/admin/finance/position')) {
          return Response.json({
            currency: 'USD',
            days: 1,
            from: '2026-12-15T00:00:00Z',
            until: '2026-12-15T08:52:00Z',
            data: [
              {
                supplier_id: 'prov-1',
                supplier_name: '星河云',
                model_alias: 'Qwen2.5-0.5B-Instruct',
                currency: 'USD',
                offers: [],
                customer_charge_nanos: '9504000',
                matched_attempts: '176',
                unresolved_attempts: '0',
                cost_known_attempts: '176',
                cash_source_uncovered_attempts: '0',
                upstream_cost_recorded_attempts: '176',
                revenue_uncovered_attempts: '0',
              },
            ],
          });
        }
        if (path.startsWith('/api/v1/admin/pricing/standard-prices')) {
          return Response.json({ data: [], next_after: null });
        }
        if (path.startsWith('/api/v1/admin/registrations')) {
          return Response.json({ data: [], counts: { pending: 0, approved: 0, rejected: 0 }, next_cursor: null });
        }
        if (path.startsWith('/api/v1/admin/customers')) {
          return Response.json({ data: [{ id: 'c1' }], next_after: null });
        }
        return Response.json({ data: [] });
      }),
    );

    render(
      <MemoryRouter>
        <AdminOverviewPage />
      </MemoryRouter>,
    );

    // Distinct callable models = 2 (NOT 5 keys)
    expect(await screen.findByText('2 个模型可用')).toBeTruthy();
    expect(screen.getByRole('link', { name: '查看模型' }).getAttribute('href')).toBe('/admin/models');

    // Real settled calls = 176 (NEVER falsely claims 还没有业务调用!)
    expect(screen.getByText('176 次业务调用 · $0.009504')).toBeTruthy();
    expect(screen.queryByText('还没有业务调用')).toBeNull();
    expect(screen.getByRole('link', { name: '财务与用量' }).getAttribute('href')).toBe('/admin/reports');

    // Per-key purchase coverage honestly reports 1 missing key (4/5), NEVER 4/4 ready!
    expect(screen.getByText('1 把密钥缺少采购价 · 星河云')).toBeTruthy();
    expect(screen.getByText(/4\/5 把已启用密钥已有采购约定 · 1 把待补充/)).toBeTruthy();
    expect(screen.queryByText(/4\/4/)).toBeNull();
  });

  it('matches B1 14-390light when 2 models are callable with 1 auto-switched and genuinely zero business calls', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const path = String(input);
        if (path === '/api/v1/admin/providers') {
          return Response.json({
            data: [{ id: 'p1', slug: 'google', name: 'Google', enabled_api_keys: 2, keys: [{ id: 'k1', enabled: true, has_credential: true, revision: 1 }, { id: 'k2', enabled: true, has_credential: true, revision: 1 }] }],
          });
        }
        if (path === '/api/v1/admin/models') {
          return Response.json({
            data: [
              { canonical_model_id: 'm1', display_name: 'M1', stage: 'ready', combined_stage: 'recovered_backup', ready_on_scope: true, served_elsewhere: false, ready_providers_globally: 1, provider_count: 2, ready_provider_count: 1, billing_summary: '', sources: [] },
              { canonical_model_id: 'm2', display_name: 'M2', stage: 'ready', combined_stage: 'ready', ready_on_scope: true, served_elsewhere: false, ready_providers_globally: 1, provider_count: 1, ready_provider_count: 1, billing_summary: '', sources: [] },
            ],
          });
        }
        if (path.startsWith('/api/v1/admin/incidents')) {
          return Response.json({ data: [{ reference: 'inc-1', cause: 'rate_limited', status: 'active' }] });
        }
        if (path.startsWith('/api/v1/admin/finance/position')) {
          return Response.json({ currency: 'USD', days: 1, from: '', until: '', data: [] });
        }
        if (path.startsWith('/api/v1/admin/registrations')) {
          return Response.json({ data: [], counts: { pending: 0, approved: 0, rejected: 0 }, next_cursor: null });
        }
        return Response.json({ data: [] });
      }),
    );

    render(
      <MemoryRouter>
        <AdminOverviewPage />
      </MemoryRouter>,
    );

    expect(await screen.findByText('2 个模型可用')).toBeTruthy();
    expect(screen.getByText('1 个模型已自动切换来源，客户使用不受影响。')).toBeTruthy();
    expect(screen.getByText('还没有业务调用')).toBeTruthy();
    expect(screen.getByText('已自动接管')).toBeTruthy();
    expect(screen.getByRole('link', { name: '运行记录' }).getAttribute('href')).toBe('/admin/incidents');
  });

  it('offers Connect provider cleanly on an empty installation without legacy internal mode split', async () => {
    fixture.currency = { currency: '', billingMode: 'currency', ready: true, failed: false, reload: vi.fn() };
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const path = String(input);
        if (path.startsWith('/api/v1/admin/registrations')) {
          return Response.json({ data: [], counts: { pending: 0, approved: 0, rejected: 0 }, next_cursor: null });
        }
        return Response.json({ data: [] });
      }),
    );

    render(
      <MemoryRouter>
        <AdminOverviewPage />
      </MemoryRouter>,
    );

    expect(await screen.findByText('还没有接入模型供应商')).toBeTruthy();
    expect(screen.getByRole('link', { name: '接入供应商' }).getAttribute('href')).toBe('/admin/providers');
    expect(screen.getByRole('link', { name: '设置币种' }).getAttribute('href')).toBe('/admin/settings');
  });

  it('calls /api/v1/admin/incidents?status=active without invalid limit param and never claims normal service when incident read fails', async () => {
    const requestedUrls: string[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const path = String(input);
        requestedUrls.push(path);
        if (path === '/api/v1/admin/providers') {
          return Response.json({
            data: [{ id: 'p1', slug: 'starcloud', name: '星河云', enabled_api_keys: 1, keys: [{ id: 'k1', enabled: true, has_credential: true, revision: 1 }] }],
          });
        }
        if (path === '/api/v1/admin/models') {
          return Response.json({
            data: [
              { canonical_model_id: 'm1', display_name: 'M1', stage: 'ready', combined_stage: 'ready', ready_on_scope: true, served_elsewhere: false, ready_providers_globally: 1, provider_count: 1, ready_provider_count: 1, billing_summary: '', sources: [{ provider_id: 'p1', provider_slug: 'starcloud', provider_name: '星河云', vendor_id: 'k1', upstream_model: 'm1', stage: 'ready' }] },
            ],
          });
        }
        if (path === '/api/v1/admin/incidents?status=active') {
          return Response.json({ error: { message: 'Temporary failure' } }, { status: 503 });
        }
        if (path.startsWith('/api/v1/admin/finance/position')) {
          return Response.json({ currency: 'USD', days: 1, from: '', until: '', data: [] });
        }
        if (path.startsWith('/api/v1/admin/registrations')) {
          return Response.json({ data: [], counts: { pending: 0, approved: 0, rejected: 0 }, next_cursor: null });
        }
        return Response.json({ data: [] });
      }),
    );

    render(
      <MemoryRouter>
        <AdminOverviewPage />
      </MemoryRouter>,
    );

    expect(await screen.findByText('1 个模型可用')).toBeTruthy();
    expect(requestedUrls).toContain('/api/v1/admin/incidents?status=active');
    expect(requestedUrls.some(u => u.includes('/api/v1/admin/incidents') && u.includes('limit='))).toBe(false);
    expect(screen.queryByText('所有已启用模型运行正常。')).toBeNull();
    expect(screen.getByText('暂时无法读取运行异常状态')).toBeTruthy();
  });
});
