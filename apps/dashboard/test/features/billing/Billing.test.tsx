vi.mock('../../../app/shell/platform-currency',()=>({usePlatformCurrency:()=>({currency:'CNY',error:'',reload:()=>{}})}));
import { describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router";
import AccountBilling from "../../../app/features/billing/AccountBilling";

it('renders account balance and top-up surfaces in Chinese', async () => {
  window.localStorage.setItem('niu-dashboard-locale', 'zh-CN');
  try {
    vi.stubGlobal('fetch', vi.fn(async url => Response.json({data: String(url).endsWith('/billing/balance') ? [{currency:'CNY',balance_nanos:'1000000000',available_nanos:'1000000000',reserved_nanos:'0',credit_limit_nanos:'0',warning_threshold_nanos:null,policy_revision:'0',low_balance:false}] : []})));
    const view = render(<AccountBilling token="test" organization="org" section="billing" />);
    expect(await screen.findByRole('region', {name: '账户余额'})).toBeTruthy();
    expect(screen.getByText('可用余额')).toBeTruthy();
    expect(await screen.findByText('暂无余额明细。')).toBeTruthy();
    view.rerender(<AccountBilling token="test" organization="org" section="payments" />);
    expect(await screen.findByRole('region', {name: '账户充值'})).toBeTruthy();
  } finally {
    window.localStorage.removeItem('niu-dashboard-locale');
  }
});

it('localizes account balance and transaction failures', async () => {
  window.localStorage.setItem('niu-dashboard-locale', 'zh-CN');
  try {
    vi.stubGlobal('fetch', vi.fn(async () => Response.json({}, {status: 503})));
    render(<AccountBilling token="test" organization="org" section="billing" />);
    expect(await screen.findByText('账户余额暂不可用')).toBeTruthy();
    expect(screen.getByText('无法加载账户余额，请重试。')).toBeTruthy();
    expect(await screen.findByText('交易记录暂不可用')).toBeTruthy();
    expect(screen.getByText('无法加载交易记录，请重试。')).toBeTruthy();
  } finally {
    window.localStorage.removeItem('niu-dashboard-locale');
  }
});

it('renders the low-balance warning inline view in Chinese with matched punctuation', async () => {
  window.localStorage.setItem('niu-dashboard-locale', 'zh-CN');
  try {
    vi.stubGlobal('fetch', vi.fn(async url => Response.json({data: String(url).endsWith('/billing/balance') ? [{currency:'CNY',balance_nanos:'1000000000',available_nanos:'1000000000',reserved_nanos:'0',credit_limit_nanos:'0',warning_threshold_nanos:null,policy_revision:'0',low_balance:false}] : []})));
    render(<AccountBilling token="test" organization="org" section="billing" canConfigure />);
    await screen.findByRole('region', {name: '账户余额'});
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', {name: /设置 CNY 余额提醒/}));
    expect(screen.queryByRole('dialog')).toBeNull();
    const view = await screen.findByRole('region', {name: '余额提醒'});
    expect(within(view).getByText('余额提醒')).toBeTruthy();
    expect(within(view).getByLabelText('启用')).toBeTruthy();
    expect(within(view).getByLabelText('提醒金额（CNY）')).toBeTruthy();
    expect(within(view).getByRole('button', {name: '保存'})).toBeTruthy();
  } finally {
    window.localStorage.removeItem('niu-dashboard-locale');
  }
});

it('separates balance reporting from payment actions in global Settings', async () => {
  vi.stubGlobal('fetch', vi.fn(async url => Response.json({data: String(url).endsWith('/billing/balance') ? [{currency:'USD',balance_nanos:'1000000000',available_nanos:'1000000000',reserved_nanos:'0',credit_limit_nanos:'0',warning_threshold_nanos:null,policy_revision:'0',low_balance:false}] : []})));
  const view = render(<AccountBilling token="test" organization="org" section="billing" />);
  await screen.findByText('No transactions yet.');
  expect(screen.getByRole('region', {name:'Account balance'})).toBeTruthy();
  expect(screen.queryByRole('region', {name:'Account top-ups'})).toBeNull();
  view.rerender(<AccountBilling token="test" organization="org" section="payments" />);
  expect(screen.getByRole('region', {name:'Account top-ups'})).toBeTruthy();
  expect(screen.queryByRole('region', {name:'Account balance'})).toBeNull();
  expect(screen.queryByRole('region', {name:'Recent balance transactions'})).toBeNull();
});

it('loads transaction history only when entering Billing, not Payments', async () => {
  const fetcher=vi.fn(async()=>Response.json({data:[]}));vi.stubGlobal('fetch',fetcher);
  const view=render(<AccountBilling token="test" organization="org" section="payments"/>);
  await screen.findByRole('region',{name:'Account top-ups'});
  expect(fetcher.mock.calls.filter(([url])=>String(url).includes('/billing/transactions'))).toHaveLength(0);
  view.rerender(<AccountBilling token="test" organization="org" section="billing"/>);
  await waitFor(()=>expect(fetcher.mock.calls.filter(([url])=>String(url).includes('/billing/transactions'))).toHaveLength(1));
  view.rerender(<AccountBilling token="test" organization="org" section="payments"/>);
  await screen.findByRole('region',{name:'Account top-ups'});
  expect(fetcher.mock.calls.filter(([url])=>String(url).includes('/billing/transactions'))).toHaveLength(1);
});

it('shows a recoverable Payments error when shared account data cannot load', async () => {
  let failed = true;
  const fetcher = vi.fn(async url => String(url).endsWith('/billing/balance') && failed ? Response.json({error:{message:'Unavailable'}},{status:503}) : Response.json({data:[]}));
  vi.stubGlobal('fetch', fetcher);
  render(<AccountBilling token="test" organization="org" section="payments" />);
  expect(screen.getByText('Loading payment options…')).toBeTruthy();
  expect(await screen.findByText('Payment options unavailable')).toBeTruthy();
  expect(screen.queryByRole('region', {name:'Account balance'})).toBeNull();
  failed = false;
  await userEvent.click(screen.getByRole('button',{name:'Retry payment options'}));
  await screen.findByRole('region', {name:'Account top-ups'});
  expect(screen.queryByText('Payment options unavailable')).toBeNull();
  expect(fetcher.mock.calls.filter(([url]) => String(url).endsWith('/billing/balance'))).toHaveLength(2);
});
import BillingRoute from "../../../app/features/billing/page";
import type { DashboardContext } from "../../../app/shell/dashboard-context";
const fixture = vi.hoisted(() => ({ context: {} as DashboardContext }));
vi.mock("../../../app/shell/dashboard-context", () => ({
  useDashboardContext: () => fixture.context,
}));
const data = {
  balances: [
    {
      currency: "USD",
      charged_nanos: "6500011000",
      unbilled_nanos: "11000",
      due_nanos: "6500000000",
      paid_nanos: "0",
    },
  ],
  unresolved: "2",
  unpriced: "3",
  tariffs: [],
  invoices: [
    {
      id: "invoice-1",
      from_ms: 1700000000000,
      to_ms: 1700086400000,
      currency: "USD",
      amount_nanos: "6500000000",
      status: "issued",
      payment_reference: null,
    },
  ],
};
function setup(kind = "operator", initialEntry = "/billing") {
  // Older cases describe overview fixtures; supply their equivalent history page
  // for the new independent list endpoint without altering invoice detail reads.
  const originalFetch = globalThis.fetch;
  vi.stubGlobal('fetch', async (...args: Parameters<typeof fetch>) => {
    const response = await originalFetch(...args);
    if (String(args[0]).includes('/invoices?limit=50') && response.ok) {
      const payload = await response.clone().json();
      if (payload.data && !Array.isArray(payload.data) && Array.isArray(payload.data.invoices)) return Response.json({ data: payload.data.invoices, next_cursor: null });
    }
    return response;
  });
  fixture.context = {
    token: "test",
    workspace: { id: "project", organization_id: "org" },
    session: { kind },
    models: [{ id: "qwen/text" }],
  } as unknown as DashboardContext;
  return render(<MemoryRouter initialEntries={[initialEntry]}><BillingRoute /></MemoryRouter>);
}
describe("customer billing", () => {
  it('identifies the workspace organization and never links to another organization billing context', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => Response.json({data})));
    fixture.context = {
      token:'test', workspace:{id:'workspace',organization_id:'org-a',organization_name:'Alpha'},
      organization:{id:'org-b',name:'Beta'}, session:{kind:'operator',operator:{role:'owner',organization_id:'org-a',project_id:null}}, models:[],
    } as unknown as DashboardContext;
    const view = render(<MemoryRouter><BillingRoute /></MemoryRouter>);
    expect(screen.queryByText(/Shared workspace balance/)).toBeNull();
    expect(screen.getByText(/Organization billing is unavailable/)).toBeTruthy();
    expect(screen.queryByRole('link',{name:'Add credits'})).toBeNull();
    fixture.context = {...fixture.context, organization:{id:'org-a',name:'Alpha'}};
    view.rerender(<MemoryRouter><BillingRoute /></MemoryRouter>);
    expect(screen.getByRole('link',{name:'Add credits'})).toBeTruthy();
    fixture.context = {...fixture.context, session:{kind:'operator',operator:{role:'viewer',organization_id:'org-a',project_id:null}}} as unknown as DashboardContext;
    view.rerender(<MemoryRouter><BillingRoute /></MemoryRouter>);
    expect(screen.queryByRole('link',{name:'Add credits'})).toBeNull();
    expect(screen.getByText('Contact your organization owner to add credits.')).toBeTruthy();
  });
  it('displays Unlimited credit badge and shared balance cleanly on self-use / postpaid accounts', async () => {
    vi.stubGlobal('fetch', vi.fn(async (url) => {
      if (String(url).includes('/billing/balance')) {
        return Response.json({
          data: [{
            currency: 'USD',
            balance_nanos: '-12500000000',
            available_nanos: '-12500000000',
            reserved_nanos: '0',
            credit_limit_nanos: '0',
            unlimited_credit: true,
            policy_revision: '1',
            warning_threshold_nanos: null,
            low_balance: false,
            posted_credit_exhausted: false,
          }],
        });
      }
      return Response.json({ data });
    }));
    fixture.context = {
      token:'test', workspace:{id:'workspace',organization_id:'org-a',organization_name:'Alpha'}, organization:{id:'org-a',name:'Alpha'},
      session:{kind:'operator',operating_mode:'resale',operator:{role:'owner',organization_id:'org-a',project_id:null}}, models:[],
    } as unknown as DashboardContext;
    render(<MemoryRouter><BillingRoute /></MemoryRouter>);
    expect(await screen.findByText('Unlimited credit')).toBeTruthy();
    expect(await screen.findByText(/12\.5/)).toBeTruthy();
    expect(screen.getByRole('link',{name:'Add credits'})).toBeTruthy();
  });
  it("opens a directly linked billing tab", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => Response.json({ data })));
    setup("operator", "/billing?tab=rates");
    expect(await screen.findByRole("tabpanel", { name: "Rates" })).toBeTruthy();
    expect(screen.queryByRole("region", { name: "Workspace spending" })).toBeNull();
  });
  it("shows independent exact balances and excludes unpriced usage without exposing financial writes", async () => {
    const fetch = vi.fn(async (url) => new Response(JSON.stringify({ data: (/\/billing\/(balance|transactions)$|\/spending-limit$/).test(String(url)) ? [] : data })));
    vi.stubGlobal("fetch", fetch);
    setup();
    await screen.findByText("$6.500011");
    expect(screen.getByText(/requests without a customer rate/)).toBeTruthy();
    expect(screen.queryByText(/priced requests await/)).toBeNull();
    expect(screen.queryByRole("button", { name: "Issue invoice" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Record payment" })).toBeNull();
    expect(fetch.mock.calls.map(([url]) => String(url))).toEqual([
      "/api/v1/workspaces/project/billing",
    ]);
  });
  it("loads only the selected workspace invoice details", async () => {
    const fetch = vi.fn(
      async (url: unknown) =>
        new Response(
          JSON.stringify({
            data: String(url).endsWith("/invoice-1") ? [{
              model_alias: "qwen/text", revision: "11111111-1111-4111-8111-111111111111",
              currency: "USD", requests: "1", prompt_tokens: "7", completion_tokens: "1",
              prompt_rate: "300000000", completion_rate: "2500000000", amount_nanos: "4600",
            }] : data,
          }),
        ),
    );
    vi.stubGlobal("fetch", fetch);
    setup("operator", "/billing?tab=statements");
    await userEvent
      .setup()
      .click(await screen.findByRole("button", { name: "View details" }));
    await waitFor(() =>
      expect(
        fetch.mock.calls.some(
          ([url]) =>
            url ===
            "/api/v1/workspaces/project/billing/invoices/invoice-1",
        ),
      ).toBe(true),
    );
    expect(await screen.findByText(/^Billing period:/)).toBeTruthy();
    expect(screen.queryByText("invoice-1")).toBeNull();
    expect(screen.queryByText("invoice-")).toBeNull();
    expect(await screen.findByText("qwen/text")).toBeTruthy();
    expect(screen.queryByText("11111111-1111-4111-8111-111111111111")).toBeNull();
    expect(screen.getByText("$0.0000046")).toBeTruthy();
  });
  it('retries failed statement details without losing the selected billing period', async () => {
    let failed = true;
    let detailReads = 0;
    vi.stubGlobal('fetch',vi.fn(async (input) => {
      if (String(input).endsWith('/invoice-1')) {
        detailReads++;
        return failed ? Response.json({error:{message:'Service unavailable'}},{status:503}) : Response.json({data:[]});
      }
      return Response.json({data});
    }));
    const user = userEvent.setup(); setup('operator','/billing?tab=statements');
    await user.click(await screen.findByRole('button',{name:'View details'}));
    await screen.findByRole('button',{name:'Retry details'});
    const dialog = screen.getByRole('dialog');
    failed = false;
    await user.click(screen.getByRole('button',{name:'Retry details'}));
    await waitFor(()=>expect(screen.queryByText('Loading line items…')).toBeNull());
    expect(screen.getByRole('dialog')).toBe(dialog);
    expect(screen.getByText(/^Billing period:/)).toBeTruthy();
    expect(screen.queryByRole('button',{name:'Retry details'})).toBeNull();
    expect(screen.getByText('No line items available.')).toBeTruthy();
    expect(detailReads).toBe(2);
  });
  it("keeps platform financial controls out of workspace billing even for administrators", async () => {
    vi.stubGlobal("fetch", vi.fn(async (url) => new Response(JSON.stringify({ data: (/\/billing\/(balance|transactions)$/).test(String(url)) ? [] : data }))));
    setup("installation");
    await screen.findByText("$6.500011");
    for (const name of ["Set selling rates", "Issue invoice", "Record payment"]) {
      expect(screen.queryByRole("button", { name })).toBeNull();
    }
    expect(screen.queryByText(/provider payout rates/)).toBeNull();
  });
});

describe('prepaid balance', () => {
  it('waits for transaction history before showing an empty state', async () => {
    let completeTransactions!: (response: Response) => void;
    const pendingTransactions = new Promise<Response>(resolve => { completeTransactions = resolve; });
    vi.stubGlobal('fetch', vi.fn(async (url) => {
      if (String(url).endsWith('/billing/transactions')) return pendingTransactions;
      return new Response(JSON.stringify({data: String(url).endsWith('/billing/balance') ? [{currency:'USD',balance_nanos:'1000000000',available_nanos:'1000000000',reserved_nanos:'0',credit_limit_nanos:'0',warning_threshold_nanos:null,policy_revision:'0',low_balance:false}] : []}));
    }));
    render(<AccountBilling token="test" organization="org" />);
    expect(await screen.findByText('Loading transactions…')).toBeTruthy();
    expect(screen.queryByText('No transactions yet.')).toBeNull();
    completeTransactions(new Response(JSON.stringify({data:[]})));
    expect(await screen.findByText('No transactions yet.')).toBeTruthy();
    expect(screen.queryByText('Loading transactions…')).toBeNull();
  });

  it('retries malformed balances and history instead of rendering false empty states', async () => {
    let failed=true;
    vi.stubGlobal('fetch',vi.fn(async url=> {
      const path=String(url);
      if (path.endsWith('/balance')) return Response.json({data:failed
        ? [{currency:'USD',available_nanos:'invalid'}]
        : [{currency:'USD',balance_nanos:'1000000000',available_nanos:'1000000000',reserved_nanos:'0',credit_limit_nanos:'0',warning_threshold_nanos:null,policy_revision:'0',low_balance:false}]});
      if (path.endsWith('/transactions')) return Response.json(failed ? {} : {data:[]});
      return Response.json({data:[]});
    }));
    render(<AccountBilling token="test" organization="org"/>);
    await screen.findByRole('button',{name:'Retry account balance'});
    await screen.findByRole('button',{name:'Retry transactions'});
    expect(screen.queryByText('No transactions yet.')).toBeNull();
    expect(screen.queryByText('No prepaid account configured.')).toBeNull();
    failed=false;
    await userEvent.click(screen.getByRole('button',{name:'Retry account balance'}));
    await screen.findAllByText('$1.00');
    await screen.findByText('No transactions yet.');
    expect(screen.queryByRole('button',{name:'Retry transactions'})).toBeNull();
  });

  it('refreshes available funds after an external balance change', async () => {
    let reads = 0;
    vi.stubGlobal('fetch', vi.fn(async (url) => new Response(JSON.stringify({data: String(url).endsWith('/billing/balance') ? [{currency:'USD', balance_nanos:'1000000000', available_nanos:++reads === 1 ? '1000000000' : '2000000000', reserved_nanos:'0', credit_limit_nanos:'0', warning_threshold_nanos:null, policy_revision:'0', low_balance:false}] : []}))));
    render(<AccountBilling token="test" organization="org" />);
    await screen.findAllByText('$1.00');
    await userEvent.click(screen.getByRole('button', {name:'Refresh account balance'}));
    expect(await screen.findByText('$2.00')).toBeTruthy();
    expect(reads).toBe(2);
  });
  function companySetup(balance: Record<string, unknown>, transactions: Record<string, unknown>[] = []) {
    fixture.context = {
      token: 'test', workspace: {id: 'project', organization_id: 'org'},
      session: {kind: 'operator', operator: {role: 'owner', organization_id: 'org', project_id: null}},
      models: [],
    } as unknown as DashboardContext;
    vi.stubGlobal('fetch', vi.fn(async (url) => new Response(JSON.stringify({data: String(url).endsWith('/billing/balance') ? [{warning_threshold_nanos:null,policy_revision:'0',...balance}] : String(url).endsWith('/billing/transactions') ? transactions : data}))));
    return render(<AccountBilling token="test" organization="org" />);
  }
  it('shows available funds with credit and holds, then warns on low balance', async () => {
    companySetup({currency:'CNY',balance_nanos:'-1000000000',credit_limit_nanos:'3000000000',reserved_nanos:'500000000',available_nanos:'1500000000',low_balance:true});
    expect(await screen.findByText('¥1.5')).toBeTruthy();
    expect(screen.getByText('-¥1.00')).toBeTruthy();
    expect(screen.getByText('Approved credit')).toBeTruthy();
    expect(screen.getByText('Reserved for requests')).toBeTruthy();
    expect(screen.getByText('Low balance')).toBeTruthy();
    expect(screen.queryByText('Insufficient funds')).toBeNull();
    expect(screen.queryByRole('button',{name:/Record|Issue|Publish/})).toBeNull();
  });
  it('renders signed ledger changes without exposing internal references', async () => {
    const id = 'aabbaa00-1111-4111-8111-123456789abc';
    companySetup({currency:'CNY',balance_nanos:'900000000',credit_limit_nanos:'0',reserved_nanos:'0',available_nanos:'900000000',low_balance:false},[
      {id,kind:'funding',currency:'CNY',amount_nanos:'1000000000',created_at:'2026-10-04T10:00:00Z'},
      {id:id.replace('aabbaa00','aabbaa01'),kind:'funding_reversal',currency:'CNY',amount_nanos:'-100000000',created_at:'2026-10-04T10:01:00Z'},
    ]);
    expect(await screen.findByText('Top-up')).toBeTruthy();
    expect(screen.getByText('Payment reversal')).toBeTruthy();
    expect(screen.getByText('-¥0.1')).toBeTruthy();
    expect(screen.queryByText(id)).toBeNull();
  });
  it('shows exhausted funds without claiming to collect a payment', async () => {
    companySetup({currency:'CNY',balance_nanos:'0',credit_limit_nanos:'0',reserved_nanos:'0',available_nanos:'0',low_balance:true});
    expect(await screen.findByText('Insufficient funds')).toBeTruthy();
    expect(screen.queryByText('Low balance')).toBeNull();
    expect(screen.queryByRole('button',{name:/Pay|Top up|Add funds/})).toBeNull();
  });
});

describe('company history pagination', () => {
 it('retries the latest history after a refresh fails despite an existing older cursor', async () => {
  const first={id:'first',kind:'funding',currency:'USD',amount_nanos:'1000000000',created_at:'2026-10-04T10:00:00Z'};
  let latestReads=0;
  let olderReads=0;
  vi.stubGlobal('fetch',vi.fn(async url => {
   const path=String(url);
   if (path.includes('?before=')) {olderReads++;return Response.json({data:[],next_cursor:null});}
   if (path.endsWith('/transactions')) {
    latestReads++;
    if (latestReads===2) return new Response('{}',{status:503});
    return Response.json({data:[first],next_cursor:'older-cursor'});
   }
   return Response.json({data:[]});
  }));
  render(<AccountBilling token="test" organization="org" />);
  const user=userEvent.setup();
  await screen.findByText('Top-up');
  await user.click(screen.getByRole('button',{name:'Refresh account balance'}));
  await screen.findByRole('button',{name:'Retry transactions'});
  expect(screen.getByText('Top-up')).toBeTruthy();
  expect((screen.getByRole('button',{name:'Load more'}) as HTMLButtonElement).disabled).toBe(true);
  await user.click(screen.getByRole('button',{name:'Retry transactions'}));
  await waitFor(()=>expect(screen.queryByRole('button',{name:'Retry transactions'})).toBeNull());
  expect(latestReads).toBe(3);
  expect(olderReads).toBe(0);
  expect(screen.getByText('Top-up')).toBeTruthy();
 });

 it('keeps current entries on failure and retries the same page without duplicates', async () => {
  const cursor='aabbaa00-1111-4111-8111-123456789abc';
  const first={id:cursor,kind:'funding',currency:'CNY',amount_nanos:'1000000000',created_at:'2026-10-04T10:00:00Z'};
  let olderReads=0;
  vi.stubGlobal('fetch',vi.fn(async url => {
   const path=String(url);
   if (path.includes('?before=')) {
    olderReads++;
    return olderReads===1 ? new Response('{}',{status:503}) : Response.json({data:[first,{...first,id:cursor.replace('aabbaa00','aabbaa01'),kind:'refund',amount_nanos:'100000000'}],next_cursor:null});
   }
   return Response.json({data:path.endsWith('/balance')?[]:[first],next_cursor:cursor});
  }));
  render(<AccountBilling token="test" organization="org" />);
  const user=userEvent.setup();
  await user.click(await screen.findByRole('button',{name:'Load more'}));
  await screen.findByRole('button',{name:'Retry transactions'});
  expect(screen.getByText('Top-up')).toBeTruthy();
  await user.click(screen.getByRole('button',{name:'Retry transactions'}));
  await screen.findByText('Refund');
  expect(screen.getAllByText('Top-up').length).toBe(1);
  expect(olderReads).toBe(2);
  expect(screen.queryByRole('button',{name:'Load more'})).toBeNull();
  expect(screen.queryByText(cursor)).toBeNull();
 });
});


describe('company warning preferences', () => {
 const account={currency:'CNY',balance_nanos:'1000000000',credit_limit_nanos:'5000000000',reserved_nanos:'0',available_nanos:'6000000000',low_balance:false,warning_threshold_nanos:null,policy_revision:'7'};
 it('returns focus to the warning action after cancelling without writing', async () => {
  const writes:unknown[]=[];
  vi.stubGlobal('fetch',vi.fn(async (url,init)=>{
   if(init?.method==='PUT')writes.push(init.body);
   return Response.json({data:String(url).endsWith('/balance')?[account]:[]});
  }));
  const user=userEvent.setup();
  render(<AccountBilling token="member" organization="company" canConfigure section="billing"/>);
  const opener=await screen.findByRole('button',{name:'Configure CNY low balance warning'});
  await user.click(opener);
  await user.click(screen.getByRole('button',{name:'Cancel'}));
  await waitFor(()=>expect(document.activeElement).toBe(opener));
  expect(writes).toEqual([]);
 });
 it('submits an exact threshold with Enter and supports disabling it', async () => {
  const writes:unknown[]=[];
  vi.stubGlobal('fetch',vi.fn(async (url,init) => {
   if (init?.method==='PUT') {writes.push(JSON.parse(init.body));return Response.json({data:{revision:'8'}});}
   return Response.json({data:String(url).endsWith('/balance')?[{...account,warning_threshold_nanos:writes.length ? (writes[writes.length-1] as {warning_threshold_nanos:string|null}).warning_threshold_nanos : null}]:[]});
  }));
  render(<AccountBilling token="test" organization="org" canConfigure/>);
  const user=userEvent.setup();
  await user.click(await screen.findByRole('button',{name:'Configure CNY low balance warning'}));
  await user.click(screen.getByRole('checkbox',{name:'Enable warning'}));
  await user.type(screen.getByLabelText('Threshold (CNY)'),'9007199.254740993{Enter}');
  await waitFor(()=>expect(writes).toEqual([{warning_threshold_nanos:'9007199254740993',expected_revision:'7'}]));
  await waitFor(()=>expect(screen.queryByRole('dialog')).toBeNull());
  await user.click(screen.getByRole('button',{name:'Configure CNY low balance warning'}));
  expect((screen.getByRole('button',{name:'Save'}) as HTMLButtonElement).disabled).toBe(true);
  await user.click(screen.getByRole('checkbox',{name:'Enable warning'}));
  await user.click(screen.getByRole('button',{name:'Save'}));
  await waitFor(()=>expect(writes[1]).toEqual({warning_threshold_nanos:null,expected_revision:'7'}));
 });
 it('retains edits on a policy conflict and reloads before allowing a retry', async () => {
  let reads=0;
  vi.stubGlobal('fetch',vi.fn(async (url,init)=>{
   if (init?.method==='PUT') return Response.json({error:{message:'Conflict'}},{status:409});
   return Response.json({data:String(url).endsWith('/balance')?[{...account,policy_revision:String(7+reads++),warning_threshold_nanos:'2000000000'}]:[]});
  }));
  render(<AccountBilling token="test" organization="org" canConfigure/>);
  const user=userEvent.setup();
  await user.click(await screen.findByRole('button',{name:'Configure CNY low balance warning'}));
  await user.clear(screen.getByLabelText('Threshold (CNY)'));await user.type(screen.getByLabelText('Threshold (CNY)'),'3');
  await user.click(screen.getByRole('button',{name:'Save'}));
  await screen.findByText(/account policy changed/);
  expect((screen.getByLabelText('Threshold (CNY)') as HTMLInputElement).value).toBe('3');
  expect((screen.getByRole('button',{name:'Save'}) as HTMLButtonElement).disabled).toBe(true);
  await user.click(screen.getByRole('button',{name:'Reload current settings'}));
  await waitFor(()=>expect((screen.getByLabelText('Threshold (CNY)') as HTMLInputElement).value).toBe('2.00'));
  expect((screen.getByRole('button',{name:'Save'}) as HTMLButtonElement).disabled).toBe(true);
  await user.clear(screen.getByLabelText('Threshold (CNY)'));await user.type(screen.getByLabelText('Threshold (CNY)'),'3');
  expect((screen.getByRole('button',{name:'Save'}) as HTMLButtonElement).disabled).toBe(false);
 });
 it('rejects malformed thresholds and accepts an exact zero', async () => {
  const writes:unknown[]=[];
  vi.stubGlobal('fetch',vi.fn(async (url,init)=>{
   if (init?.method==='PUT') {writes.push(JSON.parse(init.body));return Response.json({data:{revision:'8'}});}
   return Response.json({data:String(url).endsWith('/balance')?[account]:[]});
  }));
  render(<AccountBilling token="test" organization="org" canConfigure/>);
  const user=userEvent.setup();
  await user.click(await screen.findByRole('button',{name:'Configure CNY low balance warning'}));
  await user.click(screen.getByRole('checkbox',{name:'Enable warning'}));
  await user.type(screen.getByLabelText('Threshold (CNY)'),'-1');
  await user.click(screen.getByRole('button',{name:'Save'}));
  await screen.findByText('Enter a threshold of zero or greater.');
  expect(writes).toEqual([]);
  await user.clear(screen.getByLabelText('Threshold (CNY)'));await user.type(screen.getByLabelText('Threshold (CNY)'),'0.000000000');
  await user.click(screen.getByRole('button',{name:'Save'}));
  await waitFor(()=>expect(writes).toEqual([{warning_threshold_nanos:'0',expected_revision:'7'}]));
 });
 it('does not expose warning writes to read-only sessions', async () => {
  vi.stubGlobal('fetch',vi.fn(async url=>Response.json({data:String(url).endsWith('/balance')?[account]:[]})));
  render(<AccountBilling token="test" organization="org"/>);
  await screen.findByText('Low balance warning');
  expect(screen.queryByRole('button',{name:/Configure/})).toBeNull();
 });
});


describe('customer cached-input billing evidence', () => {
  it.each([
    ['123456789', '$0.123456789'],
    ['0', '$0.00'],
    [null, 'Not configured'],
  ])('uses only the published cached customer rate (%s)', async (cachedRate, expected) => {
    vi.stubGlobal('fetch', vi.fn(async () => Response.json({ data: { ...data, tariffs: [{model_alias:'qwen/text',revision:'private-revision',currency:'USD',prompt_rate:'1000000000',completion_rate:'2000000000',cached_prompt_rate:cachedRate,supplier_cost:'999999999'}] } })));
    setup('operator', '/billing?tab=rates');
    expect(await screen.findByRole('columnheader', {name:'Cache read'})).toBeTruthy();
    expect(await screen.findByText(expected)).toBeTruthy();
    expect(screen.queryByText('private-revision')).toBeNull();
    expect(screen.queryByText('999999999')).toBeNull();
  });
  it.each([['0', 'Cached input: 0'], ['5', 'Cached input: 5'], [null, 'Cached input: Unknown']])('retains cached quantity evidence (%s) in the pinned statement line', async (quantity, expected) => {
    vi.stubGlobal('fetch', vi.fn(async url => Response.json({ data: String(url).endsWith('/invoice-1') ? [{model_alias:'qwen/text',revision:'private-revision',currency:'USD',requests:'1',prompt_tokens:'7',completion_tokens:'1',cached_prompt_tokens:quantity,prompt_rate:'300000000',cached_prompt_rate:'100000000',completion_rate:'2500000000',amount_nanos:'4600'}] : data })));
    setup('operator', '/billing?tab=statements');
    await userEvent.setup().click(await screen.findByRole('button',{name:'View details'}));
    expect(await screen.findByText(expected)).toBeTruthy();
    expect(screen.getByText('Cache read: $0.1 per 1M')).toBeTruthy();
    expect(screen.queryByText('private-revision')).toBeNull();
  });
});


const textReceipt = {model_alias:'qwen/text',revision:'private-text-revision',currency:'USD',requests:'1',prompt_tokens:'7',completion_tokens:'1',prompt_rate:'300000000',completion_rate:'2500000000',amount_nanos:'4600'};
const mediaReceipt = {model_alias:'example/video',currency:'USD',amount_nanos:'123456789',tariff_revision:'private-media-revision',meter:'seconds',measured_quantity:{numerator:'1',denominator:'2'},billable_quantity:{numerator:'1',denominator:'1'},discount_revisions:['private-discount-revision'],bound_exceeded:false};

describe('customer media statement pagination', () => {
  it('renders a media-only statement without a false empty state or private identifiers', async () => {
    vi.stubGlobal('fetch', vi.fn(async url => Response.json({data:String(url).endsWith('/invoice-1') ? [] : data, ...(String(url).endsWith('/invoice-1') ? {media_lines:[mediaReceipt],media_next_cursor:null} : {})})));
    setup('operator', '/billing?tab=statements');
    await userEvent.setup().click(await screen.findByRole('button',{name:'View details'}));
    const media = await screen.findByRole('region',{name:'Media charges'});
    expect(within(media).getByText('$0.123456789')).toBeTruthy();
    expect(within(media).getByText('1/2 seconds')).toBeTruthy();
    expect(within(media).getByText('1 second')).toBeTruthy();
    expect(screen.queryByText('No line items available.')).toBeNull();
    expect(screen.queryByRole('table',{name:'Text charges'})).toBeNull();
    for (const id of ['private-media-revision','private-discount-revision']) expect(screen.queryByText(id)).toBeNull();
    expect(screen.queryByRole('button',{name:'Show more media charges'})).toBeNull();
  });
  it('appends media pages without repeating text groups or dropping identical separate charges', async () => {
    const fetcher=vi.fn(async url=>Response.json(String(url).includes('/invoices/') ? {data:[textReceipt],media_lines:[mediaReceipt],media_next_cursor:String(url).includes('media_after=') ? null:'private-cursor'} : {data}));
    vi.stubGlobal('fetch',fetcher);
    setup('operator','/billing?tab=statements');
    const user=userEvent.setup();
    await user.click(await screen.findByRole('button',{name:'View details'}));
    await user.click(await screen.findByRole('button',{name:'Show more media charges'}));
    await waitFor(()=>expect(within(screen.getByRole('region',{name:'Media charges'})).getAllByText('example/video')).toHaveLength(2));
    expect(within(screen.getByRole('table',{name:'Text charges'})).getAllByText('qwen/text')).toHaveLength(1);
    expect(fetcher.mock.calls.map(([url])=>String(url))).toContain('/api/v1/workspaces/project/billing/invoices/invoice-1?media_after=private-cursor');
    expect(screen.queryByText('private-cursor')).toBeNull();
    expect(screen.queryByRole('button',{name:'Show more media charges'})).toBeNull();
  });
  it('retains loaded charges and retries a failed page using the same cursor', async () => {
    let fail=true;
    vi.stubGlobal('fetch',vi.fn(async url=>String(url).includes('media_after=') && fail ? Response.json({error:{message:'Page temporarily unavailable'}},{status:503}) : Response.json(String(url).includes('/invoices/') ? {data:[],media_lines:[mediaReceipt],media_next_cursor:String(url).includes('media_after=') ? null:'private-cursor'}:{data})));
    setup('operator','/billing?tab=statements');
    const user=userEvent.setup();
    await user.click(await screen.findByRole('button',{name:'View details'}));
    await user.click(await screen.findByRole('button',{name:'Show more media charges'}));
    await screen.findByText('Page temporarily unavailable');
    expect(screen.getAllByText('example/video')).toHaveLength(1);
    fail=false;
    await user.click(screen.getByRole('button',{name:'Retry media charges'}));
    await waitFor(()=>expect(screen.getAllByText('example/video')).toHaveLength(2));
    expect(screen.queryByText('Page temporarily unavailable')).toBeNull();
  });
  it('aborts an old media page and ignores its completion after choosing another statement', async () => {
    let finish!: (response: Response)=>void;
    let pendingSignal: AbortSignal | undefined;
    vi.stubGlobal('fetch',vi.fn(async (url, init:RequestInit|undefined)=>{
      if(String(url).includes('media_after=')) {pendingSignal=init?.signal as AbortSignal; return new Promise<Response>(resolve=>{finish=resolve;});}
      return Response.json(String(url).endsWith('/invoice-1') ? {data:[],media_lines:[mediaReceipt],media_next_cursor:'private-cursor'} : String(url).endsWith('/invoice-2') ? {data:[],media_lines:[{...mediaReceipt,model_alias:'example/second-video'}],media_next_cursor:null} : {data:{...data,invoices:[...data.invoices,{...data.invoices[0],id:'invoice-2'}]}});
    }));
    setup('operator','/billing?tab=statements');
    const user=userEvent.setup();
    await waitFor(()=>expect(screen.getAllByRole('button',{name:'View details'})).toHaveLength(2));
    await user.click(screen.getAllByRole('button',{name:'View details'})[0]);
    await user.click(await screen.findByRole('button',{name:'Show more media charges'}));
    await screen.findByRole('button',{name:'Loading more…'});
    await user.click(screen.getByRole('button',{name:'Close',exact:true}));
    await user.click(screen.getAllByRole('button',{name:'View details'})[1]);
    await screen.findByText('example/second-video');
    expect(pendingSignal?.aborted).toBe(true);
    await act(async()=>finish(Response.json({data:[],media_lines:[{...mediaReceipt,model_alias:'example/stale-video'}],media_next_cursor:null})));
    expect(screen.queryByText('example/stale-video')).toBeNull();
    expect(screen.queryByRole('button',{name:'Loading more…'})).toBeNull();
  });
});

 it('preserves exact per-request prices and distinguishes absent fees from zero', async () => {
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({data:{...data,tariffs:[
    {model_alias:'exact/model',revision:'current',currency:'USD',prompt_rate:'1000000000',completion_rate:'2000000000',request_fee_nanos:'9007199254740993',minimum_charge_nanos:'0'},
    {model_alias:'legacy/model',revision:'legacy',currency:'USD',prompt_rate:'0',completion_rate:'0'},
  ]}})));
  setup('operator','/billing?tab=rates');
  const row = await screen.findByRole('row',{name:/exact\/model/});
  expect(within(row).getByText('$9007199.254740993')).toBeTruthy();
  expect(within(row).getByText('$0.00')).toBeTruthy();
  expect(within(screen.getByRole('row',{name:/legacy\/model/})).getAllByText('Unknown')).toHaveLength(5);
 });

it('pages complete statement history, preserves rows on failure and refreshes latest', async () => {
  let olderReads = 0;
  let latestReads = 0;
  const fetcher = vi.fn(async input => {
    const path = String(input);
    if (path.endsWith('/invoices?limit=50')) { latestReads++; return Response.json({ data: data.invoices, next_cursor: 'older-cursor' }); }
    if (path.endsWith('/invoices?limit=50&before=older-cursor')) {
      olderReads++;
      return olderReads === 1 ? new Response('{}', { status: 503 }) : Response.json({ data: [{ ...data.invoices[0], id: 'older-invoice', amount_nanos: '1000000000', status: 'paid' }], next_cursor: null });
    }
    return Response.json({ data });
  });
  vi.stubGlobal('fetch', fetcher); setup('operator', '/billing?tab=statements');
  const user = userEvent.setup();
  await user.click(await screen.findByRole('button', { name: 'Older statements' }));
  await screen.findByText('Could not load older statements.');
  expect(screen.getByText('$6.5')).toBeTruthy();
  await user.click(screen.getByRole('button', { name: 'Retry older statements' }));
  await screen.findByRole('cell', { name: 'Settled', exact: true });
  expect(screen.getAllByRole('button', { name: 'View details' })).toHaveLength(2);
  expect(screen.queryByRole('button', { name: 'Older statements' })).toBeNull();
  await user.click(screen.getByRole('button', { name: 'Refresh billing' }));
  await screen.findByRole('button', { name: 'Older statements' });
  expect(screen.getAllByRole('button', { name: 'View details' })).toHaveLength(1);
  expect(latestReads).toBe(2); expect(olderReads).toBe(2);
  expect(document.body.textContent).not.toContain('older-cursor');
});
it('does not substitute overview previews when complete history fails', async () => {
  let failed = true;
  vi.stubGlobal('fetch', vi.fn(async input => String(input).includes('/invoices?limit=50')
    ? failed ? new Response('{}', { status: 503 }) : Response.json({ data: [], next_cursor: null })
    : Response.json({ data })));
  setup('operator', '/billing?tab=statements');
  await screen.findByText('Could not load statements.');
  expect(screen.queryByText('No statements yet')).toBeNull();
  expect(screen.queryByRole('button', { name: 'View details' })).toBeNull();
  failed = false;
  await userEvent.click(screen.getByRole('button', { name: 'Retry statements' }));
  await screen.findByText('No statements yet');
});

it('ignores a late older page after switching workspace', async () => {
  let finish!: (value: Response) => void;
  vi.stubGlobal('fetch', vi.fn(async input => {
    const path = String(input);
    if (path.includes('before=')) return new Promise<Response>(resolve => { finish = resolve; });
    if (path.includes('/invoices?')) return Response.json({ data: path.includes('/project/') ? data.invoices : [], next_cursor: path.includes('/project/') ? 'older' : null });
    return Response.json({ data });
  }));
  const view = setup('operator', '/billing?tab=statements');
  await userEvent.click(await screen.findByRole('button', { name: 'Older statements' }));
  fixture.context = { ...fixture.context, workspace: { ...fixture.context.workspace!, id: 'other-workspace' } };
  view.rerender(<MemoryRouter initialEntries={['/billing?tab=statements']}><BillingRoute/></MemoryRouter>);
  await screen.findByText('No statements yet');
  await act(async () => finish(Response.json({ data: [{ ...data.invoices[0], amount_nanos: '99000000000' }], next_cursor: null })));
  expect(screen.queryByText('$99.00')).toBeNull();
  expect(screen.queryByRole('button', { name: 'View details' })).toBeNull();
});

it('localizes funding, recovery and warning drafts reactively without changing saved amounts', async () => {
  const { saveLocale } = await import('@/shell/locale');
  const { act } = await import('@testing-library/react');
  saveLocale('zh-CN');
  let failed = true;
  vi.stubGlobal('fetch', vi.fn(async (url) => {
    const path = String(url);
    if (path.endsWith('/billing/balance')) return failed
      ? Response.json({error: {message: 'Unavailable'}}, {status: 503})
      : Response.json({data: [{currency: 'CNY', balance_nanos: '1000000000', available_nanos: '1000000000', reserved_nanos: '0', credit_limit_nanos: '0', warning_threshold_nanos: null, policy_revision: '1', low_balance: false}]});
    return Response.json({data: [], next_cursor: null});
  }));
  render(<AccountBilling token="localization-fixture" organization="org" section="billing" canConfigure />);
  expect(await screen.findByText('账户余额暂不可用')).toBeTruthy();
  expect(screen.queryByText('Unavailable')).toBeNull();
  failed = false;
  await userEvent.click(screen.getByRole('button', {name: '重试加载余额'}));
  expect(await screen.findByRole('heading', {name: '余额'})).toBeTruthy();
  expect(screen.getAllByText('¥1.00').length).toBeGreaterThanOrEqual(1);
  await userEvent.click(screen.getByRole('button', {name: '设置 CNY 余额提醒'}));
  await userEvent.click(screen.getByRole('checkbox', {name: '启用'}));
  const threshold = screen.getByLabelText(/提醒金额/);
  await userEvent.type(threshold, '2');
  act(() => saveLocale('en'));
  expect(screen.getByRole('heading', {name: 'Low balance warning'})).toBeTruthy();
  expect((screen.getByLabelText(/Threshold/) as HTMLInputElement).value).toBe('2');
  await userEvent.click(screen.getByRole('button', {name: 'Cancel'}));
  expect(screen.getAllByText('¥1.00').length).toBeGreaterThanOrEqual(1);
});

it('separates pending settlement and missing rates headlines with direct action links on workspace Billing', async () => {
  const { Route, Routes } = await import('react-router');
  const scenario = (unresolved: string, unpriced: string) => ({
    balances: [],
    unresolved,
    unpriced,
    tariffs: [],
    invoices: [],
  });
  let current = scenario('2', '3');
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({ data: current })));
  fixture.context = {
    token: 'test',
    workspace: { id: 'project', organization_id: 'org' },
    session: { kind: 'operator' },
    models: [{ id: 'qwen/text' }],
  } as unknown as DashboardContext;
  const view = render(
    <MemoryRouter initialEntries={['/workspaces/demo/billing']}>
      <Routes>
        <Route path="/workspaces/:ws/billing" element={<BillingRoute />} />
      </Routes>
    </MemoryRouter>,
  );
  await screen.findByText('Pending settlement · missing rates');
  expect(screen.getByText('2 requests awaiting settlement · 3 requests without a customer rate')).toBeTruthy();
  expect(screen.getByRole('link', { name: 'Inspect pending requests' }).getAttribute('href')).toBe('/workspaces/demo/executions?settlement=pending');
  const reviewRates = screen.getByRole('button', { name: 'Review rates' });
  expect(reviewRates).toBeTruthy();

  current = scenario('4', '0');
  await userEvent.click(screen.getByRole('button', { name: 'Refresh billing' }));
  await screen.findByText('Pending settlement');
  expect(screen.queryByRole('button', { name: 'Review rates' })).toBeNull();

  current = scenario('0', '5');
  await userEvent.click(screen.getByRole('button', { name: 'Refresh billing' }));
  await screen.findByText('No rate set');
  expect(screen.queryByRole('link', { name: 'Inspect pending requests' })).toBeNull();
  await userEvent.click(screen.getByRole('button', { name: 'Review rates' }));
  await screen.findByRole('tabpanel', { name: 'Rates' });
  view.unmount();
});

it('sorts callable workspace models first on Rates and labels unsupplied historical tariffs as Currently unavailable', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn(async () =>
      Response.json({
        data: {
          ...data,
          tariffs: [
            { model_alias: 'qiniu/kimi-k3-free', revision: 'r1', currency: 'USD', prompt_rate: '0', completion_rate: '0' },
            { model_alias: 'qiniu/conatus-free', revision: 'r2', currency: 'USD', prompt_rate: '10000', completion_rate: '10000' },
          ],
        },
      }),
    ),
  );
  fixture.context = {
    token: 'test',
    workspace: { id: 'project', organization_id: 'org' },
    session: { kind: 'operator' },
    models: [{ id: 'qiniu/conatus-free', callable: true }],
    modelsLoading: false,
  } as unknown as DashboardContext;
  render(<MemoryRouter initialEntries={['/billing?tab=rates']}><BillingRoute /></MemoryRouter>);
  const table = await screen.findByRole('table', { name: 'Customer model rates' });
  const rows = within(table).getAllByRole('row');
  expect(rows[1]?.textContent).toContain('Conatus Free');
  expect(rows[1]?.textContent).not.toContain('Currently unavailable');
  expect(rows[2]?.textContent).toContain('Kimi K3 Free');
  expect(rows[2]?.textContent).toContain('Currently unavailable');
});
