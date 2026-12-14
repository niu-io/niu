import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';
import type { RetailSchedule } from '@niu-io/sdk/admin';
import {
  CustomerPricingPanel,
  discountRetailSchedule,
  inferCustomerDiscountPercent,
  parseCustomerPriceAgreement,
} from '@/features/customers/customer-pricing';
import type { CustomerActivePromotion, CustomerModelPriceRow } from '@/features/customers/customer-pricing-model';
import { CustomerDetail } from '@/features/customers/detail-page';
import { saveLocale } from '@/shell/locale';

vi.mock('@/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({ currency: 'USD', billingMode: 'currency', unit: null, error: '', reload: vi.fn(), ready: true, failed: false }),
}));

const GPT_SCHEDULE: RetailSchedule = {
  kind: 'text',
  prompt_rate: '2000000000',
  completion_rate: '8000000000',
  cached_prompt_rate: '1000000000',
  cache_write_prompt_rate: null,
  reasoning_completion_rate: null,
  minimum_charge_nanos: '0',
  request_fee_nanos: '0',
  context_tiers: [
    {
      minimum_input_tokens: 128000,
      prompt_rate: '4000000000',
      completion_rate: '16000000000',
      cached_prompt_rate: '2000000000',
      cache_write_prompt_rate: null,
      reasoning_completion_rate: null,
    },
  ],
};

const CLAUDE_SCHEDULE: RetailSchedule = {
  kind: 'text',
  prompt_rate: '3000000000',
  completion_rate: '15000000000',
  cached_prompt_rate: null,
  cache_write_prompt_rate: null,
  reasoning_completion_rate: null,
  minimum_charge_nanos: '0',
  request_fee_nanos: '0',
  context_tiers: [],
};

describe('discountRetailSchedule', () => {
  it('discounts every non-null text rate and context tier without exceeding standard rates', () => {
    const discounted = discountRetailSchedule(GPT_SCHEDULE, 85);
    expect(discounted.kind).toBe('text');
    if (discounted.kind !== 'text') return;
    expect(discounted.prompt_rate).toBe('1700000000');
    expect(discounted.completion_rate).toBe('6800000000');
    expect(discounted.cached_prompt_rate).toBe('850000000');
    expect(discounted.cache_write_prompt_rate).toBeNull();
    expect(discounted.context_tiers[0]?.prompt_rate).toBe('3400000000');
    expect(discounted.context_tiers[0]?.completion_rate).toBe('13600000000');
    expect(inferCustomerDiscountPercent(GPT_SCHEDULE, discounted)).toBe(85);
  });
});

describe('parseCustomerPriceAgreement (AU1 .123/.124)', () => {
  const fixedNow = new Date('2026-12-15T05:00:00Z');

  it('requires explicit price and duration without inventing defaults', () => {
    expect(parseCustomerPriceAgreement('', { standardSchedule: GPT_SCHEDULE, now: fixedNow }).status).toBe('empty');
    const missingDuration = parseCustomerPriceAgreement('八折', { standardSchedule: GPT_SCHEDULE, now: fixedNow });
    expect(missingDuration.status).toBe('error');
    if (missingDuration.status === 'error') {
      expect(missingDuration.code).toBe('missing_duration');
    }
    const ambiguous = parseCustomerPriceAgreement('七到八折 本月', { standardSchedule: GPT_SCHEDULE, now: fixedNow });
    expect(ambiguous.status).toBe('unsupported');
  });

  it('AY1 .132–134: excludes negated rates, preserves input-only scope, blocks count caps, and parses spaced durations and next-month schedules', () => {
    const qwenSchedule: RetailSchedule = {
      kind: 'text',
      prompt_rate: '1000000000', // $1.00 / 1M
      completion_rate: '2000000000', // $2.00 / 1M
      cached_prompt_rate: null,
      cache_write_prompt_rate: null,
      reasoning_completion_rate: null,
      minimum_charge_nanos: '0',
      request_fee_nanos: '0',
      context_tiers: [],
    };

    // 358: "不要八折，本月九折" -> 90% (NOT 80%!) -> 42*900 + 6*1800 = 48,600 nanos!
    const corrected = parseCustomerPriceAgreement('不要八折，本月九折', {
      standardSchedule: qwenSchedule,
      now: fixedNow,
    });
    expect(corrected.status).toBe('ready');
    if (corrected.status === 'ready' && corrected.schedule?.kind === 'text') {
      expect(corrected.discountPercent).toBe(90);
      expect(corrected.schedule.prompt_rate).toBe('900000000');
      expect(corrected.schedule.completion_rate).toBe('1800000000');
      expect(corrected.summaryHeadlineZh).toBe('本月九折 · 12 月 31 日结束');
    }

    // 359: "本月已取消八折" without active promotion -> no_op (never creates an 80% promo!)
    const cancelledNoActive = parseCustomerPriceAgreement('本月已取消八折', {
      standardSchedule: qwenSchedule,
      existingPromotion: null,
      now: fixedNow,
    });
    expect(cancelledNoActive.status).toBe('no_op');

    // 360: "本月八折仅限输入，输出按原价" -> Input 80% ($0.80), Output unchanged ($2.00) -> 42*800 + 6*2000 = 45,600 nanos!
    const inputOnly = parseCustomerPriceAgreement('本月八折仅限输入，输出按原价', {
      standardSchedule: qwenSchedule,
      now: fixedNow,
    });
    expect(inputOnly.status).toBe('ready');
    if (inputOnly.status === 'ready' && inputOnly.schedule?.kind === 'text') {
      expect(inputOnly.directionScope).toBe('input_only');
      expect(inputOnly.schedule.prompt_rate).toBe('800000000');
      expect(inputOnly.schedule.completion_rate).toBe('2000000000');
      expect(inputOnly.summaryHeadlineZh).toBe('本月仅输入八折 · 12 月 31 日结束');
    }

    // 361: "本月八折，限首 100 次" -> unsupported (never drops the 100-call cap!)
    const capped = parseCustomerPriceAgreement('本月八折，限首 100 次', {
      standardSchedule: qwenSchedule,
      now: fixedNow,
    });
    expect(capped.status).toBe('unsupported');
    if (capped.status === 'unsupported') {
      expect(capped.reasonKind).toBe('count_cap');
      expect(capped.messageZh).toContain('当前无法按次数结算');
    }

    // 362: "九折 90 天" (with spaces around CJK unit!) -> ready 90% for 90 days!
    const spacedDays = parseCustomerPriceAgreement('九折 90 天', {
      standardSchedule: qwenSchedule,
      now: fixedNow,
    });
    expect(spacedDays.status).toBe('ready');
    if (spacedDays.status === 'ready') {
      expect(spacedDays.discountPercent).toBe(90);
      expect(spacedDays.validSeconds).toBe(90 * 86_400);
      expect(spacedDays.summaryHeadlineZh).toBe('九折 · 从生效时起持续 90 天');
    }

    // 363: "下月八折" -> scheduled Jan 1..31 UTC, current month unchanged!
    const nextMonth = parseCustomerPriceAgreement('下月八折', {
      standardSchedule: qwenSchedule,
      now: fixedNow,
    });
    expect(nextMonth.status).toBe('ready');
    if (nextMonth.status === 'ready') {
      expect(nextMonth.discountPercent).toBe(80);
      expect(nextMonth.isFutureStart).toBe(true);
      expect(nextMonth.effectiveFrom).toBe(Math.floor(Date.UTC(2027, 0, 1, 0, 0, 0) / 1000));
      expect(nextMonth.effectiveUntil).toBe(Math.floor(Date.UTC(2027, 1, 1, 0, 0, 0) / 1000));
      expect(nextMonth.summaryHeadlineZh).toBe('1 月 1 日至 31 日八折 · 本月价格不变');
      expect(nextMonth.confirmLabelZh).toBe('确认下月生效');
    }

    // BA1 369 (.132/.134): Suffix cancellations and past-ended agreements NEVER create active discounts!
    for (const endedPhrase of [
      '长期八折已经取消',
      '八折，已于本月初结束',
      '八折，已经取消',
      '20% off is cancelled',
      '20% off ended earlier this month',
    ]) {
      const res = parseCustomerPriceAgreement(endedPhrase, {
        standardSchedule: qwenSchedule,
        existingPromotion: null,
        now: fixedNow,
      });
      expect(res.status, `Expected no_op for "${endedPhrase}"`).toBe('no_op');
      // Identical treatment in batch mode too!
      const batchRes = parseCustomerPriceAgreement(endedPhrase, {
        isBatch: true,
        now: fixedNow,
      });
      expect(batchRes.status, `Expected batch no_op for "${endedPhrase}"`).toBe('no_op');
    }
  });

  it('parses natural-language discount and UTC month boundary accurately', () => {
    const res = parseCustomerPriceAgreement('本月八折', { standardSchedule: GPT_SCHEDULE, now: fixedNow });
    expect(res.status).toBe('ready');
    if (res.status !== 'ready') return;
    expect(res.discountPercent).toBe(80);
    expect(res.effectiveUntil).toBe(Math.floor(Date.UTC(2027, 0, 1, 0, 0, 0) / 1000));
    expect(res.isOngoing).toBe(false);
    expect(res.schedule?.kind).toBe('text');
    if (res.schedule?.kind === 'text') {
      expect(res.schedule.prompt_rate).toBe('1600000000');
      expect(res.schedule.completion_rate).toBe('6400000000');
    }
  });

  it('parses concrete directional unit prices and rejects prices above standard', () => {
    const ok = parseCustomerPriceAgreement('输入 $1.50 输出 $6.00 至 2026-12-31', {
      standardSchedule: GPT_SCHEDULE,
      now: fixedNow,
    });
    expect(ok.status).toBe('ready');
    if (ok.status === 'ready' && ok.schedule?.kind === 'text') {
      expect(ok.schedule.prompt_rate).toBe('1500000000');
      expect(ok.schedule.completion_rate).toBe('6000000000');
    }
    const above = parseCustomerPriceAgreement('输入 $2.50 输出 $6.00 本月', {
      standardSchedule: GPT_SCHEDULE,
      now: fixedNow,
    });
    expect(above.status).toBe('error');
    if (above.status === 'error') {
      expect(above.code).toBe('above_standard');
    }
  });
});

describe('CustomerPricingPanel', () => {
  it('omits batch action for a single eligible model and starts Set custom price completely empty (AU1 329–331)', async () => {
    saveLocale('en');
    const orgId = '00000000-0000-4000-8000-000000000109';
    const calls: Array<{ method: string; path: string }> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        calls.push({ method, path: url });
        if (method === 'GET' && url === `/api/v1/admin/customers/${orgId}/pricing`) {
          return Response.json({
            data: {
              organization_id: orgId,
              organization_name: 'Beichen Studio',
              as_of: '1763800000',
              items: [
                {
                  price_id: 'price-qwen',
                  model_alias: 'qwen2.5-0.5b-instruct',
                  currency: 'USD',
                  version: '2',
                  revision: 'rev-qwen-2',
                  published_at: '2026-11-20T00:00:00Z',
                  standard_schedule: GPT_SCHEDULE,
                  active_promotion: null,
                },
              ],
            },
          });
        }
        return Response.json({ error: { message: 'Unexpected' } }, { status: 404 });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <CustomerPricingPanel token="admin-token" organizationId={orgId} customerName="Beichen Studio" />
      </MemoryRouter>,
    );

    expect(await screen.findByText('qwen2.5-0.5b-instruct')).toBeTruthy();
    // 329: Single eligible model omits batch button and checkboxes
    expect(screen.queryByRole('button', { name: /Batch pricing/i })).toBeNull();
    expect(screen.queryByRole('checkbox')).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Set custom price' }));
    const dialog = await screen.findByRole('dialog');
    const input = within(dialog).getByLabelText('Agreed price and duration') as HTMLInputElement;
    // 330: Starts completely empty; pressing Enter cannot submit a default promotion
    expect(input.value).toBe('');
    const confirmBtn = within(dialog).getByRole('button', { name: 'Confirm price' }) as HTMLButtonElement;
    expect(confirmBtn.disabled).toBe(true);
    await user.type(input, '{Enter}');
    expect(calls.filter(c => c.method !== 'GET')).toHaveLength(0);
  });

  it('requires explicit selection for batch pricing, confirms restore standard price in a dialog, and blocks no-op edits (AU1 332–336)', async () => {
    saveLocale('en');
    const orgId = '00000000-0000-4000-8000-000000000101';
    let gptPromo: CustomerActivePromotion | null = {
      revision: 'promo-gpt-old',
      version: '3',
      created_at: '2026-11-21T00:00:00Z',
      reason: '10% off this month',
      baseline_revision: 'rev-gpt-3',
      schedule: discountRetailSchedule(GPT_SCHEDULE, 90),
      effective_from: '1700000000',
      effective_until: '1900000000',
      eligibility_until: '1900000000',
      state: 'within_period',
    };
    let claudePromo: CustomerActivePromotion | null = null;
    const calls: Array<{ method: string; path: string; body: Record<string, unknown> | null }> = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : null;
        calls.push({ method, path: url, body });

        if (method === 'GET' && url === `/api/v1/admin/customers/${orgId}/pricing`) {
          const items: CustomerModelPriceRow[] = [
            {
              price_id: 'price-gpt',
              model_alias: 'gpt-4o',
              currency: 'USD',
              version: '3',
              revision: 'rev-gpt-3',
              published_at: '2026-11-20T00:00:00Z',
              standard_schedule: GPT_SCHEDULE,
              active_promotion: gptPromo,
            },
            {
              price_id: 'price-claude',
              model_alias: 'claude-3-7-sonnet',
              currency: 'USD',
              version: '2',
              revision: 'rev-claude-2',
              published_at: '2026-11-20T00:00:00Z',
              standard_schedule: CLAUDE_SCHEDULE,
              active_promotion: claudePromo,
            },
          ];
          return Response.json({
            data: { organization_id: orgId, organization_name: 'Acme AI', as_of: '1763800000', items },
          });
        }
        if (method === 'PUT' && url === `/api/v1/admin/customers/${orgId}/pricing`) {
          const items = (body?.items as Array<{ price_id: string; schedule: RetailSchedule | null; effective_until?: number; reason?: string }>) ?? [];
          for (const item of items) {
            if (item.price_id === 'price-gpt' && item.schedule) {
              gptPromo = {
                revision: 'promo-gpt-new',
                version: '5',
                created_at: '2026-11-22T00:00:00Z',
                reason: item.reason ?? 'Custom price',
                baseline_revision: 'rev-gpt-3',
                schedule: item.schedule,
                effective_from: '1763800000',
                effective_until: String(item.effective_until ?? 1921480000),
                eligibility_until: String(item.effective_until ?? 1921480000),
                state: 'within_period',
              };
            }
            if (item.price_id === 'price-claude' && item.schedule) {
              claudePromo = {
                revision: 'promo-claude-new',
                version: '3',
                created_at: '2026-11-22T00:00:00Z',
                reason: item.reason ?? 'Custom price',
                baseline_revision: 'rev-claude-2',
                schedule: item.schedule,
                effective_from: '1763800000',
                effective_until: String(item.effective_until ?? 1921480000),
                eligibility_until: String(item.effective_until ?? 1921480000),
                state: 'within_period',
              };
            }
          }
          return Response.json({ data: { organization_id: orgId, updated: [] } });
        }
        if (method === 'DELETE' && url.startsWith(`/api/v1/admin/customers/${orgId}/pricing/price-gpt`)) {
          gptPromo = null;
          return Response.json({ data: { organization_id: orgId, updated: [{ price_id: 'price-gpt', version: '6', active_revision: null }] } });
        }
        return Response.json({ error: { message: `Unexpected ${method} ${url}` } }, { status: 404 });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <CustomerPricingPanel token="admin-token" organizationId={orgId} customerName="Acme AI" />
      </MemoryRouter>,
    );

    expect(await screen.findByText('gpt-4o')).toBeTruthy();
    expect(screen.getByText('claude-3-7-sonnet')).toBeTruthy();

    // 335: Batch pricing is DISABLED when 0 models are checked (never silently defaults to all)
    const batchButton = screen.getByRole('button', { name: 'Batch pricing' }) as HTMLButtonElement;
    expect(batchButton.disabled).toBe(true);

    // Explicitly select both models, then open Batch pricing
    await user.click(screen.getByRole('checkbox', { name: 'Select GPT 4o' }));
    await user.click(screen.getByRole('checkbox', { name: /Select Claude/i }));
    await user.click(screen.getByRole('button', { name: 'Batch pricing (2)' }));

    const batchDialog = await screen.findByRole('dialog');
    const batchApplyBtn = within(batchDialog).getByRole('button', { name: 'Apply to 2 models' }) as HTMLButtonElement;
    expect(batchApplyBtn.disabled).toBe(true);
    await user.type(within(batchDialog).getByLabelText('Agreed price and duration'), '20% off this month');
    expect(batchApplyBtn.disabled).toBe(false);
    await user.click(batchApplyBtn);

    expect(await screen.findByText('Applied 80% to 2 models.')).toBeTruthy();
    const putCall = calls.find(c => c.method === 'PUT' && c.path === `/api/v1/admin/customers/${orgId}/pricing`);
    const sentItems = (putCall?.body?.items as Array<Record<string, unknown>>) ?? [];
    expect(sentItems).toHaveLength(2);
    expect(sentItems.every(item => typeof item.effective_until === 'number' && typeof item.expected_version === 'number')).toBe(true);

    // 333: Reopening an active custom price disables Confirm edit until changed
    const gptItem = screen.getByText('GPT 4o').closest('li');
    expect(gptItem).toBeTruthy();
    await user.click(within(gptItem!).getByRole('button', { name: 'Edit' }));
    const editDialog = await screen.findByRole('dialog');
    expect((within(editDialog).getByRole('button', { name: 'Confirm edit' }) as HTMLButtonElement).disabled).toBe(true);
    await user.click(within(editDialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    // 334: Clicking "Restore standard price" opens a confirmation dialog before DELETE
    await user.click(within(gptItem!).getByRole('button', { name: 'Restore standard price' }));
    const restoreDialog = await screen.findByRole('dialog');
    expect(within(restoreDialog).getByRole('heading', { name: 'Restore standard price' })).toBeTruthy();
    expect(within(restoreDialog).getByText('$1.60 → $2.00')).toBeTruthy();
    expect(within(restoreDialog).getByText('$6.40 → $8.00')).toBeTruthy();
    // Still ZERO DELETE calls before confirmation!
    expect(calls.some(c => c.method === 'DELETE')).toBe(false);
    await user.click(within(restoreDialog).getByRole('button', { name: 'Confirm restore standard price' }));
    await waitFor(() => expect(screen.getByText(/Restored .* to standard pricing\./)).toBeTruthy());
    expect(calls.some(c => c.method === 'DELETE' && c.path.includes('/pricing/price-gpt?expected_version=3'))).toBe(true);
  });

  it('BA1 .136 (366–368): separates upcoming scheduled promotions from current standard pricing and cancels by exact promotion_id with require_scheduled=true', async () => {
    saveLocale('en');
    const orgId = '00000000-0000-4000-8000-000000000188';
    const promoRev = '44444444-4444-4444-8444-444444444444';
    let upcoming: CustomerActivePromotion | null = {
      revision: promoRev,
      version: '4',
      created_at: '2026-12-15T06:00:00Z',
      reason: 'Next month 20% off',
      baseline_revision: 'rev-qwen-1',
      schedule: discountRetailSchedule(GPT_SCHEDULE, 80),
      effective_from: String(Math.floor(Date.UTC(2027, 0, 1, 0, 0, 0) / 1000)),
      effective_until: String(Math.floor(Date.UTC(2027, 0, 31, 23, 59, 59) / 1000)),
      eligibility_until: String(Math.floor(Date.UTC(2027, 0, 31, 23, 59, 59) / 1000)),
      state: 'scheduled',
    };
    const deleteUrls: string[] = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (method === 'GET' && url === `/api/v1/admin/customers/${orgId}/pricing`) {
          return Response.json({
            data: {
              organization_id: orgId,
              organization_name: 'Personal workspace',
              as_of: '1797300000',
              items: [
                {
                  price_id: 'price-qwen',
                  model_alias: 'qwen2.5-0.5b-instruct',
                  currency: 'USD',
                  version: '4',
                  revision: 'rev-qwen-1',
                  published_at: '2026-12-15T00:00:00Z',
                  standard_schedule: GPT_SCHEDULE,
                  active_promotion: upcoming,
                  upcoming_promotion: upcoming,
                },
              ],
            },
          });
        }
        if (method === 'DELETE' && url.includes('/pricing/price-qwen')) {
          deleteUrls.push(url);
          upcoming = null;
          return Response.json({ data: { organization_id: orgId, updated: [] } });
        }
        return Response.json({ error: { message: 'Unexpected' } }, { status: 404 });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <CustomerPricingPanel token="admin-token" organizationId={orgId} customerName="Demo" />
      </MemoryRouter>,
    );

    // 366: Current standard price leads on line 1; upcoming discount sits on its own row with Cancel upcoming promotion
    expect(await screen.findByText(/Current standard price/)).toBeTruthy();
    expect(screen.getByText('Next month 20% off')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Restore standard price' })).toBeNull();

    // 367: Confirmation dialog uses parent display name ("Demo", NEVER "Personal workspace") and never claims a price increase
    await user.click(
      screen.getByRole('button', { name: /Cancel (?:next month|scheduled) promotion/i }),
    );
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('Demo')).toBeTruthy();
    expect(within(dialog).queryByText('Personal workspace')).toBeNull();
    expect(within(dialog).getByText('Standard price, unchanged')).toBeTruthy();
    expect(within(dialog).queryByText(/→/)).toBeNull();

    await user.click(within(dialog).getByRole('button', { name: 'Confirm cancellation' }));
    await waitFor(() => expect(screen.queryByText('Next month 20% off')).toBeNull());
    expect(deleteUrls).toHaveLength(1);
    expect(deleteUrls[0]).toContain(`expected_version=4`);
    expect(deleteUrls[0]).toContain(`promotion_id=${promoRev}`);
    expect(deleteUrls[0]).toContain(`require_scheduled=true`);
  });
});

describe('CustomerDetail', () => {
  it('loads one enriched customer snapshot without cross-org calls and renders Overview, Pricing, and Workspaces & members', async () => {
    saveLocale('en');
    const orgId = '00000000-0000-4000-8000-000000000202';
    const workspaceId = '20000000-0000-4000-8000-000000000202';
    const calls: string[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        calls.push(url);
        if (url === `/api/v1/admin/customers/${orgId}`) {
          return Response.json({
            data: {
              organization_id: orgId,
              organization_name: 'Orbit Labs',
              created_at: '2026-11-15T10:00:00Z',
              owner: { name: 'Alice Lin', email: 'alice@orbit.ai' },
              workspace_count: 1,
              member_count: 2,
              custom_price_count: 0,
              workspaces: [
                { id: workspaceId, name: 'Production', slug: 'orbit-prod', created_at: '2026-11-15T10:05:00Z' },
              ],
              members: [
                {
                  id: '30000000-0000-4000-8000-000000000202',
                  name: 'Alice Lin',
                  email: 'alice@orbit.ai',
                  role: 'owner',
                  project_id: null,
                  created_at: '2026-11-15T10:01:00Z',
                },
                {
                  id: '30000000-0000-4000-8000-000000000203',
                  name: 'Bob Wu',
                  email: 'bob@orbit.ai',
                  role: 'admin',
                  project_id: workspaceId,
                  created_at: '2026-11-16T09:00:00Z',
                },
              ],
              recent_transactions: [
                {
                  id: '40000000-0000-4000-8000-000000000001',
                  kind: 'funding',
                  currency: 'USD',
                  amount_nanos: '300000000000',
                  created_at: '2026-11-20T12:00:00Z',
                  reverses_entry_id: null,
                },
                {
                  id: '40000000-0000-4000-8000-000000000002',
                  kind: 'charge',
                  currency: 'USD',
                  amount_nanos: '-50000000000',
                  created_at: '2026-11-21T14:30:00Z',
                  reverses_entry_id: null,
                },
              ],
              accounts: [
                {
                  currency: 'USD',
                  balance_nanos: '250000000000',
                  credit_limit_nanos: '50000000000',
                  outstanding_nanos: '0',
                  available_nanos: '300000000000',
                  policy_revision: '1',
                  warning_threshold_nanos: null,
                },
              ],
              credits: null,
            },
          });
        }
        if (url === `/api/v1/admin/customers/${orgId}/pricing`) {
          return Response.json({
            data: {
              organization_id: orgId,
              organization_name: 'Orbit Labs',
              as_of: '1763800000',
              items: [
                {
                  price_id: 'price-gpt',
                  model_alias: 'gpt-4o',
                  currency: 'USD',
                  version: '3',
                  revision: 'rev-gpt-3',
                  published_at: '2026-11-20T00:00:00Z',
                  standard_schedule: GPT_SCHEDULE,
                  active_promotion: null,
                },
              ],
            },
          });
        }
        return Response.json({ data: [] });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter initialEntries={[`/admin/customers/${orgId}`]}>
        <CustomerDetail token="admin-token" customerId={orgId} onWorkspaceCreated={vi.fn()} />
      </MemoryRouter>,
    );

    expect(await screen.findByRole('region', { name: 'Orbit Labs' })).toBeTruthy();
    expect(screen.getByText('$250.00')).toBeTruthy();
    expect(screen.getByText('Available to spend: $300.00')).toBeTruthy();
    expect(screen.getByText('Alice Lin')).toBeTruthy();
    expect(screen.getByText('alice@orbit.ai')).toBeTruthy();
    expect(screen.getByText('Top-up')).toBeTruthy();
    expect(screen.getByText('+$300.00')).toBeTruthy();
    expect(screen.getByText('Usage charge')).toBeTruthy();
    expect(screen.getByText('-$50.00')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Top up' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Credit limit' })).toBeTruthy();
    expect(screen.queryByText(orgId)).toBeNull();
    expect(calls.some(url => url.includes('/workspaces') || url.includes('/members'))).toBe(false);

    await user.click(screen.getByRole('tab', { name: 'Pricing' }));
    expect(await screen.findByText('gpt-4o')).toBeTruthy();

    await user.click(screen.getByRole('tab', { name: 'Workspaces & members' }));
    expect((await screen.findByRole('table', { name: 'Customer workspaces' })).classList.contains('customer-access-table')).toBe(true);
    expect(await screen.findByRole('link', { name: 'Production' })).toBeTruthy();
    expect(screen.getByText('/orbit-prod')).toBeTruthy();
    expect(screen.getAllByRole('button', { name: 'Set up access' })).toHaveLength(1);
    expect(screen.queryByRole('button', { name: 'Manage login & password' })).toBeNull();
    expect(screen.getAllByText('alice@orbit.ai').some(node => !node.closest('[hidden]'))).toBe(true);
    expect(screen.getByText('bob@orbit.ai')).toBeTruthy();
    expect(screen.getByText('All workspaces')).toBeTruthy();
  });

  it('names the model once above adjacent period rows, previews untouched next month when editing this month, and cancels next month independently (BB1 .137 / 370–373)', async () => {
    saveLocale('zh-CN');
    const orgId = '00000000-0000-4000-8000-000000000137';
    const now = new Date();
    const thisMonthEnd = Math.floor(
      Date.UTC(now.getUTCFullYear(), now.getUTCMonth() + 1, 0, 23, 59, 59) / 1000,
    );
    const nextYear = now.getUTCFullYear() + Math.floor((now.getUTCMonth() + 1) / 12);
    const nextMonth = (now.getUTCMonth() + 1) % 12;
    const nextMonthStart = Math.floor(Date.UTC(nextYear, nextMonth, 1, 0, 0, 0) / 1000);
    const nextMonthEnd = Math.floor(Date.UTC(nextYear, nextMonth + 1, 0, 23, 59, 59) / 1000);
    const qwenStd: RetailSchedule = {
      kind: 'text',
      prompt_rate: '1000000000',
      completion_rate: '2000000000',
      cached_prompt_rate: null,
      cache_write_prompt_rate: null,
      reasoning_completion_rate: null,
      minimum_charge_nanos: '0',
      request_fee_nanos: '0',
      context_tiers: [],
    };
    let currentPromo: CustomerActivePromotion = {
      revision: 'promo-dec-90',
      version: '2',
      created_at: '2026-12-14T00:00:00Z',
      reason: '本月九折',
      baseline_revision: 'rev-qwen-1',
      schedule: discountRetailSchedule(qwenStd, 90),
      effective_from: String(Math.floor(now.getTime() / 1000) - 3600),
      effective_until: String(thisMonthEnd),
      eligibility_until: String(thisMonthEnd),
      state: 'within_period',
    };
    let nextPromo: CustomerActivePromotion | null = {
      revision: 'promo-jan-80',
      version: '3',
      created_at: '2026-12-14T00:05:00Z',
      reason: '下月八折',
      baseline_revision: 'rev-qwen-1',
      schedule: discountRetailSchedule(qwenStd, 80),
      effective_from: String(nextMonthStart),
      effective_until: String(nextMonthEnd),
      eligibility_until: String(nextMonthEnd),
      state: 'scheduled',
    };
    const deleteUrls: string[] = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (method === 'GET' && url === `/api/v1/admin/customers/${orgId}/pricing`) {
          return Response.json({
            data: {
              organization_id: orgId,
              organization_name: 'Demo',
              as_of: String(Math.floor(now.getTime() / 1000)),
              items: [
                {
                  price_id: 'price-qwen',
                  model_alias: 'qwen2.5-0.5b-instruct',
                  currency: 'USD',
                  version: '3',
                  revision: 'rev-qwen-1',
                  published_at: '2026-12-01T00:00:00Z',
                  standard_schedule: qwenStd,
                  active_promotion: currentPromo,
                  upcoming_promotion: nextPromo,
                  scheduled_promotions: nextPromo ? [nextPromo] : [],
                },
              ],
            },
          });
        }
        if (method === 'PUT' && url === `/api/v1/admin/customers/${orgId}/pricing`) {
          const parsedBody = JSON.parse(String(init?.body ?? '{}')) as {
            items: Array<{ schedule: RetailSchedule; reason?: string }>;
          };
          currentPromo = {
            ...currentPromo,
            revision: 'promo-dec-70',
            version: '4',
            reason: parsedBody.items[0]?.reason ?? '本月七折',
            schedule: parsedBody.items[0].schedule,
          };
          return Response.json({ data: { organization_id: orgId, updated: [] } });
        }
        if (method === 'DELETE') {
          deleteUrls.push(url);
          nextPromo = null;
          return Response.json({ data: { organization_id: orgId, updated: [] } });
        }
        return Response.json({ error: { message: `Unexpected ${method} ${url}` } }, { status: 404 });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <CustomerPricingPanel token="admin-token" organizationId={orgId} customerName="Demo" />
      </MemoryRouter>,
    );

    // 370: Both this month (90%) and next month (80%) are visible under ONE model heading
    expect(await screen.findByText('本月九折')).toBeTruthy();
    expect(screen.getByText('下月八折')).toBeTruthy();
    expect(screen.getAllByText(/Qwen2\.5 0\.5B Instruct/i)).toHaveLength(1);

    // 371: Click Edit on this month -> dialog titles "修改本月价格" and confirms next month stays at 80%
    await user.click(screen.getByRole('button', { name: '修改' }));
    const editDialog = await screen.findByRole('dialog');
    expect(within(editDialog).getByText('修改本月价格')).toBeTruthy();
    expect(within(editDialog).getByText('Demo')).toBeTruthy();
    const textarea = within(editDialog).getByLabelText('约定价格与期限');
    await user.clear(textarea);
    await user.type(textarea, '本月七折');
    expect(within(editDialog).getByText(/仍按约定的八折计费/)).toBeTruthy();
    await user.click(within(editDialog).getByRole('button', { name: '确认修改本月价格' }));

    // 372: After save, this month is 70% AND next month 80% is still intact
    expect(await screen.findByText('本月七折')).toBeTruthy();
    expect(screen.getByText('下月八折')).toBeTruthy();

    // 373: Click Cancel next month -> confirms exact current month rate ("七折，不变") and exact future standard price
    await user.click(screen.getByRole('button', { name: '取消下月优惠' }));
    const cancelDialog = await screen.findByRole('dialog');
    expect(within(cancelDialog).getByText('本月价格')).toBeTruthy();
    expect(within(cancelDialog).getByText('七折，不变')).toBeTruthy();
    expect(within(cancelDialog).getByText(/起按标准价计费。每百万 Token 输入 \$1\.00，输出 \$2\.00。/)).toBeTruthy();
    await user.click(within(cancelDialog).getByRole('button', { name: '确认取消优惠' }));

    await waitFor(() => expect(screen.queryByText('下月八折')).toBeNull());
    expect(screen.getByText('七折')).toBeTruthy();
    expect(deleteUrls[0]).toContain('promotion_id=promo-jan-80');
    expect(deleteUrls[0]).toContain('require_scheduled=true');
  });

  it('layers a temporary override over an ongoing agreement, previews against underlying rate, restores underlying rate on cancel, and omits redundant ongoing subtitle (BD1 .139 / 380–383)', async () => {
    saveLocale('zh-CN');
    const orgId = '00000000-0000-4000-8000-000000000139';
    const now = new Date();
    const nextYear = now.getUTCFullYear() + Math.floor((now.getUTCMonth() + 1) / 12);
    const nextMonth = (now.getUTCMonth() + 1) % 12;
    const nextMonthStart = Math.floor(Date.UTC(nextYear, nextMonth, 1, 0, 0, 0) / 1000);
    const nextMonthEndExclusive = Math.floor(Date.UTC(nextYear, nextMonth + 1, 1, 0, 0, 0) / 1000);
    const ongoingUntil = 253402300799;
    const qwenStd: RetailSchedule = {
      kind: 'text',
      prompt_rate: '1000000000',
      completion_rate: '2000000000',
      cached_prompt_rate: null,
      cache_write_prompt_rate: null,
      reasoning_completion_rate: null,
      minimum_charge_nanos: '0',
      request_fee_nanos: '0',
      context_tiers: [],
    };
    const ongoingPromo: CustomerActivePromotion = {
      id: 'agr-ongoing-90',
      revision: 'agr-ongoing-90',
      version: '8',
      created_at: '2026-12-14T00:00:00Z',
      reason: '长期九折',
      baseline_revision: 'rev-qwen-1',
      schedule: discountRetailSchedule(qwenStd, 90),
      effective_from: String(Math.floor(now.getTime() / 1000) - 3600),
      effective_until: String(ongoingUntil),
      eligibility_until: String(ongoingUntil),
      state: 'within_period',
      is_temporary_override: false,
    };
    let tempOverride: CustomerActivePromotion | null = null;
    const nextMonthLabel = `${nextMonth + 1} 月`;

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (method === 'GET' && url === `/api/v1/admin/customers/${orgId}/pricing`) {
          return Response.json({
            data: {
              organization_id: orgId,
              organization_name: '北辰工作室',
              as_of: String(Math.floor(now.getTime() / 1000)),
              items: [
                {
                  price_id: 'price-qwen',
                  model_alias: 'qwen2.5-0.5b-instruct',
                  currency: 'USD',
                  version: tempOverride ? '9' : '8',
                  revision: 'rev-qwen-1',
                  published_at: '2026-12-01T00:00:00Z',
                  standard_schedule: qwenStd,
                  active_promotion: ongoingPromo,
                  upcoming_promotion: tempOverride,
                  scheduled_promotions: tempOverride ? [tempOverride] : [],
                  agreements: tempOverride ? [ongoingPromo, tempOverride] : [ongoingPromo],
                },
              ],
            },
          });
        }
        if (method === 'PUT' && url === `/api/v1/admin/customers/${orgId}/pricing`) {
          const parsedBody = JSON.parse(String(init?.body ?? '{}')) as {
            items: Array<{ schedule: RetailSchedule; effective_from?: number; effective_until?: number; reason?: string }>;
          };
          expect(parsedBody.items[0].effective_from).toBe(nextMonthStart);
          expect(parsedBody.items[0].effective_until).toBe(nextMonthEndExclusive);
          tempOverride = {
            id: 'agr-next-80',
            revision: 'agr-next-80',
            version: '9',
            created_at: '2026-12-14T00:05:00Z',
            reason: parsedBody.items[0].reason ?? '下月八折',
            baseline_revision: 'rev-qwen-1',
            schedule: parsedBody.items[0].schedule,
            effective_from: String(nextMonthStart),
            effective_until: String(nextMonthEndExclusive),
            eligibility_until: String(nextMonthEndExclusive),
            state: 'scheduled',
            is_temporary_override: true,
            fallback_schedule: ongoingPromo.schedule,
            fallback_reason: ongoingPromo.reason,
          };
          return Response.json({ data: { organization_id: orgId, updated: [] } });
        }
        if (method === 'DELETE') {
          tempOverride = null;
          return Response.json({ data: { organization_id: orgId, updated: [] } });
        }
        return Response.json({ error: { message: `Unexpected ${method} ${url}` } }, { status: 404 });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <CustomerPricingPanel token="admin-token" organizationId={orgId} customerName="北辰工作室" />
      </MemoryRouter>,
    );

    // 383 baseline: Ongoing agreement shown without redundant "变更前持续生效" subtitle
    expect(await screen.findByText('长期有效')).toBeTruthy();
    expect(screen.queryByText('变更前持续生效')).toBeNull();

    // 380: Enter "下月八折" -> diffs from underlying 90% ($0.90 -> $0.80, NOT $1.00 -> $0.80)
    await user.click(screen.getByRole('button', { name: '修改' }));
    const editDialog = await screen.findByRole('dialog');
    const textarea = within(editDialog).getByLabelText('约定价格与期限');
    await user.clear(textarea);
    await user.type(textarea, '下月八折');
    expect(within(editDialog).getByText(/\$0\.90.*→.*\$0\.80/)).toBeTruthy();
    expect(within(editDialog).getByText(/本月仍是九折。.*起自动恢复九折。/)).toBeTruthy();
    await user.click(within(editDialog).getByRole('button', { name: `确认 ${nextMonthLabel} 生效` }));

    // 381: Ongoing 90% + temporary next-month 80% ("仅 X 月八折"), NO split tail row!
    expect(await screen.findByText('长期九折')).toBeTruthy();
    expect(screen.getByText(`仅 ${nextMonthLabel}八折`)).toBeTruthy();

    // 382: Cancel temporary override -> confirms returning to underlying 90% ($0.80 -> $0.90)
    await user.click(screen.getByRole('button', { name: `取消 ${nextMonthLabel} 优惠` }));
    const cancelDialog = await screen.findByRole('dialog');
    expect(within(cancelDialog).getByText(`取消 ${nextMonthLabel} 优惠`)).toBeTruthy();
    expect(within(cancelDialog).getByText(`取消后，${nextMonthLabel}也按长期约定的九折计费。`)).toBeTruthy();
    expect(within(cancelDialog).getByText(/\$0\.80.*→.*\$0\.90/)).toBeTruthy();
    await user.click(within(cancelDialog).getByRole('button', { name: '确认取消优惠' }));

    // 383: After cancel, single ongoing 90% remains with no temporary override and no redundant subtitle
    await waitFor(() => expect(screen.queryByText(`仅 ${nextMonthLabel}八折`)).toBeNull());
    expect(screen.getByText('长期有效')).toBeTruthy();
    expect(screen.queryByText('变更前持续生效')).toBeNull();
  });
});
