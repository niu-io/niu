import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ProcurementTermsDialog } from '@/features/provider-business/ProcurementTermsDialog';
import SellingPolicyProposalBanner from '@/features/pricing/SellingPolicyProposalBanner';

vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    token: 'admin-token',
    workspaces: [
      { id: 'ws-2', organization_id: 'org-2', name: 'Beta Workspace', slug: 'beta-workspace' },
    ],
  }),
}));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.clear();
});

function jsonRes(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

describe('W1 / V1 / R1 commercial consent & waiver flows (.77/.78/.75)', () => {
  it('leaves inline waiver UNCHECKED by default, revokes consent on edit, and sends exact models on opt-in (.78 / W1 209–210)', async () => {
    localStorage.setItem('niu-dashboard-locale', 'en');
    const posts: Array<{ url: string; body: Record<string, unknown> }> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (url === '/api/v1/admin/providers/prov-1/terms' && method === 'GET') {
          return jsonRes({
            data: [],
            discovered_models: [
              {
                vendor_id: 'v-1',
                credential_version: 1,
                upstream_model: 'Qwen2.5-0.5B-Instruct',
                canonical_model_id: 'Qwen2.5-0.5B-Instruct',
                display_name: 'Qwen2.5-0.5B-Instruct',
                stage: 'awaiting_pricing',
                pricing_status: 'no_quote_endpoint',
              },
            ],
            enabled_keys: [{ vendor_id: 'v-1', credential_version: 1, credential_hint: '7K2P' }],
            platform_currency: 'USD',
          });
        }
        if (url === '/api/v1/admin/pricing/policies' && method === 'GET') {
          return jsonRes({
            data: [],
            proposals: [],
            workspaces: [
              {
                organization_id: 'org-1',
                organization_name: 'Org',
                project_id: 'ws-1',
                project_name: 'Default',
                project_slug: 'default',
              },
            ],
          });
        }
        if (url === '/api/v1/admin/providers/prov-1/terms/preview' && method === 'POST') {
          return jsonRes({
            data: {
              ready_to_authorize: true,
              basis_kind: 'internal_operating',
              currency: 'USD',
              fixed_prompt_per_million: '0',
              fixed_completion_per_million: '0',
              model_scope: { kind: 'models', models: ['Qwen2.5-0.5B-Instruct'] },
              missing_facts: [],
              covered_models: [{ canonical_model_id: 'Qwen2.5-0.5B-Instruct' }],
              selling_authorization_proposal: {
                required: true,
                recommended_scope_type: 'workspace',
                recommended_scope_kind: 'models',
                recommended_rule_kind: 'workspace_waiver',
                future_models_included: false,
                currency: 'USD',
                uncovered_models: ['Qwen2.5-0.5B-Instruct'],
                existing_prices_unchanged: true,
                workspaces: [
                  {
                    organization_id: 'org-1',
                    organization_name: 'Org',
                    project_id: 'ws-1',
                    project_name: 'Default',
                    project_slug: 'default',
                  },
                ],
              },
            },
          });
        }
        if (url === '/api/v1/admin/providers/prov-1/terms' && method === 'POST') {
          posts.push({ url, body: JSON.parse(String(init?.body)) });
          return jsonRes({ data: { id: 'term-1' }, reconcile_queued: true }, 201);
        }
        return jsonRes({ data: [] });
      }),
    );

    const user = userEvent.setup();
    const onClose = vi.fn();
    render(
      <MemoryRouter>
        <ProcurementTermsDialog
          open
          token="admin-token"
          providerId="prov-1"
          providerName="Local Qwen"
          onClose={onClose}
        />
      </MemoryRouter>,
    );

    const textarea = await screen.findByLabelText('Purchase agreement');
    await user.type(textarea, 'Self-hosted with zero fee');

    // Wait for debounced preview -> checkbox MUST be UNCHECKED by default and name Default + model + boundary!
    const consentBox = await screen.findByRole('checkbox', {
      name: /Allow Default to use this model without charge/,
    });
    expect(consentBox.getAttribute('aria-checked')).toBe('false');
    expect(
      screen.getByText(/Limited to Default and Qwen2\.5-0\.5B-Instruct \(\$0\.00\)\. Does not include other workspaces or future models\./),
    ).toBeTruthy();

    // Checking consent switches CTA to "Save and authorize waiver", then editing text revokes consent!
    await user.click(consentBox);
    expect(consentBox.getAttribute('aria-checked')).toBe('true');
    expect(screen.getByRole('button', { name: 'Save and authorize waiver' })).toBeTruthy();
    await user.type(textarea, '.');
    expect(consentBox.getAttribute('aria-checked')).toBe('false');
    expect(screen.getByRole('button', { name: 'Save purchase price' })).toBeTruthy();

    // Purchase-only submit MUST NOT include `selling_authorization`!
    await user.click(screen.getByRole('button', { name: 'Save purchase price' }));
    await waitFor(() => expect(posts).toHaveLength(1));
    expect(posts[0].body.selling_authorization).toBeUndefined();
  });

  it('rehydrates active workspace waivers after reload, exposes exact models scope, and provides direct Use link for entitled workspace (V1 200–206)', async () => {
    localStorage.setItem('niu-dashboard-locale', 'en');
    const createdPayloads: Array<Record<string, unknown>> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (url === '/api/v1/admin/pricing/policies' && method === 'GET') {
          return jsonRes({
            data: [
              {
                id: 'pol-ready',
                scope_type: 'workspace',
                organization_id: 'org-2',
                project_id: 'ws-2',
                project_name: 'Beta Workspace',
                project_slug: 'beta-workspace',
                model_scope: { kind: 'models', models: ['Qwen2.5-0.5B-Instruct'] },
                rule_kind: 'workspace_waiver',
                currency: 'USD',
                status: 'active',
                statement_summary: 'Beta Workspace waiver',
                authorized_at: '2026-12-14T18:00:00Z',
                effective_state: 'ready',
                covered_models: ['Qwen2.5-0.5B-Instruct'],
                callable_models: ['Qwen2.5-0.5B-Instruct'],
              },
            ],
            proposals: [
              {
                kind: 'workspace_waiver',
                scope_type: 'workspace',
                rule_kind: 'workspace_waiver',
                currency: 'USD',
                existing_prices_unchanged: true,
                models: [
                  {
                    provider_id: 'prov-2',
                    provider_name: 'Local B',
                    canonical_model_id: 'Qwen2.5-1.5B-Instruct',
                    display_name: 'Qwen2.5-1.5B-Instruct',
                  },
                ],
              },
            ],
            workspaces: [
              {
                organization_id: 'org-1',
                organization_name: 'Org 1',
                project_id: 'ws-1',
                project_name: 'Alpha Workspace',
                project_slug: 'alpha-workspace',
              },
              {
                organization_id: 'org-2',
                organization_name: 'Org 2',
                project_id: 'ws-2',
                project_name: 'Beta Workspace',
                project_slug: 'beta-workspace',
              },
            ],
          });
        }
        if (url === '/api/v1/admin/pricing/policies' && method === 'POST') {
          const payload = JSON.parse(String(init?.body));
          createdPayloads.push(payload);
          return jsonRes({ data: { id: 'pol-new', ...payload, status: 'active' } }, 201);
        }
        return jsonRes({ data: [] });
      }),
    );

    const onStateChange = vi.fn();
    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <SellingPolicyProposalBanner token="admin-token" onStateChange={onStateChange} />
      </MemoryRouter>,
    );

    // Rehydrated active waiver stays visible with direct Use link targeting Beta Workspace + exact model!
    expect(await screen.findByText('Beta Workspace · Active')).toBeTruthy();
    const useLink = screen.getByRole('link', { name: 'Use' });
    expect(useLink.getAttribute('href')).toBe(
      '/generations?new=1&model=Qwen2.5-0.5B-Instruct&workspace=beta-workspace',
    );
    expect(onStateChange).toHaveBeenCalledWith({
      hasActiveEntitlement: true,
      hasProposals: true,
    });

    // Multi-workspace proposal requires explicit workspace selection and sends exact `scope_kind: 'models'`.
    await user.click(screen.getByRole('button', { name: 'Choose workspace' }));
    const dialog = await screen.findByRole('dialog');
    const confirmBtn = within(dialog).getByRole('button', { name: 'Confirm waiver' }) as HTMLButtonElement;
    expect(confirmBtn.disabled).toBe(true);
    expect(within(dialog).getByText('Not included')).toBeTruthy();
    await user.click(within(dialog).getByRole('button', { name: 'Choose workspace' }));
    await user.click(screen.getByRole('menuitemradio', { name: 'Beta Workspace' }));
    expect(confirmBtn.disabled).toBe(false);
    await user.click(confirmBtn);

    await waitFor(() => expect(createdPayloads).toHaveLength(1));
    expect(createdPayloads[0]).toMatchObject({
      scope_type: 'workspace',
      workspace_id: 'ws-2',
      scope_kind: 'models',
      models: ['Qwen2.5-1.5B-Instruct'],
      rule_kind: 'workspace_waiver',
    });
  });

  it('AC1 .90 / AB1 .89 / AF1 .93: preserves persisted key_ordinal 2 after Key #1 is paused, shows inclusive end date, and sends guarded commit fields', async () => {
    const committed: Array<Record<string, unknown>> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = typeof input === 'string' ? input : input.toString();
        const method = (init?.method ?? 'GET').toUpperCase();
        if (url === '/api/v1/admin/providers/prov-ac1/terms' && method === 'GET') {
          return jsonRes({
            data: [],
            discovered_models: [
              {
                vendor_id: 'ven-k2',
                credential_version: 4,
                upstream_model: 'Qwen2.5-0.5B-Instruct',
                canonical_model_id: 'Qwen2.5-0.5B-Instruct',
                display_name: 'Qwen2.5 0.5B Instruct',
                stage: 'ready',
                pricing_status: 'verified',
              },
            ],
            keys: [
              {
                vendor_id: 'ven-k1',
                key_ordinal: 1,
                credential_version: 2,
                credential_hint: '•••• 7K2P',
                enabled: false,
                created_at: '2026-12-15T02:00:00.000Z',
              },
              {
                vendor_id: 'ven-k2',
                key_ordinal: 2,
                credential_version: 4,
                credential_hint: '•••• 7K2P',
                enabled: true,
                created_at: '2026-12-15T02:35:00.000Z',
              },
            ],
            enabled_keys: [
              {
                vendor_id: 'ven-k2',
                key_ordinal: 2,
                credential_version: 4,
                credential_hint: '•••• 7K2P',
                enabled: true,
                created_at: '2026-12-15T02:35:00.000Z',
              },
            ],
            platform_currency: 'USD',
          });
        }
        if (url === '/api/v1/admin/pricing/policies' && method === 'GET') {
          return jsonRes({ data: [], proposals: [], workspaces: [] });
        }
        if (url === '/api/v1/admin/providers/prov-ac1/terms/preview' && method === 'POST') {
          return jsonRes({
            data: {
              ready_to_authorize: true,
              reference_status: 'official_reference_pending_background',
              preview_digest: 'digest-abc-123',
              target_key: {
                vendor_id: 'ven-k2',
                key_ordinal: 2,
                credential_version: 4,
                credential_hint: '•••• 7K2P',
                enabled: true,
                created_at: '2026-12-15T02:35:00.000Z',
              },
              prior_active_term_version: 3,
              account_scope_key: 'vendor:ven-k2:rev:4',
              account_verified: false,
              scope_key: 'model:Qwen2.5-0.5B-Instruct',
              model_scope: { kind: 'models', models: ['Qwen2.5-0.5B-Instruct'] },
              basis_kind: 'discount_off_official',
              currency: 'USD',
              discount_bps: 8000,
              payable_bps_preview: 8000,
              fixed_prompt_rate_nanos: null,
              fixed_completion_rate_nanos: null,
              fixed_prompt_per_million: null,
              fixed_completion_per_million: null,
              pricing_mode: 'unspecified',
              source_timezone: 'UTC',
              effective_from: null,
              effective_local_date: null,
              effective_from_is_future: false,
              effective_until: '2027-02-01T00:00:00Z',
              effective_until_inclusive_local_date: '2027-01-31',
              readback: {
                payable_bps: 8000,
                payable_percent: '80',
                zhe_label_zh: '八折',
                example_base: '100',
                example_payable: '80',
                currency: 'USD',
                reference_lookup_status: 'official_reference_pending_background',
                effective_until: '2027-02-01T00:00:00Z',
                effective_until_inclusive_local_date: '2027-01-31',
                clarification_en: null,
                clarification_zh: null,
              },
              missing_facts: [],
              covered_models: [],
              selling_authorization_proposal: null,
            },
          });
        }
        if (url === '/api/v1/admin/providers/prov-ac1/terms' && method === 'POST') {
          const payload = JSON.parse(String(init?.body));
          committed.push(payload);
          return jsonRes({ data: { id: 'term-new' }, reconcile_queued: true }, 201);
        }
        return jsonRes({ data: [] });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <ProcurementTermsDialog
          open
          token="admin-token"
          providerId="prov-ac1"
          providerName="Local Qwen"
          targetVendorId="ven-k2"
          targetKeyOrdinal={2}
          targetKeyHint="•••• 7K2P"
          targetKeyCreatedAt="2026-12-15T02:35:00.000Z"
          targetCredentialVersion={4}
          existingAgreementLabel="Zero upstream fee"
          onClose={() => {}}
        />
      </MemoryRouter>,
    );

    // Persisted Key 2 MUST be shown (NEVER positional "Key 1" even though Key 1 is paused!)
    const heading = await screen.findByText(/Local Qwen · Key 2 · •••• 7K2P/);
    expect(heading).toBeTruthy();
    expect(screen.queryByText(/Key 1/)).toBeNull();

    const textarea = screen.getByLabelText('Purchase agreement');
    await user.type(textarea, '20% off official list through the end of next month');

    expect(await screen.findByText(/Applies through .*2027 \(inclusive\)/)).toBeTruthy();
    expect(screen.getByText(/At \$100 official list, purchase cost is \$80\./)).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Save purchase price' }));
    await waitFor(() => expect(committed).toHaveLength(1));
    expect(committed[0]).toMatchObject({
      vendor_id: 'ven-k2',
      effective_until: '2027-02-01T00:00:00Z',
      expected_preview_digest: 'digest-abc-123',
      expected_credential_version: 4,
      expected_prior_term_version: 3,
    });
  });
});
