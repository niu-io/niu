// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import AdminOverviewPage from '../../../app/features/admin-overview/page';
import IncidentNotice from '../../../app/features/incidents/IncidentNotice';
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

describe('AdminOverviewPage (B1 图14 + BT1 .160/.161 · 442–445)', () => {
  beforeEach(() => {
    localStorage.clear();
    saveLocale('zh-CN');
    fixture.context = {
      token: `admin-token-${Math.random()}`,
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

  it('442–445: distinguishes 2 serving models from 1 missing key among 5, opens ProcurementTermsDialog directly in place by exact vendor_id, and displays 176 calls + $0.0109665', async () => {
    const termsCalls: string[] = [];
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
                name: '星河云 · 7502',
                enabled_api_keys: 3,
                configured_api_keys: 3,
                enabled_model_routes: 3,
                offers: 2,
                ready_offers: 2,
                keys: [
                  {
                    id: 'k1',
                    name: 'k1',
                    enabled: true,
                    has_credential: true,
                    revision: 1,
                    credential_effective_revision: 1,
                    key_ordinal: 1,
                    credential_hint: '•••• zzJQ',
                    last_used_at: '2026-12-15T00:50:00Z',
                    verification_status: 'verified',
                    active_job: { id: 'j1', operation: 'connect', status: 'succeeded', ready_count: 0 },
                  },
                  {
                    id: 'k2',
                    name: 'k2',
                    enabled: true,
                    has_credential: true,
                    revision: 1,
                    credential_effective_revision: 1,
                    key_ordinal: 2,
                    credential_hint: '•••• ac19',
                    created_at: '2026-12-14T19:17:00Z',
                    verification_status: 'verified',
                    active_job: { id: 'j2', operation: 'connect', status: 'succeeded', ready_count: 0 },
                  },
                  {
                    id: 'k3',
                    name: 'k3',
                    enabled: true,
                    has_credential: true,
                    revision: 1,
                    credential_effective_revision: 1,
                    key_ordinal: 3,
                    credential_hint: '•••• ac19',
                    created_at: '2026-12-15T00:49:00Z',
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
                  { provider_id: 'prov-1', provider_slug: 'starcloud', provider_name: '星河云 · 7502', vendor_id: 'k1', upstream_model: 'Qwen2.5-0.5B-Instruct', stage: 'ready' },
                  { provider_id: 'prov-1', provider_slug: 'starcloud', provider_name: '星河云 · 7502', vendor_id: 'k3', key_ordinal: 3, credential_hint: '•••• ac19', upstream_model: 'Qwen2.5-0.5B-Instruct', stage: 'awaiting_pricing' },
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
                  { provider_id: 'prov-1', provider_slug: 'starcloud', provider_name: '星河云 · 7502', vendor_id: 'k2', upstream_model: 'Qwen3-0.6B', stage: 'ready' },
                  { provider_id: 'prov-2', provider_slug: 'qwen-local', provider_name: '通义自建', vendor_id: 'k5', upstream_model: 'Qwen3-0.6B', stage: 'ready' },
                ],
              },
            ],
          });
        }
        if (path === '/api/v1/admin/incidents?status=active') {
          return Response.json({
            data: [],
            next_before: null,
            coverage: { request_observed: true, proactive_probe: 'not_configured' },
          });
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
                supplier_name: '星河云 · 7502',
                model_alias: 'Qwen2.5-0.5B-Instruct',
                currency: 'USD',
                offers: [],
                customer_charge_nanos: '10966500',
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
        if (path === '/api/v1/admin/providers/prov-1/terms') {
          termsCalls.push(path);
          return Response.json({
            data: [],
            discovered_models: [
              {
                vendor_id: 'k3',
                credential_version: 1,
                upstream_model: 'Qwen2.5-0.5B-Instruct',
                canonical_model_id: 'Qwen2.5-0.5B-Instruct',
                display_name: 'Qwen2.5-0.5B-Instruct',
                stage: 'awaiting_pricing',
                pricing_status: 'procurement_terms_required',
              },
            ],
            enabled_keys: [
              { vendor_id: 'k1', key_ordinal: 1, credential_hint: '•••• zzJQ', credential_version: 1 },
              { vendor_id: 'k2', key_ordinal: 2, credential_hint: '•••• ac19', credential_version: 1 },
              { vendor_id: 'k3', key_ordinal: 3, credential_hint: '•••• ac19', credential_version: 1, created_at: '2026-12-15T00:49:00Z' },
            ],
            platform_currency: 'USD',
          });
        }
        if (path === '/api/v1/admin/pricing/policies') {
          return Response.json({ data: [], proposals: [], workspaces: [] });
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

    const user = userEvent.setup();
    render(
      <MemoryRouter initialEntries={['/admin']}>
        <IncidentNotice token={fixture.context.token} />
        <AdminOverviewPage />
      </MemoryRouter>,
    );

    // Distinct callable models = 2, with last verified successful call time
    expect(await screen.findByText('2 个模型可用')).toBeTruthy();
    expect(screen.getByText(/最近一次调用成功/)).toBeTruthy();

    // Real settled calls = 176, customer debit = $0.0109665
    expect(screen.getByText('176 次调用')).toBeTruthy();
    expect(screen.getByText('客户扣款 $0.0109665')).toBeTruthy();
    expect(screen.getByRole('link', { name: '查看账单' }).getAttribute('href')).toBe('/admin/reports');

    // Exact key card for missing agreement (Key 3 · •••• ac19) + verified sibling service line
    expect(screen.getByText('星河云 · 7502')).toBeTruthy();
    expect(screen.getByText('密钥 3 · •••• ac19')).toBeTruthy();
    expect(screen.getByText('其他密钥仍在服务。')).toBeTruthy();
    expect(screen.getByText(/4\/5 把已启用密钥已有采购约定 · 1 把待补充/)).toBeTruthy();

    // Clicking "补充采购约定" opens ProcurementTermsDialog DIRECTLY ON OVERVIEW locked to k3!
    await user.click(screen.getByRole('button', { name: '补充采购约定' }));
    const dialog = await screen.findByRole('dialog');
    expect(dialog.textContent).toContain('星河云 · 7502');
    expect(dialog.textContent).toContain('密钥 3 · •••• ac19');
    expect(termsCalls).toContain('/api/v1/admin/providers/prov-1/terms');
  });

  it('442: unifies IncidentNotice + AdminOverview on /admin so offline incident read shows ONE status line, never claims normal service, and auto-recovers on online event', async () => {
    let incidentOnline = false;
    const requestedUrls: string[] = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const path = String(input);
        requestedUrls.push(path);
        if (path === '/api/v1/admin/providers') {
          return Response.json({
            data: [{
              id: 'p1',
              slug: 'starcloud',
              name: '星河云',
              enabled_api_keys: 1,
              keys: [{ id: 'k1', enabled: true, has_credential: true, revision: 1, last_used_at: '2026-12-15T00:50:00Z' }],
            }],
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
          if (!incidentOnline) {
            return Response.json({ error: { message: 'Temporary failure' } }, { status: 503 });
          }
          return Response.json({
            data: [],
            next_before: null,
            coverage: { request_observed: true, proactive_probe: 'not_configured' },
          });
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
      <MemoryRouter initialEntries={['/admin']}>
        <IncidentNotice token={fixture.context.token} />
        <AdminOverviewPage />
      </MemoryRouter>,
    );

    // Exactly ONE calm retrying line; NO "无法读取连接监控", NO "服务正常运行", NO duplicate error in Today!
    expect(await screen.findByText('运行记录暂未更新，正在重试。')).toBeTruthy();
    expect(screen.queryByText('无法读取连接监控')).toBeNull();
    expect(screen.queryByText('暂时无法读取运行异常状态')).toBeNull();
    expect(screen.queryByText(/服务正常运行|所有已启用模型运行正常/)).toBeNull();
    expect(requestedUrls.some(u => u.includes('/api/v1/admin/incidents') && u.includes('limit='))).toBe(false);

    // Network recovers -> online event automatically clears retrying state in place without reload!
    incidentOnline = true;
    window.dispatchEvent(new Event('online'));
    await waitFor(() => {
      expect(screen.queryByText('运行记录暂未更新，正在重试。')).toBeNull();
      expect(screen.getByText(/最近一次调用成功/)).toBeTruthy();
    });
  });

  it('offers Connect provider cleanly on an empty installation', async () => {
    fixture.currency = { currency: '', billingMode: 'currency', ready: true, failed: false, reload: vi.fn() };
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const path = String(input);
        if (path === '/api/v1/admin/incidents?status=active') {
          return Response.json({ data: [], next_before: null, coverage: { request_observed: true, proactive_probe: 'not_configured' } });
        }
        if (path.startsWith('/api/v1/admin/registrations')) {
          return Response.json({ data: [], counts: { pending: 0, approved: 0, rejected: 0 }, next_cursor: null });
        }
        return Response.json({ data: [] });
      }),
    );

    render(
      <MemoryRouter initialEntries={['/admin']}>
        <AdminOverviewPage />
      </MemoryRouter>,
    );

    expect(await screen.findByText('还没有接入模型供应商')).toBeTruthy();
    expect(screen.getByRole('link', { name: '接入供应商' }).getAttribute('href')).toBe('/admin/providers');
    expect(screen.getByRole('link', { name: '设置币种' }).getAttribute('href')).toBe('/admin/settings');
  });
});
