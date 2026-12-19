import {afterEach,expect,it,vi} from 'vitest';
import {cleanup,render,screen,waitFor} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import {MemoryRouter} from 'react-router';
import {ContextTierFields} from '../../../app/features/retail-pricing/text-rate-band';
import {checkedTiers, ratesFrom} from '../../../app/features/retail-pricing/text-terms';
import {TextStandardEditor} from '../../../app/features/retail-pricing/text-editor';
import type {RetailPriceRecord} from '@niu-io/sdk/admin';
vi.mock('../../../app/shell/platform-currency',()=>({usePlatformCurrency:()=>({currency:'USD'})}));
afterEach(()=>{cleanup();vi.unstubAllGlobals();});
it('publishes existing text prices without requiring an explanatory note',async()=>{
 const previous={model_alias:'fixture',currency:'USD',version:'1',schedule:{kind:'text',prompt_rate:'1000000000',completion_rate:'2000000000',request_fee_nanos:'0',minimum_charge_nanos:'0',context_tiers:[]}} as RetailPriceRecord;
 const fetchMock=vi.fn().mockResolvedValue(Response.json({data:{price_id:'fixture',revision:'fixture',version:'2'}}));vi.stubGlobal('fetch',fetchMock);
 const saved=vi.fn();render(<MemoryRouter><TextStandardEditor token="fixture" previous={previous} onClose={()=>{}} onSaved={saved}/></MemoryRouter>);
 expect((screen.getByLabelText('Note (optional)') as HTMLInputElement).value).toBe('');
 await userEvent.setup().click(screen.getByRole('button',{name:'Publish standard price'}));
 await waitFor(()=>expect(saved).toHaveBeenCalledOnce());
 expect(JSON.parse(fetchMock.mock.calls[0][1].body).reason).toBe('');
});

it('requires explicit confirmation before publishing a zero customer rate', async () => {
  const previous = {
    model_alias: 'qiniu/deepseek-v4.1-flash',
    currency: 'USD',
    version: '1',
    schedule: { kind: 'text', prompt_rate: '0', completion_rate: '0', request_fee_nanos: '0', minimum_charge_nanos: '0', context_tiers: [] },
  } as RetailPriceRecord;
  const fetchMock = vi.fn().mockResolvedValue(Response.json({ data: { price_id: 'p1', revision: 'r2', version: '2' } }));
  vi.stubGlobal('fetch', fetchMock);
  const saved = vi.fn();
  const user = userEvent.setup();
  render(<MemoryRouter><TextStandardEditor token="fixture" previous={previous} onClose={() => {}} onSaved={saved} /></MemoryRouter>);
  const submit = screen.getByRole('button', { name: 'Publish standard price' }) as HTMLButtonElement;
  expect(submit.disabled).toBe(true);
  await user.click(screen.getByRole('checkbox', { name: /confirm this \$0\.00/i }));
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

it('blocks Enter inside rate inputs from publishing and shows inline diff before explicit button activation', async () => {
  const previous = {
    model_alias: 'google/gemini-2.5-flash',
    currency: 'USD',
    version: '1',
    schedule: { kind: 'text', prompt_rate: '1000000000', completion_rate: '2000000000', request_fee_nanos: '0', minimum_charge_nanos: '0', context_tiers: [] },
  } as RetailPriceRecord;
  const fetchMock = vi.fn().mockResolvedValue(Response.json({ data: { price_id: 'p1', revision: 'r2', version: '2' } }));
  vi.stubGlobal('fetch', fetchMock);
  const saved = vi.fn();
  const user = userEvent.setup();
  render(<MemoryRouter><TextStandardEditor token="fixture" previous={previous} onClose={() => {}} onSaved={saved} /></MemoryRouter>);
  const inputRate = screen.getByLabelText(/Input \/ 1M tokens/i);
  await user.clear(inputRate);
  await user.type(inputRate, '1.75{Enter}');
  expect(fetchMock).not.toHaveBeenCalled();
  expect(screen.getByTestId('text-editor-diff-summary').textContent).toContain('$1.75');
  await user.click(screen.getByRole('button', { name: 'Publish standard price' }));
  await waitFor(() => expect(saved).toHaveBeenCalledOnce());
  expect(fetchMock).toHaveBeenCalledTimes(1);
});

it('auto-rebases on 409 conflict while preserving draft and detects already-equivalent active price', async () => {
  const previous = {
    price_id: 'p1',
    model_alias: 'google/gemini-2.5-flash',
    currency: 'USD',
    version: '1',
    schedule: { kind: 'text', prompt_rate: '1000000000', completion_rate: '2000000000', request_fee_nanos: '0', minimum_charge_nanos: '0', context_tiers: [] },
  } as RetailPriceRecord;
  const latestV2 = {
    price_id: 'p1',
    model_alias: 'google/gemini-2.5-flash',
    currency: 'USD',
    version: '2',
    schedule: { kind: 'text', prompt_rate: '1250000000', completion_rate: '2000000000', request_fee_nanos: '0', minimum_charge_nanos: '0', context_tiers: [] },
  } as RetailPriceRecord;
  const fetchMock = vi.fn()
    .mockResolvedValueOnce(Response.json({ error: { message: 'Version conflict' } }, { status: 409 }))
    .mockResolvedValueOnce(Response.json({ data: [latestV2], next_after: null }))
    .mockResolvedValueOnce(Response.json({ data: { price_id: 'p1', revision: 'r3', version: '3' } }));
  vi.stubGlobal('fetch', fetchMock);
  const saved = vi.fn();
  const user = userEvent.setup();
  render(<MemoryRouter><TextStandardEditor token="fixture" previous={previous} onClose={() => {}} onSaved={saved} /></MemoryRouter>);
  const inputRate = screen.getByLabelText(/Input \/ 1M tokens/i) as HTMLInputElement;
  await user.clear(inputRate);
  await user.type(inputRate, '1.75');
  await user.click(screen.getByRole('button', { name: 'Publish standard price' }));
  await waitFor(() => expect(screen.getByTestId('text-editor-conflict-rebased')).toBeTruthy());
  expect(inputRate.value).toBe('1.75');
  expect(screen.getByTestId('text-editor-diff-summary').textContent).toContain('$1.25');
  await user.click(screen.getByRole('button', { name: 'Publish standard price' }));
  await waitFor(() => expect(saved).toHaveBeenCalledOnce());
  expect(JSON.parse(fetchMock.mock.calls[2][1].body).expected_version).toBe('2');
});
