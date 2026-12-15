// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import AdminOverviewPage from '../../../app/features/admin-overview/page';
import ProviderKeyDetailDialog from '../../../app/features/providers/components/ProviderKeyDetailDialog';
import { resolveKeyAgreementReadback } from '../../../app/features/provider-business/key-agreement-readback';
import type { ProviderProcurementTermsListResponse } from '../../../app/features/providers/api';

vi.mock('../../../app/shell/dashboard-context', () => ({
  useDashboardContext: () => ({ token: 'admin-tok' }),
}));

vi.mock('../../../app/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({
    currency: 'USD',
    billingMode: 'currency',
    ready: true,
    failed: false,
    reload: vi.fn(),
  }),
}));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  localStorage.clear();
});

const KEY_2 = {
  id: 'vendor-2',
  name: '星河云 · 7502',
  adapter: 'openai',
  api_base: 'https://api.example.com/v1',
  enabled: true,
  has_credential: true,
  key_ordinal: 2,
  credential_hint: '•••• ac19',
  credential_effective_revision: 1,
  created_at: '2026-12-15T00:10:00Z',
  last_used_at: '2026-12-15T00:50:00Z',
};

const KEY_3 = {
  id: 'vendor-3',
  name: '星河云 · 7502',
  adapter: 'openai',
  api_base: 'https://api.example.com/v1',
  enabled: true,
  has_credential: true,
  key_ordinal: 3,
  credential_hint: '•••• ac19',
  credential_effective_revision: 1,
  created_at: '2026-12-15T00:49:00Z',
  last_used_at: null,
};

function makeTermsResponse(params: { key3HasDiscount: boolean }): ProviderProcurementTermsListResponse {
  return {
    data: [
      {
        id: 'term-k2',
        provider_id: 'prov-1',
        account_scope_key: 'vendor:vendor-2:rev:1',
        account_verified: false,
        scope_key: 'model:qwen2.5-0.5b',
        version: 1,
        status: 'active',
        basis_kind: 'fixed_net_rate',
        currency: 'USD',
        discount_bps: null,
        fixed_prompt_rate: 0,
        fixed_completion_rate: 0,
        model_scope: { kind: 'models', models: ['qwen2.5-0.5b'] },
        pricing_mode: 'fixed_net_rate',
        effective_from: '2026-12-15T00:00:00Z',
        effective_until: null,
        source_timezone: 'Asia/Shanghai',
        clause_text: '免上游费',
        authorized_by_actor: 'admin',
        created_at: '2026-12-15T00:11:00Z',
      },
      ...(params.key3HasDiscount
        ? [
            {
              id: 'term-k3',
              provider_id: 'prov-1',
              account_scope_key: 'vendor:vendor-3:rev:1',
              account_verified: false,
              scope_key: 'model:qwen2.5-0.5b',
              version: 1,
              status: 'active',
              basis_kind: 'discount_off_official',
              currency: 'USD',
              discount_bps: 8000,
              fixed_prompt_rate: null,
              fixed_completion_rate: null,
              model_scope: { kind: 'models', models: ['qwen2.5-0.5b'] },
              pricing_mode: 'discount_off_official',
              effective_from: '2026-12-15T00:00:00Z',
              effective_until: null,
              source_timezone: 'Asia/Shanghai',
              clause_text: '官方价下浮20%',
              authorized_by_actor: 'admin',
              created_at: '2026-12-15T00:52:00Z',
            },
          ]
        : []),
    ],
    discovered_models: [
      {
        vendor_id: 'vendor-2',
        credential_version: 1,
        upstream_model: 'Qwen2.5 0.5B Instruct',
        canonical_model_id: 'qwen2.5-0.5b',
        display_name: 'Qwen2.5 0.5B Instruct',
        stage: 'ready',
        pricing_status: 'contract_applied',
        error_code: null,
        pricing_next_check_at: null,
      },
      {
        vendor_id: 'vendor-3',
        credential_version: 1,
        upstream_model: 'Qwen2.5 0.5B Instruct',
        canonical_model_id: 'qwen2.5-0.5b',
        display_name: 'Qwen2.5 0.5B Instruct',
        stage: 'awaiting_pricing',
        pricing_status: params.key3HasDiscount
          ? 'awaiting_official_reference'
          : 'terms_required',
        error_code: params.key3HasDiscount
          ? 'awaiting_official_reference_price'
          : 'procurement_terms_required',
        pricing_next_check_at: params.key3HasDiscount ? '2026-12-15T01:20:00Z' : null,
      },
    ],
    keys: [
      {
        vendor_id: 'vendor-2',
        key_ordinal: 2,
        credential_version: 1,
        credential_hint: '•••• ac19',
        enabled: true,
        created_at: '2026-12-15T00:10:00Z',
        account_scope_key: 'vendor:vendor-2:rev:1',
        account_verified: false,
      },
      {
        vendor_id: 'vendor-3',
        key_ordinal: 3,
        credential_version: 1,
        credential_hint: '•••• ac19',
        enabled: true,
        created_at: '2026-12-15T00:49:00Z',
        account_scope_key: 'vendor:vendor-3:rev:1',
        account_verified: false,
      },
    ],
    enabled_keys: [
      {
        vendor_id: 'vendor-2',
        key_ordinal: 2,
        credential_version: 1,
        credential_hint: '•••• ac19',
        enabled: true,
        created_at: '2026-12-15T00:10:00Z',
        account_scope_key: 'vendor:vendor-2:rev:1',
        account_verified: false,
      },
      {
        vendor_id: 'vendor-3',
        key_ordinal: 3,
        credential_version: 1,
        credential_hint: '•••• ac19',
        enabled: true,
        created_at: '2026-12-15T00:49:00Z',
        account_scope_key: 'vendor:vendor-3:rev:1',
        account_verified: false,
      },
    ],
    platform_currency: 'USD',
  };
}

describe('BV1 (.163, 448–449): In-place agreement save result and server-backed key detail readback', () => {
  it('448–449: saving an agreement from Overview replaces the task in place with server-backed result and opens identical Key Details reading back the saved discount', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    let savedOnServer = false;

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        if (url.includes('/api/v1/admin/incidents')) {
          return Response.json({ data: [] });
        }
        if (url.includes('/api/v1/admin/providers/prov-1/terms/preview')) {
          return Response.json({
            data: {
              ready_to_authorize: true,
              can_save_draft: true,
              unknown_cost_acknowledged: false,
              reference_status: 'official_reference_pending_background',
              preview_digest: 'digest-k3',
              target_key: {
                vendor_id: 'vendor-3',
                key_ordinal: 3,
                credential_version: 1,
                credential_hint: '•••• ac19',
                enabled: true,
                created_at: '2026-12-15T00:49:00Z',
              },
              prior_active_term_version: null,
              account_scope_key: 'vendor:vendor-3:rev:1',
              account_verified: false,
              scope_key: 'model:qwen2.5-0.5b',
              model_scope: { kind: 'models', models: ['qwen2.5-0.5b'] },
              basis_kind: 'discount_off_official',
              currency: 'USD',
              discount_bps: 8000,
              payable_bps_preview: 8000,
              fixed_prompt_rate_nanos: null,
              fixed_completion_rate_nanos: null,
              fixed_prompt_per_million: null,
              fixed_completion_per_million: null,
              pricing_mode: 'discount_off_official',
              source_timezone: 'Asia/Shanghai',
              readback: {
                payable_bps: 8000,
                payable_percent: '80',
                zhe_label_zh: '八折',
                example_base: '100',
                example_payable: '80',
                currency: 'USD',
              },
              missing_facts: [],
              covered_models: [],
              selling_authorization_proposal: null,
            },
          });
        }
        if (url.includes('/api/v1/admin/providers/prov-1/terms') && init?.method === 'POST') {
          savedOnServer = true;
          return Response.json(
            {
              data: makeTermsResponse({ key3HasDiscount: true }).data[1],
              reconcile_queued: true,
            },
            { status: 201 },
          );
        }
        if (url.includes('/api/v1/admin/providers/prov-1/terms')) {
          return Response.json(makeTermsResponse({ key3HasDiscount: savedOnServer }));
        }
        if (url.includes('/selling-policies')) {
          return Response.json({ data: [], workspaces: [] });
        }
        if (url.includes('/api/v1/admin/providers')) {
          return Response.json({
            data: [{ id: 'prov-1', slug: 'xinghe', name: '星河云 · 7502', keys: [KEY_2, KEY_3] }],
          });
        }
        if (url.includes('/api/v1/admin/models')) {
          return Response.json({
            data: [
              {
                canonical_model_id: 'qwen2.5-0.5b',
                display_name: 'Qwen2.5 0.5B Instruct',
                stage: 'ready',
                combined_stage: 'ready',
                ready_providers_globally: 1,
                sources: [
                  {
                    provider_id: 'prov-1',
                    provider_slug: 'xinghe',
                    provider_name: '星河云 · 7502',
                    vendor_id: 'vendor-2',
                    key_ordinal: 2,
                    credential_hint: '•••• ac19',
                    stage: 'ready',
                    pricing_status: 'contract_applied',
                    error_code: null,
                  },
                  {
                    provider_id: 'prov-1',
                    provider_slug: 'xinghe',
                    provider_name: '星河云 · 7502',
                    vendor_id: 'vendor-3',
                    key_ordinal: 3,
                    credential_hint: '•••• ac19',
                    stage: 'awaiting_pricing',
                    pricing_status: savedOnServer ? 'awaiting_official_reference' : 'terms_required',
                    error_code: savedOnServer
                      ? 'awaiting_official_reference_price'
                      : 'procurement_terms_required',
                  },
                ],
              },
            ],
          });
        }
        if (url.includes('/api/v1/admin/finance/position')) {
          return Response.json({
            data: [{ matched_attempts: '176', unresolved_attempts: '0', customer_charge_nanos: '10966500' }],
          });
        }
        if (url.includes('/api/v1/admin/pricing/standard-prices')) {
          return Response.json({ data: [], next_after: null });
        }
        if (url.includes('/api/v1/admin/configuration')) {
          return Response.json({ data: { payment_gateways: [] } });
        }
        if (url.includes('/api/v1/admin/payments/bank')) {
          return Response.json({ data: { details: null } });
        }
        if (url.includes('/api/v1/admin/registrations')) {
          return Response.json({ counts: { pending: 0 }, data: [] });
        }
        return Response.json({ data: [], next_after: null });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <AdminOverviewPage />
      </MemoryRouter>,
    );

    const addBtn = await screen.findByRole('button', { name: '补充采购约定' });
    await user.click(addBtn);

    const textarea = await screen.findByLabelText('采购约定');
    await user.type(textarea, '官方价下浮20%');
    const saveBtn = await screen.findByRole('button', { name: '保存采购价' });
    await waitFor(() => expect((saveBtn as HTMLButtonElement).disabled).toBe(false));
    await user.click(saveBtn);

    // 448: Task replaced in place with server-backed result card (matches 448-390light.png!)
    const resultCard = await screen.findByTestId('overview-agreement-saved-result');
    expect(resultCard.textContent).toContain('已保存采购约定 · 官方价八折');
    expect(resultCard.textContent).toContain('星河云 · 7502 · 密钥 3');
    expect(resultCard.textContent).toContain('等待官方报价，其他密钥仍在服务。');
    // Must NOT prompt again for the saved discount!
    expect(screen.queryByRole('button', { name: '补充采购约定' })).toBeNull();

    // 449: Clicking 查看详情 opens identical server-backed Key Details dialog (matches 449-390light.png!)
    const viewDetailsBtn = screen.getByRole('button', { name: '查看详情' });
    await user.click(viewDetailsBtn);

    const agreementRow = await screen.findByTestId('key-detail-agreement');
    expect(agreementRow.textContent).toContain('采购约定');
    expect(agreementRow.textContent).toContain('官方价八折 · Qwen2.5 0.5B Instruct');

    const waitingRow = screen.getByTestId('key-detail-awaiting-official-ref');
    expect(waitingRow.textContent).toContain('等待官方报价');
    expect(waitingRow.textContent).toContain('报价确认后自动接入，无需重复填写。');
  });

  it('449: strictly isolates same-suffix sibling keys and clears commercial agreement details if admin authorization is revoked (403)', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    const termsOnlyKey2 = makeTermsResponse({ key3HasDiscount: false });

    // Key 2 has 免上游费; Key 3 (identical suffix •••• ac19) MUST NOT borrow Key 2's agreement!
    const rbKey2 = resolveKeyAgreementReadback({
      termsResponse: termsOnlyKey2,
      vendorId: 'vendor-2',
      credentialVersion: 1,
      locale: 'zh-CN',
    });
    const rbKey3 = resolveKeyAgreementReadback({
      termsResponse: termsOnlyKey2,
      vendorId: 'vendor-3',
      credentialVersion: 1,
      locale: 'zh-CN',
    });
    expect(rbKey2.hasAgreement).toBe(true);
    expect(rbKey2.agreementShortTerm).toBe('免上游费');
    expect(rbKey3.hasAgreement).toBe(false);
    expect(rbKey3.readinessFact).toBe('missing_agreement');

    // On 403 unauthorized, ProviderKeyDetailDialog hides commercial terms cleanly!
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => Response.json({ error: { message: 'Forbidden' } }, { status: 403 })),
    );
    render(
      <MemoryRouter>
        <ProviderKeyDetailDialog
          open
          token="revoked-tok"
          providerId="prov-1"
          connection={KEY_3}
          siblings={[KEY_2, KEY_3]}
          providerName="星河云 · 7502"
          fallbackOrdinal={3}
          onClose={() => {}}
        />
      </MemoryRouter>,
    );
    await waitFor(() => expect(screen.queryByTestId('key-detail-agreement')).toBeNull());
    expect(screen.queryByTestId('key-detail-awaiting-official-ref')).toBeNull();
  });
});
