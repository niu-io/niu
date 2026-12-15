import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ProcurementTermsDialog } from '@/features/provider-business/ProcurementTermsDialog';
import AccountProcurementTermsSection from '@/features/provider-business/AccountProcurementTermsSection';
import ProviderKeyDetailDialog from '@/features/providers/components/ProviderKeyDetailDialog';
import {
  buildAgreementScopeSummary,
  hasCollidingKeySuffix,
  resolveScopedDiscoveredModels,
} from '@/features/provider-business/agreement-scope';
import type { ProviderConnection } from '@/features/providers/api';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.clear();
});

const THREE_KEYS_SAME_SUFFIX = [
  {
    vendor_id: 'vendor-1',
    key_ordinal: 1,
    credential_hint: '•••• 11ab',
    credential_version: 1,
    enabled: true,
    created_at: '2026-12-14T08:00:00Z',
    account_scope_key: 'vendor:vendor-1:rev:1',
  },
  {
    vendor_id: 'vendor-2',
    key_ordinal: 2,
    credential_hint: '•••• ac19',
    credential_version: 1,
    enabled: true,
    created_at: '2026-12-14T09:00:00Z',
    account_scope_key: 'vendor:vendor-2:rev:1',
  },
  {
    vendor_id: 'vendor-3',
    key_ordinal: 3,
    credential_hint: '•••• ac19',
    credential_version: 1,
    enabled: true,
    created_at: '2026-12-15T00:49:00Z',
    account_scope_key: 'vendor:vendor-3:rev:1',
  },
];

describe('BY1 (.166, 454–455): exact per-key deduplicated agreement scope and explicit examples', () => {
  it('filters strictly by (vendorId, credentialVersion) and deduplicates canonical models across three sibling keys', () => {
    const discovered = [
      {
        vendor_id: 'vendor-1',
        credential_version: 1,
        upstream_model: 'Qwen2.5-0.5B-Instruct',
        canonical_model_id: 'qwen2.5-0.5b-instruct',
        display_name: 'Qwen2.5 0.5B Instruct',
        stage: 'ready',
        pricing_status: 'existing_offer',
      },
      {
        vendor_id: 'vendor-2',
        credential_version: 1,
        upstream_model: 'Qwen2.5-0.5B-Instruct',
        canonical_model_id: 'qwen2.5-0.5b-instruct',
        display_name: 'Qwen2.5 0.5B Instruct',
        stage: 'ready',
        pricing_status: 'existing_offer',
      },
      {
        vendor_id: 'vendor-3',
        credential_version: 1,
        upstream_model: 'Qwen2.5-0.5B-Instruct',
        canonical_model_id: 'qwen2.5-0.5b-instruct',
        display_name: 'Qwen2.5 0.5B Instruct',
        stage: 'awaiting_pricing',
        pricing_status: 'terms_required',
      },
      {
        vendor_id: 'vendor-3',
        credential_version: 1,
        upstream_model: 'qwen/Qwen2.5-0.5B-Instruct',
        canonical_model_id: 'QWEN2.5-0.5B-INSTRUCT',
        display_name: 'Qwen2.5 0.5B Instruct',
        stage: 'awaiting_pricing',
        pricing_status: 'terms_required',
      },
      // Stale revision on vendor-3 MUST be excluded
      {
        vendor_id: 'vendor-3',
        credential_version: 0,
        upstream_model: 'old-model',
        canonical_model_id: 'old-model',
        display_name: 'Old Model',
        stage: 'awaiting_pricing',
        pricing_status: 'terms_required',
      },
    ];

    const scoped = resolveScopedDiscoveredModels({
      discoveredModels: discovered,
      vendorId: 'vendor-3',
      credentialVersion: 1,
      keys: THREE_KEYS_SAME_SUFFIX,
    });
    expect(scoped).toEqual([
      { canonicalModelId: 'qwen2.5-0.5b-instruct', displayName: 'Qwen2.5 0.5B Instruct' },
    ]);

    expect(hasCollidingKeySuffix('•••• ac19', THREE_KEYS_SAME_SUFFIX)).toBe(true);
    expect(hasCollidingKeySuffix('•••• 11ab', THREE_KEYS_SAME_SUFFIX)).toBe(false);
  });

  it('matches 454-390light.png: provider title, colliding key identity + added date, named single model (never unitless "3 个"), explicit ratio + example', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.includes('/selling-policies')) {
          return Response.json({ data: [], workspaces: [] });
        }
        if (url.includes('/terms/preview')) {
          return Response.json({
            data: {
              ready_to_authorize: true,
              reference_status: 'official_reference_pending_background',
              preview_digest: 'dig-1',
              target_key: THREE_KEYS_SAME_SUFFIX[2],
              account_scope_key: 'vendor:vendor-3:rev:1',
              account_verified: false,
              scope_key: 'model:qwen2.5-0.5b-instruct',
              model_scope: { kind: 'models', models: ['qwen2.5-0.5b-instruct'] },
              basis_kind: 'discount_off_official',
              currency: 'USD',
              discount_bps: 8000,
              payable_bps_preview: 8000,
              fixed_prompt_rate_nanos: null,
              fixed_completion_rate_nanos: null,
              fixed_prompt_per_million: null,
              fixed_completion_per_million: null,
              pricing_mode: 'floating',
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
              covered_models: [
                {
                  canonical_model_id: 'qwen2.5-0.5b-instruct',
                  upstream_model: 'Qwen2.5-0.5B-Instruct',
                  display_name: 'Qwen2.5 0.5B Instruct',
                  currency: 'USD',
                  procurement_prompt_per_million: null,
                  procurement_completion_per_million: null,
                  discount_bps: 8000,
                  existing_retail_preserved: true,
                },
              ],
            },
          });
        }
        return Response.json({
          data: [],
          keys: THREE_KEYS_SAME_SUFFIX,
          enabled_keys: THREE_KEYS_SAME_SUFFIX,
          discovered_models: [
            {
              vendor_id: 'vendor-1',
              credential_version: 1,
              upstream_model: 'Qwen2.5-0.5B-Instruct',
              canonical_model_id: 'qwen2.5-0.5b-instruct',
              display_name: 'Qwen2.5 0.5B Instruct',
              stage: 'ready',
              pricing_status: 'existing_offer',
            },
            {
              vendor_id: 'vendor-2',
              credential_version: 1,
              upstream_model: 'Qwen2.5-0.5B-Instruct',
              canonical_model_id: 'qwen2.5-0.5b-instruct',
              display_name: 'Qwen2.5 0.5B Instruct',
              stage: 'ready',
              pricing_status: 'existing_offer',
            },
            {
              vendor_id: 'vendor-3',
              credential_version: 1,
              upstream_model: 'Qwen2.5-0.5B-Instruct',
              canonical_model_id: 'qwen2.5-0.5b-instruct',
              display_name: 'Qwen2.5 0.5B Instruct',
              stage: 'awaiting_pricing',
              pricing_status: 'terms_required',
            },
          ],
          platform_currency: 'USD',
        });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <ProcurementTermsDialog
          open
          token="admin-tok"
          providerId="prov-1"
          providerName="星河云 · 7502"
          targetVendorId="vendor-3"
          targetKeyOrdinal={3}
          targetKeyHint="•••• ac19"
          targetKeyCreatedAt="2026-12-15T00:49:00Z"
          targetCredentialVersion={1}
          onClose={() => {}}
        />
      </MemoryRouter>,
    );

    // Provider name is the dialog title
    expect(screen.getByRole('heading', { name: '星河云 · 7502' })).toBeTruthy();

    // Key identity shown once; added timestamp shown because Key 2 and Key 3 share `ac19`
    await waitFor(() => {
      expect(screen.getByTestId('agreement-target-key').textContent).toBe('密钥 3 · •••• ac19');
      expect(screen.getByTestId('agreement-target-key-added').textContent).toContain('添加');
    });

    // Scope names the single canonical model — NEVER unitless "3 个"
    const scope = screen.getByTestId('agreement-scope-summary');
    expect(scope.textContent).toBe('适用于 Qwen2.5 0.5B Instruct');
    expect(document.body.textContent).not.toContain('3 个');

    // Type agreement -> ratio headline + explicitly labeled example ("例如，")
    const textarea = screen.getByLabelText('采购约定');
    await user.type(textarea, '官方价下浮20%');
    const ratio = await screen.findByTestId('agreement-ratio-preview');
    expect(ratio.textContent).toContain('按官方价的 80% 采购');
    expect(document.body.textContent).toContain('例如，官方价为 $100 时，采购价为 $80。');
    expect(screen.getByRole('button', { name: '保存约定' })).toBeTruthy();
  });

  it('matches 455-390light.png for multiple models, discloses long lists in place, and distinguishes broader contractual scope without showing unknown as 0', () => {
    const twoModels = buildAgreementScopeSummary({
      scopedModels: [
        { canonicalModelId: 'qwen2.5-0.5b-instruct', displayName: 'Qwen2.5 0.5B Instruct' },
        { canonicalModelId: 'qwen2.5-1.5b-instruct', displayName: 'Qwen2.5 1.5B Instruct' },
      ],
      locale: 'zh-CN',
    });
    expect(twoModels.headline).toBe('适用于 2 个模型');
    expect(twoModels.visibleNames).toEqual(['Qwen2.5 0.5B Instruct', 'Qwen2.5 1.5B Instruct']);
    expect(twoModels.hiddenNames).toEqual([]);

    const sixModels = buildAgreementScopeSummary({
      scopedModels: [
        { canonicalModelId: 'm1', displayName: 'Model 1' },
        { canonicalModelId: 'm2', displayName: 'Model 2' },
        { canonicalModelId: 'm3', displayName: 'Model 3' },
        { canonicalModelId: 'm4', displayName: 'Model 4' },
        { canonicalModelId: 'm5', displayName: 'Model 5' },
        { canonicalModelId: 'm6', displayName: 'Model 6' },
      ],
      locale: 'zh-CN',
    });
    expect(sixModels.headline).toBe('适用于 6 个模型');
    expect(sixModels.visibleNames).toEqual(['Model 1', 'Model 2', 'Model 3']);
    expect(sixModels.hiddenNames).toEqual(['Model 4', 'Model 5', 'Model 6']);

    const broaderUnknown = buildAgreementScopeSummary({
      modelScope: { kind: 'standard_text', exclude_models: ['gemini-2.5-pro'] },
      scopedModels: [],
      locale: 'zh-CN',
    });
    expect(broaderUnknown.headline).toBe('适用于 全部文本模型');
    expect(broaderUnknown.coverageLine).toBe('当前覆盖模型待确认');
    expect(broaderUnknown.coverageLine).not.toContain('0');
    expect(broaderUnknown.exclusionsLine).toBe('不含 gemini-2.5-pro');
  });

  it('reads back the exact deduplicated multi-model scope on Key Details after refresh', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    vi.stubGlobal(
      'fetch',
      vi.fn(async () =>
        Response.json({
          data: [
            {
              id: 'term-1',
              provider_id: 'prov-1',
              account_scope_key: 'vendor:vendor-3:rev:1',
              scope_key: 'models:abc',
              model_scope: {
                kind: 'models',
                models: ['qwen2.5-0.5b-instruct', 'qwen2.5-1.5b-instruct'],
              },
              basis_kind: 'discount_off_official',
              currency: 'USD',
              discount_bps: 8000,
              status: 'active',
              version: 1,
              effective_from: '2026-12-15T00:00:00Z',
              effective_until: null,
            },
          ],
          keys: THREE_KEYS_SAME_SUFFIX,
          enabled_keys: THREE_KEYS_SAME_SUFFIX,
          discovered_models: [
            {
              vendor_id: 'vendor-3',
              credential_version: 1,
              upstream_model: 'Qwen2.5-0.5B-Instruct',
              canonical_model_id: 'qwen2.5-0.5b-instruct',
              display_name: 'Qwen2.5 0.5B Instruct',
              stage: 'awaiting_pricing',
              pricing_status: 'awaiting_official_reference',
              pricing_next_check_at: '2026-12-15T01:55:00Z',
            },
            {
              vendor_id: 'vendor-3',
              credential_version: 1,
              upstream_model: 'Qwen2.5-1.5B-Instruct',
              canonical_model_id: 'qwen2.5-1.5b-instruct',
              display_name: 'Qwen2.5 1.5B Instruct',
              stage: 'awaiting_pricing',
              pricing_status: 'awaiting_official_reference',
              pricing_next_check_at: '2026-12-15T01:55:00Z',
            },
          ],
          platform_currency: 'USD',
        }),
      ),
    );

    const conn: ProviderConnection = {
      id: 'vendor-3',
      name: 'Key 3',
      adapter: 'openai',
      api_base: 'http://127.0.0.1:8080/v1',
      enabled: true,
      has_credential: true,
      key_ordinal: 3,
      credential_hint: '•••• ac19',
      credential_effective_revision: 1,
      verification_status: 'verified',
      created_at: '2026-12-15T00:49:00Z',
    };

    render(
      <MemoryRouter>
        <ProviderKeyDetailDialog
          open
          token="admin-tok"
          providerId="prov-1"
          connection={conn}
          siblings={[conn]}
          providerName="星河云 · 7502"
          onClose={() => {}}
        />
      </MemoryRouter>,
    );

    const agreementBlock = await screen.findByTestId('key-detail-agreement');
    expect(agreementBlock.textContent).toContain('官方价八折 · 2 个模型');
    expect(agreementBlock.textContent).toContain('Qwen2.5 0.5B Instruct、Qwen2.5 1.5B Instruct');
  });

  it('removes the missing-price alert banner on provider usage page once Key 3 has an active discount awaiting official reference (.85/.163)', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.includes('/pricing/policies')) {
          return Response.json({ data: [], proposals: [], workspaces: [] });
        }
        return Response.json({
          data: [
            {
              id: 'term-k3',
              provider_id: 'prov-1',
              account_scope_key: 'vendor:vendor-3:rev:1',
              scope_key: 'model:qwen2.5-0.5b-instruct',
              model_scope: { kind: 'models', models: ['qwen2.5-0.5b-instruct'] },
              basis_kind: 'discount_off_official',
              currency: 'USD',
              discount_bps: 8000,
              status: 'active',
              version: 1,
              effective_from: '2026-12-15T00:00:00Z',
              effective_until: null,
              source_timezone: 'Asia/Shanghai',
              parsed_summary: { reference_status: 'official_reference_pending_background' },
            },
          ],
          keys: THREE_KEYS_SAME_SUFFIX,
          enabled_keys: THREE_KEYS_SAME_SUFFIX,
          discovered_models: [
            {
              vendor_id: 'vendor-1',
              credential_version: 1,
              upstream_model: 'Qwen2.5-0.5B-Instruct',
              canonical_model_id: 'qwen2.5-0.5b-instruct',
              display_name: 'Qwen2.5 0.5B Instruct',
              stage: 'ready',
              pricing_status: 'existing_offer',
            },
            {
              vendor_id: 'vendor-2',
              credential_version: 1,
              upstream_model: 'Qwen2.5-0.5B-Instruct',
              canonical_model_id: 'qwen2.5-0.5b-instruct',
              display_name: 'Qwen2.5 0.5B Instruct',
              stage: 'ready',
              pricing_status: 'existing_offer',
            },
            {
              vendor_id: 'vendor-3',
              credential_version: 1,
              upstream_model: 'Qwen2.5-0.5B-Instruct',
              canonical_model_id: 'qwen2.5-0.5b-instruct',
              display_name: 'Qwen2.5 0.5B Instruct',
              stage: 'awaiting_pricing',
              pricing_status: 'awaiting_official_reference',
              error_code: 'awaiting_official_reference_price',
              pricing_checked_at: '2026-12-15T01:53:00Z',
              pricing_next_check_at: '2026-12-15T01:58:00Z',
              pricing_attempt_count: 2,
            },
          ],
          platform_currency: 'USD',
        });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <div>
          <AccountProcurementTermsSection
            token="admin-tok"
            providerId="prov-1"
            providerSlugOrId="xinghe-7502"
            providerName="星河云 · 7502"
            sectionPart="alerts"
          />
          <AccountProcurementTermsSection
            token="admin-tok"
            providerId="prov-1"
            providerSlugOrId="xinghe-7502"
            providerName="星河云 · 7502"
            sectionPart="agreements"
          />
        </div>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(document.body.textContent).toContain('官方价八折');
      expect(document.body.textContent).toContain('等待官方报价');
    });
    expect(document.body.textContent).not.toContain('新增模型待补充采购价');
    expect(document.body.textContent).not.toContain('缺少采购价');

    // BZ1 (457): Click "查看约定" -> opens single-level view dialog with durable check times
    // and in-place "修改约定" transition (never nested dialogs).
    await user.click(screen.getByRole('button', { name: '查看约定' }));
    const viewCard = await screen.findByTestId('agreement-view-card');
    expect(viewCard.textContent).toContain('官方价八折');
    expect(viewCard.textContent).toContain('Qwen2.5 0.5B Instruct');
    expect(viewCard.textContent).toContain('等待官方报价');
    expect(viewCard.textContent).toContain('报价确认后自动核算，其他密钥仍在服务。');
    expect(screen.getByTestId('agreement-view-check-times').textContent).toContain('上次核对');

    // Clicking "修改约定" switches this SAME dialog in place to edit mode
    await user.click(screen.getByRole('button', { name: '修改约定' }));
    expect(await screen.findByLabelText('采购约定')).toBeTruthy();
  });
});
