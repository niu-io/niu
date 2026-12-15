// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router';
import ProviderConfigurationPage from '../../../app/features/provider-business/ProviderConfigurationPage';
import IncidentNotice from '../../../app/features/incidents/IncidentNotice';
import ProviderKeyRow from '../../../app/features/providers/components/ProviderKeyRow';
import type { ProviderConnection } from '../../../app/features/providers/api';

vi.mock('../../../app/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    token: 'admin-tok',
    session: {
      kind: 'installation',
      permissions: { platform_admin: true, manage_operators: true },
    },
    providerDirectory: [{ id: 'prov-1', slug: 'xinghe', name: '星河云' }],
    organization: { id: 'org-1', name: 'Platform' },
  }),
}));

vi.mock('../../../app/shell/ConnectGate', () => ({
  default: ({ children }: { children: (arg: unknown) => unknown }) =>
    children({
      token: 'admin-tok',
      session: {
        kind: 'installation',
        permissions: { platform_admin: true, manage_operators: true },
      },
      refreshWorkspace: vi.fn(),
    }),
}));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  localStorage.clear();
});

const KEY_1_ISOLATED: ProviderConnection = {
  id: 'vendor-1',
  name: '星河云',
  adapter: 'openai',
  api_base: 'https://api.example.com/v1',
  enabled: true,
  has_credential: true,
  revision: 2,
  key_ordinal: 1,
  credential_hint: '•••• zzJQ',
  credential_effective_revision: 1,
  cooling_down: true,
  requires_recovery_evidence: true,
  isolation_cause: 'authentication_rejected',
  revalidation_next_check_at: '2099-12-15T01:27:00Z',
  revalidation_checking: false,
  created_at: '2026-12-15T00:00:00Z',
  last_used_at: '2026-12-15T00:40:00Z',
};

const KEY_1_RECOVERED: ProviderConnection = {
  ...KEY_1_ISOLATED,
  cooling_down: false,
  requires_recovery_evidence: false,
  isolation_cause: null,
  revalidation_next_check_at: null,
  last_revalidation_at: '2026-12-15T01:27:19Z',
  last_revalidation_outcome: 'recovered',
};

const KEY_2_SERVING: ProviderConnection = {
  id: 'vendor-2',
  name: '星河云',
  adapter: 'openai',
  api_base: 'https://api.example.com/v1',
  enabled: true,
  has_credential: true,
  revision: 1,
  key_ordinal: 2,
  credential_hint: '•••• ac19',
  credential_effective_revision: 1,
  cooling_down: false,
  created_at: '2026-12-15T00:17:00Z',
  last_used_at: '2026-12-15T00:50:00Z',
};

const KEY_3_UNPRICED: ProviderConnection = {
  id: 'vendor-3',
  name: '星河云',
  adapter: 'openai',
  api_base: 'https://api.example.com/v1',
  enabled: true,
  has_credential: true,
  revision: 1,
  key_ordinal: 3,
  credential_hint: '•••• ac19',
  credential_effective_revision: 1,
  cooling_down: false,
  created_at: '2026-12-15T00:49:00Z',
  last_used_at: null,
};

describe('BX1 (.165, 452–453): Separate request recovery from credential recovery', () => {
  it('452: renders ONE provider takeover card with exact same-request charge, zero conflicting alert/recovery banners, single model count, and hides manual Replace during auto re-check', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.includes('/api/v1/admin/incidents')) {
          return Response.json({
            data: [
              {
                reference: 'incident-42',
                connection_name: '星河云',
                model: 'Qwen2.5 0.5B Instruct',
                cause: 'authentication_rejected',
                status: 'active',
                first_observed_at: '2026-12-15T01:26:39Z',
                last_observed_at: '2026-12-15T01:26:39Z',
                recovered_at: null,
                observations: '1',
                provider: { name: '星河云', slug: 'xinghe' },
                vendor_id: 'vendor-1',
                notifications: {
                  state: 'delivered',
                  workspaces: 1,
                  delivered: 1,
                  failed: 0,
                  cancelled: 0,
                  queued: 0,
                  sending: 0,
                  not_configured: 0,
                  authority_inactive: 0,
                },
                revalidation: {
                  state: 'scheduled',
                  next_check_at: '2099-12-15T01:27:00Z',
                },
                operation_impact: {
                  total_requests: 1,
                  direct_succeeded: 0,
                  switched_succeeded: 1,
                  incomplete_requests: 0,
                  actual_charges_count: 1,
                  actual_charges_nanos: '54000',
                  actual_charges_currency: 'USD',
                  outstanding_hold_nanos: '0',
                  workspace_names: ['Default'],
                  operations: [
                    {
                      operation_id: 'op-1',
                      occurred_at: '2026-12-15T01:26:39Z',
                      workspace_name: 'Default',
                      outcome: 'switched_succeeded',
                      failed_leg: { provider_name: '星河云', key_ordinal: 1 },
                      succeeded_leg: { provider_name: '星河云', key_ordinal: 2 },
                      charge_count: 1,
                      charge_nanos: '54000',
                      charge_currency: 'USD',
                      outstanding_hold_nanos: '0',
                    },
                  ],
                },
              },
            ],
            next_before: null,
            coverage: { request_observed: true, proactive_probe: 'not_configured' },
          });
        }
        if (url.includes('/api/v1/admin/providers/connections')) {
          return Response.json({ data: [KEY_1_ISOLATED, KEY_2_SERVING, KEY_3_UNPRICED] });
        }
        if (url.includes('/api/v1/admin/providers/presets')) {
          return Response.json({ data: [] });
        }
        if (url.includes('/api/v1/admin/providers')) {
          return Response.json({
            data: [
              {
                id: 'prov-1',
                slug: 'xinghe',
                name: '星河云',
                ready_models: 1,
                recovering_models: 0,
                keys: [KEY_1_ISOLATED, KEY_2_SERVING, KEY_3_UNPRICED],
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
                  receipts: [
                    {
                      vendor_id: 'vendor-1',
                      enabled: true,
                      verification_status: 'verified',
                      ready_models: 1,
                      awaiting_pricing_models: 0,
                      status: 'succeeded_nonempty',
                      discovered_count: 1,
                      error_code: null,
                      http_status: 200,
                      last_attempt_at: null,
                      last_completed_at: null,
                      next_check_at: null,
                    },
                    {
                      vendor_id: 'vendor-2',
                      enabled: true,
                      verification_status: 'verified',
                      ready_models: 1,
                      awaiting_pricing_models: 0,
                      status: 'succeeded_nonempty',
                      discovered_count: 1,
                      error_code: null,
                      http_status: 200,
                      last_attempt_at: null,
                      last_completed_at: null,
                      next_check_at: null,
                    },
                    {
                      vendor_id: 'vendor-3',
                      enabled: true,
                      verification_status: 'verified',
                      ready_models: 0,
                      awaiting_pricing_models: 1,
                      status: 'succeeded_nonempty',
                      discovered_count: 1,
                      error_code: null,
                      http_status: 200,
                      last_attempt_at: null,
                      last_completed_at: null,
                      next_check_at: null,
                    },
                  ],
                },
                latest_settled_billing_event: {
                  model_alias: 'Qwen2.5 0.5B Instruct',
                  workspace_name: 'Default',
                  attempt_reference: 'req-1',
                  prompt_tokens: 42,
                  completion_tokens: 6,
                  occurred_at: '2026-12-15T01:26:39Z',
                  amount_nanos: '54000',
                  currency: 'USD',
                  waived: false,
                },
              },
            ],
          });
        }
        return Response.json({ data: [] });
      }),
    );

    render(
      <MemoryRouter initialEntries={['/admin/providers/xinghe']}>
        <Routes>
          <Route
            path="/admin/providers/:providerId"
            element={
              <>
                <IncidentNotice token="admin-tok" />
                <ProviderConfigurationPage resolvedProviderId="prov-1" />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    // 452: Single provider takeover outcome card with exact same-request charge and record link
    const outcome = await screen.findByTestId('provider-active-incident-outcome');
    expect(outcome.textContent).toContain('其他来源已接手');
    expect(outcome.textContent).toContain('请求已完成 · 只扣一次 $0.000054');
    const recordLink = screen.getByRole('link', { name: '查看记录' });
    expect(recordLink.getAttribute('href')).toBe('/admin/incidents?incident=incident-42');

    // MUST NOT show contradictory banners ("上游连接需要处理", "2 把密钥已恢复", "1 个恢复中")
    expect(document.body.textContent).not.toContain('上游连接需要处理');
    expect(document.body.textContent).not.toContain('已恢复');
    expect(document.body.textContent).not.toContain('恢复中');
    expect(document.body.textContent).toContain('1 个模型可用');

    // Key 3's unrelated missing agreement remains visible and untouched
    expect(screen.getByRole('button', { name: '补充约定' })).toBeTruthy();

    // Key 1 auto-recheck row MUST NOT expose a manual inline Replace button (kept inside More `···`)
    const key1Row = document.querySelector('[data-connection-id="vendor-1"]') as HTMLElement;
    expect(key1Row.textContent).toContain('验证未通过');
    expect(key1Row.textContent).toContain('自动复查');
    expect(key1Row.querySelector('button')?.textContent).toContain('密钥 1');
    const key1Buttons = Array.from(key1Row.querySelectorAll('button')).map(b => b.textContent);
    expect(key1Buttons).not.toContain('替换');
  });

  it('453: retires the takeover card once current-credential verification resolves Key 1 and shows per-key verification timestamp separately from last use', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.includes('/api/v1/admin/incidents')) {
          return Response.json({
            data: [],
            next_before: null,
            coverage: { request_observed: true, proactive_probe: 'not_configured' },
          });
        }
        if (url.includes('/api/v1/admin/providers/connections')) {
          return Response.json({ data: [KEY_1_RECOVERED, KEY_2_SERVING, KEY_3_UNPRICED] });
        }
        if (url.includes('/api/v1/admin/providers/presets')) {
          return Response.json({ data: [] });
        }
        if (url.includes('/api/v1/admin/providers')) {
          return Response.json({
            data: [
              {
                id: 'prov-1',
                slug: 'xinghe',
                name: '星河云',
                ready_models: 1,
                recovering_models: 0,
                keys: [KEY_1_RECOVERED, KEY_2_SERVING, KEY_3_UNPRICED],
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
                  receipts: [],
                },
              },
            ],
          });
        }
        return Response.json({ data: [] });
      }),
    );

    render(
      <MemoryRouter initialEntries={['/admin/providers/xinghe']}>
        <Routes>
          <Route
            path="/admin/providers/:providerId"
            element={<ProviderConfigurationPage resolvedProviderId="prov-1" />}
          />
        </Routes>
      </MemoryRouter>,
    );

    // Takeover card MUST be retired once Key 1 verification passes
    await screen.findByText('1 个模型可用');
    expect(screen.queryByTestId('provider-active-incident-outcome')).toBeNull();
    expect(document.body.textContent).not.toContain('其他来源已接手');

    // Key 1 row shows per-key verification timestamp ("复查通过 · 可用") + restores direct Replace button
    const key1Row = document.querySelector('[data-connection-id="vendor-1"]') as HTMLElement;
    expect(key1Row.textContent).toContain('复查通过 · 可用');
    const key1Buttons = Array.from(key1Row.querySelectorAll('button')).map(b => b.textContent);
    expect(key1Buttons).toContain('替换');
  });

  it('452: renders ProviderKeyRow cleanly in English without conflating serving and recovered', () => {
    localStorage.setItem('niu-dashboard-locale', 'en');
    render(
      <MemoryRouter>
        <ul>
          <ProviderKeyRow
            connection={KEY_1_RECOVERED}
            siblings={[KEY_1_RECOVERED, KEY_2_SERVING]}
            providerName="Xinghe"
            fallbackOrdinal={1}
            onReplace={() => {}}
            onPause={() => {}}
            onResume={() => {}}
          />
        </ul>
      </MemoryRouter>,
    );
    expect(document.body.textContent).toContain('re-check passed · Available');
  });
});
