// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { ContextTierFields } from '../../../app/features/retail-pricing/text-rate-band';
import { checkedTiers, ratesFrom } from '../../../app/features/retail-pricing/text-terms';
import { TextStandardEditor } from '../../../app/features/retail-pricing/text-editor';
import type { RetailPriceRecord } from '@niu-io/sdk/admin';

vi.mock('../../../app/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({ currency: 'USD' }),
}));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  localStorage.clear();
});

it('disables unchanged revisions, blocks Enter inside fields, and publishes edited text prices without requiring an explanatory note (BS1 440–441)', async () => {
  localStorage.setItem('niu-dashboard-locale', 'en');
  const previous = {
    price_id: 'price-1',
    revision: 'rev-1',
    published_at: '2026-12-15T00:00:00Z',
    model_alias: 'fixture',
    currency: 'USD',
    version: '1',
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
  } as RetailPriceRecord;
  const fetchMock = vi.fn().mockResolvedValue(
    Response.json({ data: { price_id: 'fixture', revision: 'fixture', version: '2' } }),
  );
  vi.stubGlobal('fetch', fetchMock);
  const saved = vi.fn();
  const user = userEvent.setup();
  render(
    <MemoryRouter>
      <TextStandardEditor token="fixture" previous={previous} onClose={() => {}} onSaved={saved} />
    </MemoryRouter>,
  );

  // Unchanged revision -> Publish new price MUST be disabled!
  const publishBtn = screen.getByRole('button', { name: 'Publish new price' }) as HTMLButtonElement;
  expect(publishBtn.disabled).toBe(true);

  const inputField = screen.getByLabelText('Input') as HTMLInputElement;
  await user.clear(inputField);
  await user.type(inputField, '1.25{Enter}');

  // Pressing Enter inside the field MUST NOT submit!
  expect(fetchMock).not.toHaveBeenCalled();
  expect(publishBtn.disabled).toBe(false);

  // Explicit click on Publish new price commits with empty optional note
  await user.click(publishBtn);
  await waitFor(() => expect(saved).toHaveBeenCalledOnce());
  expect(JSON.parse(fetchMock.mock.calls[0][1].body).reason).toBe('');
});

it('requires explicit confirmation before publishing a zero customer rate', async () => {
  localStorage.setItem('niu-dashboard-locale', 'en');
  const previous = {
    price_id: 'price-zero',
    revision: 'rev-1',
    published_at: '2026-12-15T00:00:00Z',
    model_alias: 'qiniu/deepseek-v4.1-flash',
    currency: 'USD',
    version: '1',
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
  } as RetailPriceRecord;
  const fetchMock = vi.fn().mockResolvedValue(
    Response.json({ data: { price_id: 'p1', revision: 'r2', version: '2' } }),
  );
  vi.stubGlobal('fetch', fetchMock);
  const saved = vi.fn();
  const user = userEvent.setup();
  render(
    <MemoryRouter>
      <TextStandardEditor token="fixture" previous={previous} onClose={() => {}} onSaved={saved} />
    </MemoryRouter>,
  );
  const inputField = screen.getByLabelText('Input');
  await user.clear(inputField);
  await user.type(inputField, '0');

  const submit = screen.getByRole('button', { name: 'Publish new price' }) as HTMLButtonElement;
  expect(submit.disabled).toBe(true);
  await user.click(screen.getByRole('checkbox', { name: /Confirm zero-priced base rates/i }));
  expect(submit.disabled).toBe(false);
  await user.click(submit);
  await waitFor(() => expect(saved).toHaveBeenCalledOnce());
});

it('reserves zero for the base band and caps additional context bands at 32', () => {
  const rates = ratesFrom({ prompt_rate: '0', completion_rate: '0' });
  const tiers = Array.from({ length: 32 }, (_, index) => ({
    minimum_input_tokens: String(index + 1),
    rates,
  }));
  expect(() => checkedTiers([{ minimum_input_tokens: '0', rates }])).toThrow();
  expect(checkedTiers(tiers)[0].minimum_input_tokens).toBe('1');
  render(<ContextTierFields tiers={tiers} setTiers={() => {}} locked={false} />);
  expect((screen.getByRole('button', { name: 'Add tier' }) as HTMLButtonElement).disabled).toBe(true);
});
