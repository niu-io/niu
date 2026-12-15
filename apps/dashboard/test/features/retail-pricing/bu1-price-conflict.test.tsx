// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { TextStandardEditor } from '../../../app/features/retail-pricing/text-editor';
import { MediaStandardEditor } from '../../../app/features/retail-pricing/media-editor';
import { reconcileTextPriceConflict } from '../../../app/features/retail-pricing/price-conflict';
import type { RetailPriceRecord } from '@niu-io/sdk/admin';

vi.mock('../../../app/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({ currency: 'USD' }),
}));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  localStorage.clear();
});

function makeTextRecord(overrides?: {
  version?: string;
  revision?: string;
  prompt_rate?: string;
  completion_rate?: string;
  cached_prompt_rate?: string | null;
  request_fee_nanos?: string;
  matches_current_revision?: boolean;
}): RetailPriceRecord {
  return {
    price_id: 'price-qwen-usd',
    revision: overrides?.revision ?? 'rev-1',
    published_at: '2026-12-15T00:00:00Z',
    model_alias: 'Qwen2.5 0.5B Instruct',
    currency: 'USD',
    version: overrides?.version ?? '1',
    schedule: {
      kind: 'text',
      prompt_rate: overrides?.prompt_rate ?? '1000000000',
      completion_rate: overrides?.completion_rate ?? '2000000000',
      cached_prompt_rate: overrides?.cached_prompt_rate ?? null,
      cache_write_prompt_rate: null,
      reasoning_completion_rate: null,
      request_fee_nanos: overrides?.request_fee_nanos ?? '0',
      minimum_charge_nanos: '0',
      context_tiers: [],
    },
    latest_charge: {
      activity_id: 'act-1',
      created_at: '2026-12-15T00:10:00Z',
      currency: 'USD',
      amount_nanos: '54000',
      billed_standard_revision: 'rev-1',
      matches_current_revision: overrides?.matches_current_revision ?? true,
      breakdown: {
        lines: [
          {
            kind: 'input',
            tokens: '42',
            rate_nanos_per_million: '1000000000',
            amount_nanos: '42000',
            cached_tokens_included_at_same_rate: null,
          },
          {
            kind: 'output',
            tokens: '6',
            rate_nanos_per_million: '2000000000',
            amount_nanos: '12000',
            cached_tokens_included_at_same_rate: null,
          },
        ],
        minimum_adjustment_nanos: '0',
        total_nanos: '54000',
        cached_prompt_tokens_included_in_input: null,
      },
    },
  } as RetailPriceRecord;
}

describe('BU1 (.162, 446–447): Automatic in-place conflict reconciliation for commercial price editors', () => {
  it('446: reconciles divergent 409 conflict ($1.00 -> server $1.25 vs draft $1.75), preserves draft & untouched hidden terms, recomputes diff, and publishes v3 only on explicit approval', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    const v1 = makeTextRecord({ version: '1', revision: 'rev-1', prompt_rate: '1000000000' });
    const v2 = makeTextRecord({
      version: '2',
      revision: 'rev-2',
      prompt_rate: '1250000000',
      request_fee_nanos: '5000000', // untouched hidden fee added by other operator!
      matches_current_revision: false,
    });
    // Remove request fee on a second check? No — let's test the exact 446 numbers ($1.25 -> $1.75, $0.0000645 -> $0.0000855) cleanly first, then hidden-field merge separately!
    const v2Exact = makeTextRecord({
      version: '2',
      revision: 'rev-2',
      prompt_rate: '1250000000',
      matches_current_revision: false,
    });

    const posts: Array<Record<string, unknown>> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        if (init?.method === 'POST' && url.includes('/api/v1/admin/pricing/standard-prices')) {
          const body = JSON.parse(String(init.body)) as Record<string, unknown>;
          posts.push(body);
          if (posts.length === 1) {
            return Response.json(
              { error: { code: 'conflict', message: 'Stale version' } },
              { status: 409 },
            );
          }
          return Response.json({
            data: { price_id: 'price-qwen-usd', revision: 'rev-3', version: '3' },
          });
        }
        if (url.includes('/api/v1/admin/pricing/standard-prices')) {
          return Response.json({ data: [v2Exact], next_after: null });
        }
        return Response.json({ data: [] });
      }),
    );

    const onSaved = vi.fn();
    const onBaselineRefreshed = vi.fn();
    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <TextStandardEditor
          token="admin-tok"
          previous={v1}
          onClose={() => {}}
          onSaved={onSaved}
          onBaselineRefreshed={onBaselineRefreshed}
        />
      </MemoryRouter>,
    );

    const inputField = screen.getByLabelText('输入') as HTMLInputElement;
    await user.clear(inputField);
    await user.type(inputField, '1.75');

    // Before conflict, diff is from $1.00 -> $1.75
    expect(screen.getByTestId('price-change-impact').textContent).toContain('输入单价从 $1.00 调至 $1.75');

    // Explicit click triggers 409 -> automatic reconciliation against v2 ($1.25)
    await user.click(screen.getByRole('button', { name: '发布新价格' }));

    const notice = await screen.findByTestId('price-conflict-notice');
    expect(notice.textContent).toBe('输入单价已更新为 $1.25。你的修改尚未发布。');
    expect(onBaselineRefreshed).toHaveBeenCalledOnce();
    expect(onSaved).not.toHaveBeenCalled();

    // No close-and-reload lock, no raw English fallback
    expect(document.body.textContent).not.toContain('Close and refresh');
    expect(document.body.textContent).not.toContain('Stale version');

    // User's draft stays 1.75 and editable
    expect(inputField.value).toBe('1.75');
    expect(inputField.disabled).toBe(false);

    // Impact diff is recomputed against the LIVE $1.25 baseline -> $0.0000645 to $0.0000855
    const impact = screen.getByTestId('price-change-impact');
    expect(impact.textContent).toContain('输入单价从 $1.25 调至 $1.75');
    expect(impact.textContent).toContain('$0.0000645');
    expect(impact.textContent).toContain('$0.0000855');

    // Pressing Enter inside the field still does NOT auto-publish!
    await user.type(inputField, '{Enter}');
    expect(posts).toHaveLength(1);

    // Explicit activation of Publish new price commits v3 with new expected_version=2 and new idempotency_key
    await user.click(screen.getByRole('button', { name: '发布新价格' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
    expect(posts).toHaveLength(2);
    expect(posts[0].expected_version).toBe('1');
    expect(posts[1].expected_version).toBe('2');
    expect(posts[1].idempotency_key).not.toBe(posts[0].idempotency_key);
    expect((posts[1].schedule as { prompt_rate: string }).prompt_rate).toBe('1750000000');
    void v2;
  });

  it('446: adopts untouched fields including hidden pricing (cache read & request fee) from the new server version while preserving user edits', () => {
    const v1 = makeTextRecord({
      version: '1',
      revision: 'rev-1',
      prompt_rate: '1000000000',
      completion_rate: '2000000000',
      cached_prompt_rate: null,
      request_fee_nanos: '0',
    });
    const v2 = makeTextRecord({
      version: '2',
      revision: 'rev-2',
      prompt_rate: '1250000000',
      completion_rate: '2500000000',
      cached_prompt_rate: '250000000',
      request_fee_nanos: '1000000',
    });

    const outcome = reconcileTextPriceConflict({
      previousBaseline: v1,
      latestRecord: v2,
      expectedIdentity: { model_alias: 'Qwen2.5 0.5B Instruct', currency: 'USD' },
      draft: {
        rates: {
          prompt_rate: '1.75', // edited by this draft
          completion_rate: '2', // untouched
          cached_prompt_rate: '', // untouched hidden term
          cache_write_prompt_rate: '',
          reasoning_completion_rate: '',
        },
        fee: '0', // untouched hidden fee
        minimum: '0',
        tiers: [],
      },
      locale: 'zh-CN',
    });

    expect(outcome.status).toBe('divergent');
    if (outcome.status === 'divergent') {
      expect(outcome.rebasedRates.prompt_rate).toBe('1.75');
      expect(outcome.rebasedRates.completion_rate).toBe('2.5');
      expect(outcome.rebasedRates.cached_prompt_rate).toBe('0.25');
      expect(outcome.rebasedFee).toBe('0.001');
    }
  });

  it('447: shows already-effective state with Done button and zero extra write when another session already published the same target price', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    const v1 = makeTextRecord({ version: '1', revision: 'rev-1', prompt_rate: '1000000000' });
    const v2 = makeTextRecord({
      version: '2',
      revision: 'rev-2',
      prompt_rate: '1250000000',
      matches_current_revision: false,
    });

    let postCount = 0;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        if (init?.method === 'POST' && url.includes('/api/v1/admin/pricing/standard-prices')) {
          postCount += 1;
          return Response.json({ error: { code: 'conflict', message: 'Stale version' } }, { status: 409 });
        }
        return Response.json({ data: [v2], next_after: null });
      }),
    );

    const onClose = vi.fn();
    const onSaved = vi.fn();
    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <TextStandardEditor token="admin-tok" previous={v1} onClose={onClose} onSaved={onSaved} />
      </MemoryRouter>,
    );

    const inputField = screen.getByLabelText('输入') as HTMLInputElement;
    await user.clear(inputField);
    await user.type(inputField, '1.25');
    await user.click(screen.getByRole('button', { name: '发布新价格' }));

    const doneMsg = await screen.findByTestId('price-already-effective');
    expect(doneMsg.textContent).toBe('当前价格已与你填写的一致，无需再次发布。');
    expect(screen.queryByRole('button', { name: '发布新价格' })).toBeNull();

    await user.click(screen.getByRole('button', { name: '完成' }));
    expect(onClose).toHaveBeenCalledWith(false, true);
    expect(onSaved).not.toHaveBeenCalled();
    expect(postCount).toBe(1);
  });

  it('447: recovers automatically on reconnect when the 409 reload transiently fails while preserving the draft and hiding stale estimates', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    const v1 = makeTextRecord({ version: '1', revision: 'rev-1', prompt_rate: '1000000000' });
    const v2 = makeTextRecord({
      version: '2',
      revision: 'rev-2',
      prompt_rate: '1250000000',
      matches_current_revision: false,
    });

    let getCount = 0;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (_input: RequestInfo | URL, init?: RequestInit) => {
        if (init?.method === 'POST') {
          return Response.json({ error: { code: 'conflict', message: 'Stale version' } }, { status: 409 });
        }
        getCount += 1;
        if (getCount === 1) {
          throw new TypeError('Failed to fetch');
        }
        return Response.json({ data: [v2], next_after: null });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <TextStandardEditor token="admin-tok" previous={v1} onClose={() => {}} onSaved={() => {}} />
      </MemoryRouter>,
    );

    const inputField = screen.getByLabelText('输入') as HTMLInputElement;
    await user.clear(inputField);
    await user.type(inputField, '1.75');
    await user.click(screen.getByRole('button', { name: '发布新价格' }));

    // Transient reload failure preserves draft, hides obsolete estimate, and shows localized retrying copy
    const retrying = await screen.findByTestId('price-conflict-reconciling');
    expect(retrying.textContent).toContain('已保留你的修改，正在自动重试');
    expect(screen.queryByTestId('price-change-impact')).toBeNull();
    expect(inputField.value).toBe('1.75');

    // Network reconnect triggers immediate automatic reconciliation without page refresh!
    fireEvent(window, new Event('online'));

    const notice = await screen.findByTestId('price-conflict-notice');
    expect(notice.textContent).toBe('输入单价已更新为 $1.25。你的修改尚未发布。');
    expect(screen.getByTestId('price-change-impact').textContent).toContain('输入单价从 $1.25 调至 $1.75');
  });

  it('447: reconciles ambiguous 503 timeout using the exact original publication identity before permitting any new mutation', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    const v1 = makeTextRecord({ version: '1', revision: 'rev-1', prompt_rate: '1000000000' });
    const bodies: Array<Record<string, unknown>> = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (_input: RequestInfo | URL, init?: RequestInit) => {
        if (init?.method === 'POST') {
          bodies.push(JSON.parse(String(init.body)) as Record<string, unknown>);
          if (bodies.length === 1) {
            return Response.json({ error: { message: 'Gateway timeout' } }, { status: 503 });
          }
          return Response.json({
            data: { price_id: 'price-qwen-usd', revision: 'rev-2', version: '2' },
          });
        }
        return Response.json({ data: [v1], next_after: null });
      }),
    );

    const onSaved = vi.fn();
    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <TextStandardEditor token="admin-tok" previous={v1} onClose={() => {}} onSaved={onSaved} />
      </MemoryRouter>,
    );

    const inputField = screen.getByLabelText('输入') as HTMLInputElement;
    await user.clear(inputField);
    await user.type(inputField, '1.75');
    await user.click(screen.getByRole('button', { name: '发布新价格' }));

    const retrying = await screen.findByTestId('price-uncertain-retrying');
    expect(retrying.textContent).toContain('已保留你填写的内容，正在自动重试原请求');
    expect(inputField.disabled).toBe(true); // Cannot start a divergent mutation while original identity is unresolved

    // Network recovery retries exact same idempotency_key + expected_version
    fireEvent(window, new Event('online'));
    await waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
    expect(bodies).toHaveLength(2);
    expect(bodies[1].idempotency_key).toBe(bodies[0].idempotency_key);
    expect(bodies[1].expected_version).toBe('1');
  });

  it('446/447: reconciles MediaStandardEditor 409 conflicts in place with already-effective Done state', async () => {
    localStorage.setItem('niu-dashboard-locale', 'zh-CN');
    const mediaV1 = {
      price_id: 'media-price-1',
      revision: 'rev-1',
      published_at: '2026-12-15T00:00:00Z',
      model_alias: 'video-pro',
      currency: 'USD',
      version: '1',
      schedule: {
        kind: 'media',
        dimensions: { model: 'video-pro', channel: 'direct', resolution: '720p', reference_video: false },
        meter: 'seconds',
        decimal_places: 2,
        amount_units: '100',
        per_quantity: { numerator: '1', denominator: '1' },
        minimum_quantity: { numerator: '0', denominator: '1' },
        rounding: 'HalfEven',
      },
    } as RetailPriceRecord;
    const mediaV2 = {
      ...mediaV1,
      revision: 'rev-2',
      version: '2',
      schedule: { ...mediaV1.schedule, amount_units: '125' },
    } as RetailPriceRecord;

    vi.stubGlobal(
      'fetch',
      vi.fn(async (_input: RequestInfo | URL, init?: RequestInit) => {
        if (init?.method === 'POST') {
          return Response.json({ error: { code: 'conflict', message: 'Stale' } }, { status: 409 });
        }
        return Response.json({ data: [mediaV2], next_after: null });
      }),
    );

    const onClose = vi.fn();
    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <MediaStandardEditor token="admin-tok" previous={mediaV1} onClose={onClose} onSaved={() => {}} />
      </MemoryRouter>,
    );

    const priceInput = screen.getByLabelText(/USD/) as HTMLInputElement;
    await user.clear(priceInput);
    await user.type(priceInput, '1.25');
    await user.click(screen.getByRole('button', { name: '发布媒体标准价' }));

    await screen.findByText('当前价格已与你填写的一致，无需再次发布。');
    await user.click(screen.getByRole('button', { name: '完成' }));
    expect(onClose).toHaveBeenCalledWith(false, true);
  });
});
