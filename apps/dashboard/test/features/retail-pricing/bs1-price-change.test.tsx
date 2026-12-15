// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TextStandardEditor } from '../../../app/features/retail-pricing/text-editor';
import { MediaStandardEditor } from '../../../app/features/retail-pricing/media-editor';
import type { RetailPriceRecord } from '@niu-io/sdk/admin';
import { saveLocale } from '../../../app/shell/ui-locale';

vi.mock('../../../app/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({ currency: 'USD' }),
}));

function makePreviousPrice(overrides: Partial<RetailPriceRecord> = {}): RetailPriceRecord {
  return {
    price_id: 'price-qwen25',
    revision: 'rev-1',
    version: '1',
    model_alias: 'Qwen2.5 0.5B Instruct',
    currency: 'USD',
    published_at: '2026-12-15T00:00:00Z',
    schedule: {
      kind: 'text',
      prompt_rate: '1000000000',
      completion_rate: '2000000000',
      cached_prompt_rate: null,
      cache_write_prompt_rate: null,
      reasoning_completion_rate: null,
      request_fee_nanos: '0',
      minimum_charge_nanos: '0',
      context_tiers: [],
    },
    latest_charge: {
      model_alias: 'Qwen2.5 0.5B Instruct',
      workspace_name: 'Default',
      billed_at: '2026-12-15T02:21:06Z',
      currency: 'USD',
      amount_nanos: '54000',
      matches_current_revision: true,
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
    ...overrides,
  };
}

describe('BS1 (.159 P0, 440–441) safe standard price changes', () => {
  beforeEach(() => {
    localStorage.clear();
    saveLocale('zh-CN');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('440–441: disables unchanged publish, blocks Enter/IME Enter in fields, shows live diff + exact $0.000054 -> $0.0000645 comparison, and publishes ONLY on explicit activation', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      Response.json({ data: { price_id: 'price-qwen25', revision: 'rev-2', version: '2' } }),
    );
    vi.stubGlobal('fetch', fetchMock);
    const onSaved = vi.fn();
    const user = userEvent.setup();

    render(
      <MemoryRouter>
        <TextStandardEditor
          token="admin-token"
          previous={makePreviousPrice()}
          onClose={vi.fn()}
          onSaved={onSaved}
        />
      </MemoryRouter>,
    );

    // 440: Model, currency/unit named once; Publish new price disabled while unchanged
    expect(screen.getByRole('heading', { name: '调整价格' })).toBeTruthy();
    expect(screen.getByText('Qwen2.5 0.5B Instruct')).toBeTruthy();
    expect(screen.getByText('美元 / 每百万 Token')).toBeTruthy();
    expect(screen.getByText('新标准价发布后立即生效，仅影响新请求。')).toBeTruthy();
    const publishBtn = screen.getByRole('button', { name: '发布新价格' }) as HTMLButtonElement;
    expect(publishBtn.disabled).toBe(true);
    expect(screen.queryByTestId('price-change-impact')).toBeNull();

    // Edit input rate 1.00 -> 1.25 and press Enter (normal AND IME keydown) -> MUST NOT publish!
    const inputField = screen.getByLabelText('输入') as HTMLInputElement;
    await user.clear(inputField);
    await user.type(inputField, '1.25');
    fireEvent.keyDown(inputField, { key: 'Enter', isComposing: true });
    fireEvent.keyDown(inputField, { key: 'Enter' });
    fireEvent.submit(inputField.closest('form')!);
    expect(fetchMock).not.toHaveBeenCalled();

    // 441: Live diff lists ONLY changed input rate + exact 42/6 -> $0.000054 -> $0.0000645 impact (no customer name leaked!)
    const impact = screen.getByTestId('price-change-impact');
    expect(impact.textContent).toContain('输入单价从 $1.00 调至 $1.25');
    expect(impact.textContent).not.toContain('输出单价');
    expect(impact.textContent).toContain('上次输入 42、输出 6 个 Token。相同用量预计从 $0.000054 变为 $0.0000645。');
    expect(impact.textContent).not.toContain('Default');

    // Explicit click on Publish new price commits v2 once
    expect(publishBtn.disabled).toBe(false);
    await user.click(publishBtn);
    await waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const body = JSON.parse(fetchMock.mock.calls[0][1].body);
    expect(body.expected_version).toBe('1');
    expect(body.schedule.prompt_rate).toBe('1250000000');
    expect(body.schedule.completion_rate).toBe('2000000000');
  });

  it('440–441: omits usage example when no compatible snapshot exists, preserves hidden extra terms, and retains draft on HTTP 409 conflict', async () => {
    const previous = makePreviousPrice({
      latest_charge: null,
      schedule: {
        kind: 'text',
        prompt_rate: '1000000000',
        completion_rate: '2000000000',
        cached_prompt_rate: '250000000',
        cache_write_prompt_rate: null,
        reasoning_completion_rate: null,
        request_fee_nanos: '1000',
        minimum_charge_nanos: '0',
        context_tiers: [],
      },
    });
    const serverV2 = {
      ...previous,
      revision: 'rev-2',
      version: '2',
      schedule: {
        ...previous.schedule,
        kind: 'text' as const,
        prompt_rate: '1200000000',
      },
    };
    const postBodies: Array<Record<string, unknown>> = [];
    const fetchMock = vi.fn(async (_input: RequestInfo | URL, init?: RequestInit) => {
      if (init?.method === 'POST') {
        postBodies.push(JSON.parse(String(init.body)) as Record<string, unknown>);
        return Response.json({ error: { message: 'Version conflict' } }, { status: 409 });
      }
      return Response.json({ data: [serverV2], next_after: null });
    });
    vi.stubGlobal('fetch', fetchMock);
    const user = userEvent.setup();

    render(
      <MemoryRouter>
        <TextStandardEditor
          token="admin-token"
          previous={previous}
          onClose={vi.fn()}
          onSaved={vi.fn()}
        />
      </MemoryRouter>,
    );

    // Folded extra charge summary shows 2 active hidden items
    expect(screen.getByText('· 已配置 2 项')).toBeTruthy();

    const inputField = screen.getByLabelText('输入') as HTMLInputElement;
    await user.clear(inputField);
    await user.type(inputField, '1.255');

    const impact = screen.getByTestId('price-change-impact');
    expect(impact.textContent).toContain('输入单价从 $1.00 调至 $1.255');
    expect(impact.textContent).not.toContain('相同用量');

    // Submit triggers 409 -> preserves hidden cached_prompt_rate + request_fee AND reconciles in place keeping user's '1.255'!
    await user.click(screen.getByRole('button', { name: '发布新价格' }));
    await screen.findByTestId('price-conflict-notice');
    expect(postBodies).toHaveLength(1);
    const sent = postBodies[0] as { schedule: { cached_prompt_rate: string; request_fee_nanos: string } };
    expect(sent.schedule.cached_prompt_rate).toBe('250000000');
    expect(sent.schedule.request_fee_nanos).toBe('1000');
    expect(inputField.value).toBe('1.255');
  });

  it('sibling MediaStandardEditor blocks Enter inside price inputs and disables unchanged revisions', async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    const previous: RetailPriceRecord = {
      price_id: 'media-1',
      revision: 'mrev-1',
      version: '1',
      model_alias: 'video-model',
      currency: 'USD',
      published_at: '2026-12-15T00:00:00Z',
      schedule: {
        kind: 'media',
        dimensions: { model: 'video-model', channel: 'ark', resolution: '720p', reference_video: false },
        meter: 'seconds',
        decimal_places: 2,
        amount_units: '125',
        per_quantity: { numerator: '1', denominator: '1' },
        minimum_quantity: { numerator: '0', denominator: '1' },
        rounding: 'HalfEven',
      },
    };
    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <MediaStandardEditor token="admin-token" previous={previous} onClose={vi.fn()} onSaved={vi.fn()} />
      </MemoryRouter>,
    );

    const publishBtn = screen.getByRole('button', { name: /发布媒体标准价|Publish media standard/ }) as HTMLButtonElement;
    expect(publishBtn.disabled).toBe(true);

    const priceInput = screen.getByLabelText(/销售价格|Selling price/);
    await user.clear(priceInput);
    await user.type(priceInput, '1.50{Enter}');
    expect(fetchMock).not.toHaveBeenCalled();
    expect(publishBtn.disabled).toBe(false);
  });
});
