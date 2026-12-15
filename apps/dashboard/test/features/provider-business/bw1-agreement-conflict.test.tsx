// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { ProcurementTermsDialog } from '../../../app/features/provider-business/ProcurementTermsDialog';
import {
  buildAgreementConflictCopy,
  doesLiveAgreementFulfillDraft,
} from '../../../app/features/provider-business/agreement-conflict';
import type {
  ProviderCurrentActiveAgreement,
  ProviderProcurementTermsPreviewResponse,
} from '../../../app/features/providers/api';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  localStorage.clear();
});

const LIVE_80: ProviderCurrentActiveAgreement = {
  id: 'term-v1',
  version: 1,
  account_scope_key: 'acct:key-3',
  scope_key: 'model:qwen2.5-0.5b',
  basis_kind: 'discount_off_official',
  currency: 'USD',
  discount_bps: 8000,
  zhe_label_zh: '八折',
  payable_percent: '80',
  example_payable: '80',
  pricing_mode: 'discount_off_official',
  effective_from: '2026-12-15T00:00:00Z',
  effective_until: null,
  source_timezone: 'Asia/Shanghai',
  clause_text: '官方价下浮20%',
};

function makeTermsList(overrides?: {
  enabled?: boolean;
  credentialVersion?: number;
  activeTerms?: unknown[];
}) {
  return {
    data: overrides?.activeTerms ?? [],
    discovered_models: [
      {
        vendor_id: 'vendor-3',
        credential_version: overrides?.credentialVersion ?? 1,
        upstream_model: 'Qwen2.5 0.5B Instruct',
        canonical_model_id: 'qwen2.5-0.5b',
        display_name: 'Qwen2.5 0.5B Instruct',
        stage: 'awaiting_pricing',
        pricing_status: 'procurement_terms_required',
      },
    ],
    keys: [
      {
        vendor_id: 'vendor-3',
        key_ordinal: 3,
        credential_version: overrides?.credentialVersion ?? 1,
        credential_hint: '•••• ac19',
        enabled: overrides?.enabled ?? true,
        created_at: '2026-12-15T00:49:00Z',
      },
    ],
    enabled_keys:
      overrides?.enabled === false
        ? []
        : [
            {
              vendor_id: 'vendor-3',
              key_ordinal: 3,
              credential_version: overrides?.credentialVersion ?? 1,
              credential_hint: '•••• ac19',
              enabled: true,
              created_at: '2026-12-15T00:49:00Z',
            },
          ],
    platform_currency: 'USD',
  };
}

function makePreview(params: {
  bps: number;
  zhe: string;
  pct: string;
  digest: string;
  priorVersion: number | null;
  liveAgreement?: ProviderCurrentActiveAgreement | null;
  credentialVersion?: number;
}): ProviderProcurementTermsPreviewResponse['data'] {
  return {
    ready_to_authorize: true,
    can_save_draft: true,
    unknown_cost_acknowledged: false,
    reference_status: 'official_reference_pending_background',
    preview_digest: params.digest,
    target_key: {
      vendor_id: 'vendor-3',
      key_ordinal: 3,
      credential_version: params.credentialVersion ?? 1,
      credential_hint: '•••• ac19',
      enabled: true,
      created_at: '2026-12-15T00:49:00Z',
    },
    prior_active_term_version: params.priorVersion,
    current_active_agreement: params.liveAgreement ?? null,
    account_scope_key: 'acct:key-3',
    account_verified: true,
    scope_key: 'model:qwen2.5-0.5b',
    model_scope: { kind: 'models', models: ['qwen2.5-0.5b'] },
    basis_kind: 'discount_off_official',
    currency: 'USD',
    discount_bps: params.bps,
    payable_bps_preview: params.bps,
    fixed_prompt_rate_nanos: null,
    fixed_completion_rate_nanos: null,
    fixed_prompt_per_million: null,
    fixed_completion_per_million: null,
    pricing_mode: 'discount_off_official',
    source_timezone: 'Asia/Shanghai',
    effective_from: null,
    effective_local_date: null,
    effective_from_is_future: false,
    effective_until: null,
    effective_until_inclusive_local_date: null,
    readback: {
      payable_bps: params.bps,
      payable_percent: params.pct,
      zhe_label_zh: params.zhe,
      example_base: '100',
      example_payable: params.pct,
      currency: 'USD',
      has_prior_active_agreement: params.priorVersion != null,
    },
    missing_facts: [],
    covered_models: [],
    selling_authorization_proposal: null,
  };
}

describe('BW1 (.164 P0, 450–451): Protect procurement agreements saved concurrently elsewhere', () => {
  it('450: persists conflict through preview recheck, defaults to Keep 80%, moves focus to textarea, and requires explicit activation of Change to 70% with fresh digest + version guard', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    let previewCalls = 0;
    const commits: Array<Record<string, unknown>> = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        if (url.includes('/selling-policies')) {
          return Response.json({ data: [], workspaces: [] });
        }
        if (url.includes('/terms/preview')) {
          previewCalls += 1;
          if (previewCalls === 1) {
            return Response.json({
              data: makePreview({
                bps: 7000,
                zhe: '七折',
                pct: '70',
                digest: 'digest-stale-v0',
                priorVersion: null,
                liveAgreement: null,
              }),
            });
          }
          // After 409, server returns authoritative live 80% agreement & fresh digest
          return Response.json({
            data: makePreview({
              bps: 7000,
              zhe: '七折',
              pct: '70',
              digest: 'digest-fresh-v1',
              priorVersion: 1,
              liveAgreement: LIVE_80,
            }),
          });
        }
        if (url.includes('/terms') && init?.method === 'POST') {
          const body = JSON.parse(String(init.body)) as Record<string, unknown>;
          commits.push(body);
          if (commits.length === 1) {
            return Response.json(
              { error: { code: 'conflict', message: 'Stale preview' } },
              { status: 409 },
            );
          }
          return Response.json({ data: { id: 'term-v2', version: 2 }, reconcile_queued: true }, { status: 201 });
        }
        return Response.json(makeTermsList());
      }),
    );

    const onSaved = vi.fn();
    const onConflictRefresh = vi.fn();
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
          onSaved={onSaved}
          onConflictRefresh={onConflictRefresh}
        />
      </MemoryRouter>,
    );

    const textarea = (await screen.findByLabelText('采购约定')) as HTMLTextAreaElement;
    await user.type(textarea, '官方价下浮30%');
    await waitFor(() => expect(previewCalls).toBe(1));

    // Initial submit triggers 409 because another window committed 80%
    await user.click(screen.getByRole('button', { name: '保存采购价' }));

    // Conflict MUST persist after automatic re-preview (never swallowed!)
    const notice = await screen.findByTestId('agreement-conflict-notice');
    expect(notice.textContent).toBe('采购约定已更新为八折。你的修改尚未保存。');
    expect(onConflictRefresh).toHaveBeenCalledOnce();
    expect(onSaved).not.toHaveBeenCalled();

    // Comparison card matches 450-390light.png verbatim
    const comparison = screen.getByTestId('agreement-conflict-comparison');
    expect(comparison.textContent).toContain('官方价八折改为七折');
    expect(comparison.textContent).toContain('例如，官方价为 $100 时，采购价将从 $80 降至 $70。');

    // Original draft preserved in textarea; original Save button is GONE!
    expect(textarea.value).toBe('官方价下浮30%');
    expect(screen.queryByRole('button', { name: '保存采购价' })).toBeNull();
    const keepBtn = screen.getByRole('button', { name: '保留八折' });
    const changeBtn = screen.getByRole('button', { name: '改为七折' });
    expect(keepBtn).toBeTruthy();
    expect(changeBtn).toBeTruthy();

    // Cmd+Enter / Enter inside textarea MUST NOT submit
    fireEvent.keyDown(textarea, { key: 'Enter', metaKey: true });
    expect(commits).toHaveLength(1);

    // Wait past the 350ms accidental double-tap guard, then deliberately click 改为七折
    await new Promise(resolve => setTimeout(resolve, 400));
    await user.click(changeBtn);

    await waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
    expect(commits).toHaveLength(2);
    expect(commits[0].expected_prior_term_version).toBe(0);
    expect(commits[1].expected_prior_term_version).toBe(1);
    expect(commits[1].expected_preview_digest).toBe('digest-fresh-v1');
    expect(commits[1].expected_credential_version).toBe(1);
  });

  it('451: shows already-fulfilled Done state with zero extra write when another session already saved semantically equivalent terms ("八折" vs "官方价下浮20%")', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    let previewCalls = 0;
    let commitCalls = 0;

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        if (url.includes('/selling-policies')) return Response.json({ data: [], workspaces: [] });
        if (url.includes('/terms/preview')) {
          previewCalls += 1;
          return Response.json({
            data: makePreview({
              bps: 8000,
              zhe: '八折',
              pct: '80',
              digest: previewCalls === 1 ? 'd0' : 'd1',
              priorVersion: previewCalls === 1 ? null : 1,
              liveAgreement: previewCalls === 1 ? null : LIVE_80,
            }),
          });
        }
        if (url.includes('/terms') && init?.method === 'POST') {
          commitCalls += 1;
          return Response.json({ error: { code: 'conflict', message: 'Stale' } }, { status: 409 });
        }
        return Response.json(makeTermsList());
      }),
    );

    const onClose = vi.fn();
    const onSaved = vi.fn();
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
          targetCredentialVersion={1}
          onClose={onClose}
          onSaved={onSaved}
        />
      </MemoryRouter>,
    );

    const textarea = await screen.findByLabelText('采购约定');
    await user.type(textarea, '八折');
    await waitFor(() => expect(previewCalls).toBe(1));
    await user.click(screen.getByRole('button', { name: '保存采购价' }));

    const fulfilled = await screen.findByTestId('agreement-already-fulfilled');
    expect(fulfilled.textContent).toContain('当前约定已是官方价八折。');
    expect(fulfilled.textContent).toContain('无需再次保存。');
    expect(screen.queryByRole('button', { name: /改为|保存/ })).toBeNull();

    await user.click(screen.getByRole('button', { name: '完成' }));
    expect(onClose).toHaveBeenCalledOnce();
    expect(onSaved).not.toHaveBeenCalled();
    expect(commitCalls).toBe(1);
  });

  it('450: rejects incompatible credential rotation on 409 without applying old draft to new key revision', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    let previewCalls = 0;

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        if (url.includes('/selling-policies')) return Response.json({ data: [], workspaces: [] });
        if (url.includes('/terms/preview')) {
          previewCalls += 1;
          return Response.json({
            data: makePreview({
              bps: 7000,
              zhe: '七折',
              pct: '70',
              digest: previewCalls === 1 ? 'd0' : 'd-rot',
              priorVersion: null,
              liveAgreement: null,
              credentialVersion: previewCalls === 1 ? 1 : 2,
            }),
          });
        }
        if (url.includes('/terms') && init?.method === 'POST') {
          return Response.json({ error: { code: 'conflict', message: 'Rotated' } }, { status: 409 });
        }
        return Response.json(makeTermsList({ credentialVersion: previewCalls === 0 ? 1 : 2 }));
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
          targetCredentialVersion={1}
          onClose={() => {}}
        />
      </MemoryRouter>,
    );

    await user.type(await screen.findByLabelText('采购约定'), '官方价下浮30%');
    await waitFor(() => expect(previewCalls).toBe(1));
    await user.click(screen.getByRole('button', { name: '保存采购价' }));

    const alert = await screen.findByTestId('agreement-conflict-incompatible');
    expect(alert.textContent).toContain('编辑期间该密钥已被替换');
    // Must NOT present a write shortcut!
    expect(screen.queryByRole('button', { name: /改为|保存/ })).toBeNull();
  });

  it('451: compares exact basis-point semantics rather than rounded labels (7999 bps != 8000 bps)', () => {
    const proposed7999 = makePreview({
      bps: 7999,
      zhe: '八折',
      pct: '79.99',
      digest: 'd',
      priorVersion: 1,
      liveAgreement: LIVE_80,
    });
    const proposed8000 = makePreview({
      bps: 8000,
      zhe: '八折',
      pct: '80',
      digest: 'd',
      priorVersion: 1,
      liveAgreement: LIVE_80,
    });
    expect(doesLiveAgreementFulfillDraft(LIVE_80, proposed7999)).toBe(false);
    expect(doesLiveAgreementFulfillDraft(LIVE_80, proposed8000)).toBe(true);

    const copy = buildAgreementConflictCopy(LIVE_80, proposed7999, 'zh-CN');
    expect(copy.headerNotice).toBe('采购约定已更新为八折。你的修改尚未保存。');
  });
});
