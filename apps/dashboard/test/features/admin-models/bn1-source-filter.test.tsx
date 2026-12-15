// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MemoryRouter, Route, Routes } from 'react-router';
import AdminModelsPage from '@/features/admin-models/page';
import { saveLocale } from '@/shell/ui-locale';

let activeDashboardContext: Record<string, unknown> = {};
vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => activeDashboardContext,
}));

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function renderAdminModels(initialEntry: string) {
  activeDashboardContext = {
    token: 'tok-admin',
    session: {
      kind: 'installation',
      permissions: { platform_admin: true, write: true },
    },
    workspace: { id: 'ws-1', slug: 'studio-west', name: 'Studio West' },
    workspaces: [{ id: 'ws-1', slug: 'studio-west', name: 'Studio West' }],
  };
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <Routes>
        <Route path="/admin/models" element={<AdminModelsPage />} />
        <Route path="/admin/providers" element={<div>Providers Directory</div>} />
        <Route path="/admin/providers/:providerId" element={<div>Provider Keys</div>} />
        <Route path="/generations" element={<div>Generations</div>} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('BN1 (.153) provider-scoped model filter & BL1 (.151) missing-provider safety (427–429)', () => {
  beforeEach(() => {
    localStorage.clear();
    saveLocale('zh-CN');
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it('427–428: filtered provider view reports true multi-source availability, lists all authorized sources with current provider first, and shows real latest handler', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url === '/api/v1/admin/models?provider=star-river-cloud') {
          return jsonResponse({
            provider: {
              id: 'prov-a',
              slug: 'star-river-cloud',
              name: '星河云',
              discovery: { status: 'ready', ready_models: 1, receipts: [] },
            },
            summary: { total: 1, ready: 1, preparing: 0, checking_pricing: 0, verifying: 0, unavailable: 0 },
            data: [
              {
                canonical_model_id: 'qwen2.5-0.5b-instruct',
                display_name: 'Qwen2.5 0.5B Instruct',
                stage: 'ready',
                combined_stage: 'ready',
                scoped_stage: 'ready',
                ready_on_scope: true,
                served_elsewhere: true,
                ready_providers_globally: 2,
                provider_count: 2,
                ready_provider_count: 2,
                billing_summary: 'pay_as_you_go',
                observed_active_provider: {
                  provider_id: 'prov-b',
                  provider_name: '海风云',
                  provider_slug: 'sea-breeze-cloud',
                  vendor_id: 'v-b1',
                  observed_at: '2026-12-15T07:30:00Z',
                },
                sources: [
                  {
                    provider_id: 'prov-a',
                    provider_slug: 'star-river-cloud',
                    provider_name: '星河云',
                    vendor_id: 'v-a1',
                    key_ordinal: 1,
                    credential_hint: 'zzJQ',
                    upstream_model: 'Qwen2.5-0.5B-Instruct',
                    stage: 'ready',
                  },
                  {
                    provider_id: 'prov-a',
                    provider_slug: 'star-river-cloud',
                    provider_name: '星河云',
                    vendor_id: 'v-a2',
                    key_ordinal: 2,
                    credential_hint: 'ac19',
                    upstream_model: 'Qwen2.5-0.5B-Instruct',
                    stage: 'ready',
                  },
                  {
                    provider_id: 'prov-b',
                    provider_slug: 'sea-breeze-cloud',
                    provider_name: '海风云',
                    vendor_id: 'v-b1',
                    key_ordinal: 1,
                    credential_hint: 'ef42',
                    upstream_model: 'Qwen2.5-0.5B-Instruct',
                    stage: 'ready',
                  },
                ],
              },
            ],
          });
        }
        return jsonResponse({ data: [] });
      }),
    );

    renderAdminModels('/admin/models?provider=star-river-cloud');

    // 427: Scoped header & true combined multi-source availability (never "1 家供应商可用")
    expect(await screen.findByText('星河云提供的模型')).toBeTruthy();
    expect(screen.getByText('2 个来源可用 · 自动选择')).toBeTruthy();
    expect(screen.queryByText(/1 家供应商可用/)).toBeNull();

    // Use opens exact same canonical workspace conversation
    const useLink = screen.getByRole('link', { name: '使用' });
    expect(useLink.getAttribute('href')).toBe('/generations?model=qwen2.5-0.5b-instruct&workspace=studio-west');

    // 428: View sources shows ALL authorized sources with current filtered provider first + actual recent handler
    fireEvent.click(screen.getByRole('button', { name: '查看来源' }));
    expect(await screen.findByRole('heading', { name: '模型来源' })).toBeTruthy();
    expect(screen.getByText(/最近一次调用由海风云完成/)).toBeTruthy();

    const keyLinks = screen.getAllByRole('link', { name: '查看密钥' });
    expect(keyLinks).toHaveLength(2);
    expect(keyLinks[0].getAttribute('href')).toBe('/admin/providers/star-river-cloud');
    expect(keyLinks[1].getAttribute('href')).toBe('/admin/providers/sea-breeze-cloud');
    expect(screen.getByText('2 把密钥可用')).toBeTruthy();
    expect(screen.getByText('1 把密钥可用')).toBeTruthy();
  });

  it('429: distinguishes observed takeover from unverified eligibility and keeps scoped recovery separate', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () =>
        jsonResponse({
          provider: {
            id: 'prov-a',
            slug: 'star-river-cloud',
            name: '星河云',
            discovery: { status: 'ready', ready_models: 0, receipts: [] },
          },
          summary: { total: 2, ready: 0, preparing: 1, checking_pricing: 0, verifying: 1, unavailable: 1 },
          data: [
            {
              canonical_model_id: 'qwen-takeover',
              display_name: 'Qwen Takeover',
              stage: 'verification_failed',
              combined_stage: 'ready',
              scoped_stage: 'verification_failed',
              ready_on_scope: false,
              served_elsewhere: true,
              ready_providers_globally: 1,
              provider_count: 2,
              ready_provider_count: 1,
              billing_summary: 'pay_as_you_go',
              observed_active_provider: {
                provider_id: 'prov-b',
                provider_name: '海风云',
                provider_slug: 'sea-breeze-cloud',
                vendor_id: 'v-b1',
                observed_at: '2026-12-15T07:40:00Z',
              },
              sources: [
                {
                  provider_id: 'prov-a',
                  provider_slug: 'star-river-cloud',
                  provider_name: '星河云',
                  vendor_id: 'v-a1',
                  key_ordinal: 1,
                  upstream_model: 'qwen-takeover',
                  stage: 'verification_failed',
                  error_code: 'cooling_down',
                  last_checked_at: '2026-12-15T07:35:00Z',
                  next_check_at: '2026-12-15T07:50:00Z',
                },
                {
                  provider_id: 'prov-b',
                  provider_slug: 'sea-breeze-cloud',
                  provider_name: '海风云',
                  vendor_id: 'v-b1',
                  key_ordinal: 1,
                  upstream_model: 'qwen-takeover',
                  stage: 'ready',
                },
              ],
            },
            {
              canonical_model_id: 'qwen-no-observed',
              display_name: 'Qwen No Observed',
              stage: 'verification_failed',
              combined_stage: 'ready',
              scoped_stage: 'verification_failed',
              ready_on_scope: false,
              served_elsewhere: true,
              ready_providers_globally: 1,
              provider_count: 2,
              ready_provider_count: 1,
              billing_summary: 'pay_as_you_go',
              observed_active_provider: null,
              sources: [
                {
                  provider_id: 'prov-a',
                  provider_slug: 'star-river-cloud',
                  provider_name: '星河云',
                  vendor_id: 'v-a1',
                  key_ordinal: 1,
                  upstream_model: 'qwen-no-observed',
                  stage: 'verification_failed',
                  error_code: 'cooling_down',
                  next_check_at: '2026-12-15T07:50:00Z',
                },
                {
                  provider_id: 'prov-b',
                  provider_slug: 'sea-breeze-cloud',
                  provider_name: '海风云',
                  vendor_id: 'v-b1',
                  key_ordinal: 1,
                  upstream_model: 'qwen-no-observed',
                  stage: 'ready',
                },
              ],
            },
          ],
        }),
      ),
    );

    renderAdminModels('/admin/models?provider=star-river-cloud');

    // Observed post-issue transition -> shows takeover + scoped recovery
    expect(await screen.findByText('服务正常 · 由海风云接管')).toBeTruthy();
    // Unobserved -> never claims takeover; shows other source availability separately
    expect(screen.getByText('另外 1 个来源可用')).toBeTruthy();
    expect(screen.getAllByText('星河云正在恢复')).toHaveLength(2);
  });

  it('BL1 + BQ1 (.151, .156, 435): missing provider shows neutral unavailable card with single Back to providers link, no duplicate toolbar link, no retry, and never broadens', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => jsonResponse({ error: { message: 'not found' } }, 404)),
    );

    renderAdminModels('/admin/models?provider=does-not-exist');

    expect(await screen.findByText('此供应商链接不可用')).toBeTruthy();
    const backLink = screen.getByRole('link', { name: '返回供应商列表' });
    expect(backLink.getAttribute('href')).toBe('/admin/providers');
    expect(screen.queryByRole('link', { name: '管理供应商' })).toBeNull();
    expect(screen.queryByRole('button', { name: '重试' })).toBeNull();
    expect(screen.queryByRole('list', { name: '平台模型列表' })).toBeNull();
  });

  it('BQ1 (.156, 434): transient error on scoped models keeps URL intact and automatically recovers on reconnection', async () => {
    let attempts = 0;
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => {
        attempts += 1;
        if (attempts === 1) {
          return jsonResponse({ error: { message: 'service unavailable' } }, 503);
        }
        return jsonResponse({
          provider: {
            id: 'prov-a',
            slug: 'star-river-cloud',
            name: '星河云',
            discovery: { status: 'ready', ready_models: 1, receipts: [] },
          },
          summary: { total: 1, ready: 1, preparing: 0, checking_pricing: 0, verifying: 0, unavailable: 0 },
          data: [
            {
              canonical_model_id: 'qwen2.5-0.5b-instruct',
              display_name: 'Qwen2.5 0.5B Instruct',
              stage: 'ready',
              ready_on_scope: true,
              served_elsewhere: false,
              ready_providers_globally: 1,
              provider_count: 1,
              ready_provider_count: 1,
              billing_summary: 'pay_as_you_go',
              sources: [
                {
                  provider_id: 'prov-a',
                  provider_slug: 'star-river-cloud',
                  provider_name: '星河云',
                  vendor_id: 'v-a1',
                  key_ordinal: 1,
                  upstream_model: 'Qwen2.5-0.5B-Instruct',
                  stage: 'ready',
                },
              ],
            },
          ],
        });
      }),
    );

    renderAdminModels('/admin/models?provider=star-river-cloud');

    expect(await screen.findByText('暂时无法连接')).toBeTruthy();
    expect(screen.getByText('恢复连接后将自动显示模型。')).toBeTruthy();
    expect(screen.getByRole('link', { name: '返回供应商列表' }).getAttribute('href')).toBe('/admin/providers');

    window.dispatchEvent(new Event('online'));
    expect(await screen.findByText('星河云提供的模型')).toBeTruthy();
    expect(screen.getByText('Qwen2.5 0.5B Instruct')).toBeTruthy();
  });
});
