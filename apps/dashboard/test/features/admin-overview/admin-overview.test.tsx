import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import AdminOverviewPage from '../../../app/features/admin-overview/page';
import type { DashboardContext } from '../../../app/shell/dashboard-context';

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

describe('AdminOverviewPage', () => {
  it('shows Google-first single primary onboarding when no Provider is connected yet', async () => {
    localStorage.setItem('niu-dashboard-locale', 'en');
    fixture.context = {
      token: 'admin-token',
      session: { kind: 'installation', operating_mode: 'resale', operator: null, permissions: { read: true, write: true, platform_admin: true } },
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

    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path === '/api/v1/admin/providers') return Response.json({ data: [] });
      if (path.startsWith('/api/v1/admin/providers/services')) {
        return Response.json({
          data: [
            {
              id: 'google',
              name: 'Google AI Studio',
              protocol: 'gemini',
              api_base: 'https://generativelanguage.googleapis.com/v1beta',
              website: 'https://aistudio.google.com/apikey',
              price_source: 'https://aistudio.google.com/docs/pricing.md',
              price_support: 'official_markdown',
              adapter_version: '1',
              capabilities: [],
              price_currency: 'USD',
            },
          ],
        });
      }
      if (path.startsWith('/api/v1/admin/overview')) {
        return Response.json({
          data: {
            timezone: 'UTC',
            today_requests: {
              total_requests: 0,
              direct_completed: 0,
              auto_failover: 0,
              not_executed: 0,
              pending_verification: 0,
              raw_attempts: 0,
            },
            recent_requests: [],
            pending_reconciliation_count: 0,
            missing_agreement_credentials: [],
            awaiting_official_pricing_credentials: [],
            active_onboarding_jobs: [],
          },
        });
      }
      if (path.startsWith('/api/v1/admin/incidents')) {
        return Response.json({ data: [], next_before: null, coverage: { request_observed: true, proactive_probe: 'not_configured' } });
      }
      if (path.startsWith('/api/v1/admin/registrations')) {
        return Response.json({ data: [], counts: { pending: 0, approved: 0, rejected: 0 }, next_cursor: null });
      }
      return Response.json({ data: [] });
    }));

    render(<MemoryRouter><AdminOverviewPage /></MemoryRouter>);

    expect(await screen.findByRole('button', { name: /Connect Google AI Studio/i })).toBeTruthy();
    expect(screen.queryByText('Internal use mode')).toBeNull();
  });

  it('shows today summary, operator decisions, truthful automatic status, and recent requests without trailing arrows', async () => {
    localStorage.setItem('niu-dashboard-locale', 'en');
    fixture.context = {
      token: 'admin-token',
      session: { kind: 'installation', operating_mode: 'resale', operator: null, permissions: { read: true, write: true, platform_admin: true } },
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

    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path === '/api/v1/admin/providers') {
        return Response.json({
          data: [
            { id: 'prov-1', slug: 'magnolia', name: 'Magnolia', api_keys: 1, enabled_api_keys: 1, models: 1, enabled_model_routes: 1, offers: 1, ready_offers: 1 },
          ],
        });
      }
      if (path.startsWith('/api/v1/admin/providers/services')) return Response.json({ data: [] });
      if (path.startsWith('/api/v1/admin/overview')) {
        return Response.json({
          data: {
            timezone: 'UTC',
            today_requests: {
              total_requests: 1,
              direct_completed: 1,
              auto_failover: 0,
              not_executed: 0,
              pending_verification: 0,
              raw_attempts: 1,
            },
            recent_requests: [
              {
                reference: 'run-1000',
                created_at: '2026-12-16T00:54:51Z',
                customer_name: 'Camellia',
                customer_slug: 'shan-cha',
                workspace_name: 'Default',
                workspace_slug: 'shan-cha',
                model_alias: 'openai/qwen3-local',
                provider_name: 'Magnolia',
                provider_slug: 'magnolia',
                attempt_count: 1,
                outcome: 'direct_completed',
                prompt_tokens: 41,
                completion_tokens: 7,
                customer_charge_nanos: '55000',
                customer_charge_currency: 'USD',
                provider_cost_nanos: '27500',
                provider_cost_currency: 'USD',
                settlement_certainty: 'verified',
              },
            ],
            pending_reconciliation_count: 0,
            missing_agreement_credentials: [
              {
                provider_id: 'prov-2',
                provider_slug: 'camellia',
                provider_name: 'Camellia Local',
                vendor_id: 'v-2',
                vendor_revision: 1,
                key_alias: 'Primary',
                short_label: 'K-01',
                key_last4: '0001',
                model_count: 1,
                models: ['openai/qwen3-local'],
              },
            ],
            awaiting_official_pricing_credentials: [],
            active_onboarding_jobs: [],
          },
        });
      }
      if (path.startsWith('/api/v1/admin/incidents')) {
        return Response.json({ data: [], next_before: null, coverage: { request_observed: true, proactive_probe: 'not_configured' } });
      }
      if (path.startsWith('/api/v1/admin/registrations')) {
        return Response.json({ data: [], counts: { pending: 2, approved: 1, rejected: 0 }, next_cursor: null });
      }
      return Response.json({ data: [] });
    }));

    render(<MemoryRouter><AdminOverviewPage /></MemoryRouter>);

    expect(await screen.findByText('openai/qwen3-local')).toBeTruthy();
    const logsLink = screen.getByRole('link', { name: 'View request logs' });
    expect(logsLink.getAttribute('href')).toBe('/admin/requests');
    expect(logsLink.querySelector('svg')).toBeNull();
    const evidenceLink = screen.getByRole('link', { name: 'Evidence' });
    expect(evidenceLink.getAttribute('href')).toBe('/admin/requests?ref=run-1000&workspace=shan-cha');
    expect(screen.getByText(/2 registration requests awaiting approval/)).toBeTruthy();
    // When missing agreements exist, never contradict by claiming all connected providers operate normally!
    expect(screen.queryByText(/All connected providers are operating normally/)).toBeNull();
  });
});
