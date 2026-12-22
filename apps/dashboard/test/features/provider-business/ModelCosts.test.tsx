import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ModelCosts from '@/features/provider-business/ModelCosts';
import { emptyCapabilities } from '@/features/providers/api';

const refreshModels = vi.fn(async () => {});
vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    refreshModels,
  }),
}));

vi.mock('@/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({
    currency: 'USD',
    ready: true,
    failed: false,
    reload: () => {},
  }),
}));

const providerId = 'prov-google-1';
const connId = 'conn-google-1';

function makeFixtures(opts: { readyNeon?: boolean } = {}) {
  let neonReady = opts.readyNeon ?? true;
  const connections = [
    {
      id: connId,
      name: 'Google AI Studio K-01',
      adapter: 'gemini',
      api_base: 'https://generativelanguage.googleapis.com/v1beta',
      enabled: true,
      revision: 1,
      has_credential: true,
      owner_funded: false,
      access_scope: 'commercial',
      identity: {
        vendor_id: connId,
        provider_id: providerId,
        short_label: 'K-01',
        key_last4: '6Ojw',
        same_last4_disambiguator: 1,
        added_at: '2026-12-20T00:00:00Z',
        active_vendor_revision: 1,
      },
      provider: { id: providerId, name: 'Google AI Studio' },
      supplier: { id: providerId, name: 'Google AI Studio' },
    },
  ];

  const models = [
    {
      alias: 'gemini-4-neon',
      public_model_id: 'gemini-4-neon',
      upstream_model: 'gemini-4-neon',
      vendor_id: connId,
      public_catalog: true,
      enabled: true,
      configured_enabled: true,
      capabilities: emptyCapabilities(),
      pricing: null,
      revision: 1,
      available: neonReady,
      has_text_offer: neonReady,
    },
    {
      alias: 'gemini-2.5-flash',
      public_model_id: 'gemini-2.5-flash',
      upstream_model: 'gemini-2.5-flash',
      vendor_id: connId,
      public_catalog: true,
      enabled: true,
      configured_enabled: true,
      capabilities: emptyCapabilities(),
      pricing: null,
      revision: 1,
      available: true,
      has_text_offer: true,
    },
  ];

  const buildCandidates = () => [
    {
      vendor_id: connId,
      vendor_revision: 1,
      short_label: 'K-01',
      key_last4: '6Ojw',
      model_alias: 'gemini-4-neon',
      upstream_model: 'gemini-4-neon',
      probe_status: neonReady ? 'verified' : 'not_run',
      pricing_status: 'verified_official',
      callable_ready: neonReady,
      vendor_enabled: true,
      operator_disabled: false,
      selling_price: neonReady
        ? { currency: 'USD', prompt_rate: '3000000000', completion_rate: '15000000000', request_fee_nanos: '0' }
        : undefined,
      pricing_details: {
        currency: 'USD',
        prompt_rate_per_1m_nanos: '3000000000',
        completion_rate_per_1m_nanos: '15000000000',
        cached_prompt_rate_per_1m_nanos: '150000000',
        openrouter: {
          currency: 'USD',
          prompt_rate_per_1m_nanos: '3000000000',
          completion_rate_per_1m_nanos: '15000000000',
        },
      },
    },
    {
      vendor_id: connId,
      vendor_revision: 1,
      short_label: 'K-01',
      key_last4: '6Ojw',
      model_alias: 'gemini-2.5-flash',
      upstream_model: 'gemini-2.5-flash',
      probe_status: 'verified',
      pricing_status: 'verified_official',
      callable_ready: true,
      vendor_enabled: true,
      operator_disabled: false,
      selling_price: {
        currency: 'USD',
        prompt_rate: '300000000',
        completion_rate: '2500000000',
        request_fee_nanos: '0',
      },
      pricing_details: {
        currency: 'USD',
        prompt_rate_per_1m_nanos: '300000000',
        completion_rate_per_1m_nanos: '2500000000',
        openrouter: {
          currency: 'USD',
          prompt_rate_per_1m_nanos: '400000000',
          completion_rate_per_1m_nanos: '2500000000',
        },
      },
    },
  ];

  const offers = () => [
    ...(neonReady
      ? [
          {
            id: 'offer-neon',
            model_alias: 'gemini-4-neon',
            revision: 'rev-1',
            rate_kind: 'text',
            currency: 'USD',
            prompt_rate: '3000000000',
            completion_rate: '15000000000',
            cached_prompt_rate: '150000000',
            active: true,
            qualified: true,
            route_ready: true,
          },
        ]
      : []),
    {
      id: 'offer-flash',
      model_alias: 'gemini-2.5-flash',
      revision: 'rev-2',
      rate_kind: 'text',
      currency: 'USD',
      prompt_rate: '300000000',
      completion_rate: '2500000000',
      active: true,
      qualified: true,
      route_ready: true,
    },
  ];

  return {
    getNeonReady: () => neonReady,
    setNeonReady: (v: boolean) => {
      neonReady = v;
    },
    connections,
    models,
    buildCandidates,
    offers,
  };
}

function renderCosts(initialEntry = '/admin/providers/google-ai-studio', opts?: { readyNeon?: boolean }) {
  const fixture = makeFixtures(opts);
  const job = {
    id: 'job-neon',
    vendor_id: connId,
    status: 'succeeded',
    discovered_count: 1,
    priced_count: 1,
    verified_count: 1,
    ready_count: 1,
  };

  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url.includes('/agreements')) {
        return Response.json({ data: [], discovered_candidates: fixture.buildCandidates() });
      }
      if (url.includes('/offers?')) {
        return Response.json({ data: fixture.offers(), next_after: null });
      }
      if (url.includes(`/connections/${connId}/models`)) {
        return Response.json({ data: fixture.models });
      }
      if (url.includes('/connections?supplier=')) {
        return Response.json({ data: fixture.connections });
      }
      if (url.includes(`/connections/${connId}/verify`) && method === 'POST') {
        fixture.setNeonReady(true);
        return Response.json({ data: { ...job, status: 'succeeded' } });
      }
      if (url.includes(`/connections/${connId}/onboarding`)) {
        return Response.json({
          data: {
            latest_job: job,
            recent_jobs: [job],
            models: fixture.buildCandidates(),
          },
        });
      }
      if (url.includes('/catalog/v1/models')) {
        return Response.json({
          data: [
            ...(fixture.getNeonReady() ? [{ id: 'gemini-4-neon', callable: true }] : []),
            { id: 'gemini-2.5-flash', callable: true },
          ],
        });
      }
      return Response.json({ data: [] });
    }),
  );

  const router = createMemoryRouter(
    [
      {
        path: '/admin/providers/:providerId',
        element: (
          <div>
            <div id="dashboard-page-actions" />
            <ModelCosts
              token="tok"
              providerId={providerId}
              path="/admin/providers/google-ai-studio"
              catalog="/workspaces/default/models"
            />
          </div>
        ),
      },
    ],
    { initialEntries: [initialEntry] },
  );

  render(<RouterProvider router={router} />);
  return { user: userEvent.setup() };
}

beforeEach(() => {
  localStorage.setItem('niu-dashboard-locale', 'zh-CN');
  refreshModels.mockClear();
});

afterEach(() => {
  vi.unstubAllGlobals();
  localStorage.removeItem('niu-dashboard-locale');
});

describe('ModelCosts UX redesign', () => {
  it('keeps the full model list visible after verifying a single model and shows a dismissible inline status strip', async () => {
    const { user } = renderCosts('/admin/providers/google-ai-studio', { readyNeon: false });

    const neonHeading = await screen.findByRole('heading', { name: 'gemini-4-neon' });
    expect(screen.getByRole('heading', { name: 'gemini-2.5-flash' })).toBeTruthy();

    const neonRow = neonHeading.closest('article')!;
    await user.click(within(neonRow).getByRole('button', { name: '验证并启用' }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: '验证并发布' }));

    await screen.findByText('gemini-4-neon 已验证并启用，现可调用。');
    // Must NEVER hijack the page heading or hide the sibling model
    expect(screen.queryByText('本次验证结果')).toBeNull();
    expect(screen.queryByText('仅统计本次选择的模型，其他模型未计入。')).toBeNull();
    expect(await screen.findByRole('heading', { name: 'gemini-2.5-flash' })).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'gemini-4-neon' }).closest('article')?.getAttribute('data-highlighted')).toBe('true');

    // Dismissing the strip clears it cleanly
    await user.click(screen.getByRole('button', { name: '关闭提示' }));
    await waitFor(() => expect(screen.queryByText('gemini-4-neon 已验证并启用，现可调用。')).toBeNull());
  });

  it('renders a TableSkeleton while loading models instead of bare status text or floating links', () => {
    vi.stubGlobal('fetch', vi.fn(() => new Promise<Response>(() => {})));
    const router = createMemoryRouter(
      [
        {
          path: '/admin/providers/:providerId',
          element: (
            <div>
              <div id="dashboard-page-actions" />
              <ModelCosts
                token="tok"
                providerId={providerId}
                path="/admin/providers/google-ai-studio"
                catalog="/workspaces/default/models"
              />
            </div>
          ),
        },
      ],
      { initialEntries: ['/admin/providers/google-ai-studio'] },
    );
    render(<RouterProvider router={router} />);
    const status = screen.getByRole('status');
    expect(status.getAttribute('aria-busy')).toBe('true');
    expect(screen.queryByRole('heading', { name: '模型与成本' })).toBeNull();
    expect(screen.queryByText('高级定价与采购约定')).toBeNull();
    expect(status.querySelector('table')).toBeTruthy();
  });

  it('hides OpenRouter reference lines on calm rows when equal or cheaper, surfaces them when cost exceeds reference, and promotes header actions', async () => {
    renderCosts('/admin/providers/google-ai-studio', { readyNeon: true });

    const neonRow = (await screen.findByRole('heading', { name: 'gemini-4-neon' })).closest('article')!;
    const flashRow = screen.getByRole('heading', { name: 'gemini-2.5-flash' }).closest('article')!;

    // Identical OpenRouter reference ($3.00 / $15.00) must NOT clutter the main row
    expect(neonRow.textContent).not.toContain('OpenRouter 参考');
    expect(neonRow.textContent).toContain('按成本');
    // Concise Try action label (not verbose 在工作空间试用)
    expect(within(neonRow).getByRole('link', { name: '试用' })).toBeTruthy();
    expect(neonRow.textContent).not.toContain('在工作空间试用');

    // Cheaper-than-OpenRouter ($0.30 / $2.50 vs $0.40 / $2.50) also stays tucked inside the info popover
    expect(flashRow.textContent).not.toContain('OpenRouter 参考');
    expect(flashRow.textContent).toContain('$0.30 / $2.50');

    // Header actions live inside #dashboard-page-actions
    const headerActions = document.getElementById('dashboard-page-actions')!;
    expect(within(headerActions).getByRole('button', { name: '添加模型' })).toBeTruthy();
    expect(within(headerActions).getByRole('button', { name: '刷新' })).toBeTruthy();
    expect(within(headerActions).getByRole('button', { name: '更多定价选项' })).toBeTruthy();
    expect(screen.queryByText('高级定价与采购约定')).toBeNull();
  });
});
