// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import RetailPricingRoute from '../../../app/features/retail-pricing/page';
import { saveLocale } from '../../../app/shell/ui-locale';

vi.mock('../../../app/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    token: 'y1-pricing-token',
    workspaces: [{ id: 'ws-1', organization_id: 'org-1', name: 'Default', slug: 'default' }],
    refreshModels: vi.fn(async () => {}),
  }),
}));

vi.mock('../../../app/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({
    currency: 'USD',
    billingMode: 'currency' as const,
    unit: null,
    error: '',
    ready: true,
    reload: vi.fn(),
  }),
}));

describe('Y1 (.150, 223–224) standard pricing deduplication and immutable latest-charge receipt', () => {
  beforeEach(() => {
    localStorage.clear();
    saveLocale('zh-CN');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('lists each model once, hides redundant filter bar for 2 active models, hides receipt button before usage, and renders immutable latest debit snapshot', async () => {
    const qwen25 = {
      price_id: 'price-qwen25',
      model_alias: 'Qwen2.5-0.5B-Instruct',
      currency: 'USD',
      version: '2',
      revision: 'rev-2',
      published_at: '2026-12-15T00:00:00Z',
      schedule: {
        kind: 'text' as const,
        prompt_rate: '1500000000', // Current price raised to $1.50 / $3.00!
        completion_rate: '3000000000',
        cached_prompt_rate: null,
        cache_write_prompt_rate: null,
        reasoning_completion_rate: null,
        request_fee_nanos: '0',
        minimum_charge_nanos: '0',
        context_tiers: [],
      },
      pricing_health: {
        advisory: true,
        supply_status: 'active' as const,
        active_supply_routes: 2,
        active_providers: ['127.0.0.1:5596', '127.0.0.1:5597'],
        checks: [],
      },
      // Historical debit settled under previous $1.00 / $2.00 revision -> MUST NOT recompute with $1.50 / $3.00!
      latest_charge: {
        model_alias: 'Qwen2.5-0.5B-Instruct',
        workspace_name: 'Default',
        billed_at: '2026-12-15T02:21:06Z',
        currency: 'USD',
        amount_nanos: '54000',
        matches_current_revision: false,
        breakdown: {
          currency: 'USD',
          total_nanos: '54000',
          cached_prompt_tokens_included_in_input: '25',
          cached_prompt_rate_separate: false,
          lines: [
            {
              kind: 'input',
              tokens: '42',
              rate_per_million_nanos: '1000000000',
              amount_nanos: '42000',
              cached_tokens_included_at_same_rate: '25',
            },
            {
              kind: 'output',
              tokens: '6',
              rate_per_million_nanos: '2000000000',
              amount_nanos: '12000',
            },
          ],
        },
      },
    };

    const qwen3 = {
      price_id: 'price-qwen3',
      model_alias: 'Qwen3-0.6B',
      currency: 'USD',
      version: '1',
      revision: 'rev-q3',
      published_at: '2026-12-15T00:00:00Z',
      schedule: {
        kind: 'text' as const,
        prompt_rate: '500000000',
        completion_rate: '1500000000',
        cached_prompt_rate: null,
        cache_write_prompt_rate: null,
        reasoning_completion_rate: null,
        request_fee_nanos: '0',
        minimum_charge_nanos: '0',
        context_tiers: [],
      },
      pricing_health: {
        advisory: true,
        supply_status: 'active' as const,
        active_supply_routes: 1,
        active_providers: ['127.0.0.1:5598'],
        checks: [],
      },
      // No usage yet -> no "最近扣款" button
      latest_charge: null,
    };

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const path = String(input);
        if (path.startsWith('/api/v1/admin/pricing/standard-prices?')) {
          return Response.json({ data: [qwen25, qwen3], next_after: null });
        }
        if (path === '/api/v1/admin/pricing/policies') {
          // Active standard_text policies covering the same 2 models MUST NOT render duplicate cards!
          return Response.json({
            data: [
              {
                id: 'pol-1',
                scope_type: 'platform',
                rule_kind: 'standard_text',
                status: 'active',
                effective_state: 'ready',
                statement_summary: '标准售价',
                covered_models: ['Qwen2.5-0.5B-Instruct'],
                callable_models: ['Qwen2.5-0.5B-Instruct'],
              },
              {
                id: 'pol-2',
                scope_type: 'platform',
                rule_kind: 'standard_text',
                status: 'active',
                effective_state: 'ready',
                statement_summary: '标准售价',
                covered_models: ['Qwen3-0.6B'],
                callable_models: ['Qwen3-0.6B'],
              },
            ],
            proposals: [],
            workspaces: [],
          });
        }
        return Response.json({ data: [] });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <RetailPricingRoute />
      </MemoryRouter>,
    );

    // Each model listed ONCE (no duplicate standard_text summary cards above)
    expect(await screen.findAllByText('Qwen2.5-0.5B-Instruct')).toHaveLength(1);
    expect(screen.getAllByText('Qwen3-0.6B')).toHaveLength(1);

    // No search box, no supply filter dropdown, no raw IP:port hosts, no unit-spread clutter
    expect(screen.queryByRole('searchbox')).toBeNull();
    expect(screen.queryByRole('button', { name: /按供应状态筛选|Filter by supply status/ })).toBeNull();
    expect(screen.queryByText(/127\.0\.0\.1:5596/)).toBeNull();
    expect(screen.queryByText(/单位价差/)).toBeNull();

    // Clean inline status + rates
    expect(screen.getAllByText('已生效 · 每百万 Token')).toHaveLength(2);
    expect(screen.getAllByText('$1.50')).toHaveLength(2);
    expect(screen.getByText('$3.00')).toBeTruthy();
    expect(screen.getByText('$0.50')).toBeTruthy();

    // Exactly ONE "最近扣款" button (only for Qwen2.5-0.5B-Instruct, hidden for unused Qwen3-0.6B)
    const receiptButtons = screen.getAllByRole('button', { name: '最近扣款' });
    expect(receiptButtons).toHaveLength(1);

    // Clicking "最近扣款" opens single-level "最近一次扣款" dialog with immutable historical rates ($0.000042 + $0.000012 = $0.000054)
    await user.click(receiptButtons[0]);
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '最近一次扣款' })).toBeTruthy();
    expect(within(dialog).getByText('Qwen2.5-0.5B-Instruct')).toBeTruthy();
    expect(within(dialog).getByText('Default')).toBeTruthy();
    expect(within(dialog).getByText('输入 42 Token')).toBeTruthy();
    expect(within(dialog).getByText('$0.000042')).toBeTruthy();
    expect(within(dialog).getByText('输出 6 Token')).toBeTruthy();
    expect(within(dialog).getByText('$0.000012')).toBeTruthy();
    expect(within(dialog).getByText('实际扣款')).toBeTruthy();
    expect(within(dialog).getByText('$0.000054')).toBeTruthy();
    expect(within(dialog).getByText(/此笔按调用当时生效的价格版本结算/)).toBeTruthy();
  });
});
