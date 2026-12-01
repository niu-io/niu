import { describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, useLocation, useNavigate } from 'react-router';
import GatewayActivity, { taskOutcome } from '../../../../app/features/executions/components/GatewayActivity';
import { saveLocale } from '../../../../app/shell/locale';

const knownKeys = [{id:'key-1',name:'Build app',allowed_models:['*'],revoked:false,expired:false}];

const base = '/api/v1/workspaces/project-1';

function makeRequest(attemptId: string, taskId: string | null, model: string, taskEvidence = null, customerCharge: { customer_charge_currency: string | null; customer_charge_nanos: string | null; customer_charge_status: string } = { customer_charge_currency: null, customer_charge_nanos: null, customer_charge_status: 'unpriced' }) {
  return {
    attempt_id: attemptId,
    operation_id: `operation-${attemptId}`,
    api_key_id: null,
    key_name: null,
    task_id: taskId,
    task_evidence: taskEvidence,
    model,
    provider_model: 'provider-fast-v2',
    created_at: '2026-09-27T00:05:00.000000Z',
    dispatched_at: '2026-09-27T00:05:00.000000Z',
    completed_at: '2026-09-27T00:05:00.002000Z',
    duration_ms: 2,
    execution: 'confirmed_completed',
    ...customerCharge,
    usage_confidence: 'provider_reported',
    prompt_tokens: '12',
    completion_tokens: '6',
  };
}

const summary = {
  request_count: 2,
  request_histogram: [{start_ms: 1767225600000, end_ms: 1767225601000, request_count: 2}],
  usage_count: 2,
  prompt_tokens: '24',
  completion_tokens: '12',
  timing_count: 2,
  average_duration_ms: 2,
  unresolved_customer_charge_count: 0,
  unpriced_request_count: 1,
  customer_charges: [{ currency: 'USD', amount_nanos: '250000000', charged_requests: 1 }],
  usage_by_model: [{ model_alias: 'fast', request_count: 2, usage_count: 2, prompt_tokens: '24', completion_tokens: '12', unknown_usage_count: 0 }],
  usage_by_key: [{ api_key_id: 'key-1', key_name: 'Build app', request_count: 2, usage_count: 2, prompt_tokens: '24', completion_tokens: '12', unknown_usage_count: 0 }],
};

function RouteHash() { return <output aria-label="Selected request URL">{useLocation().hash}</output>; }
function RouteQuery() { return <output aria-label="Route query">{useLocation().search}</output>; }

it.each([
  ['/workspaces/demo', undefined],
  ['/activity?workspace=demo', '/workspaces/demo'],
])('links activity billing to the selected workspace from %s', async (entry, workspaceRoute) => {
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
    if (String(input).endsWith('/keys')) return Response.json({ data: [] });
    return Response.json({ data: [], next_cursor: null, summary });
  }));
  render(<MemoryRouter initialEntries={[entry]}><GatewayActivity token="test" models={['fast']} statisticsOnly workspaceRoute={workspaceRoute} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  expect((await screen.findByRole('link', {name: 'View billing'})).getAttribute('href')).toBe('/workspaces/demo/billing');
});

it('uses the same local calendar boundaries for query and histogram on a single-day range', async () => {
  const start = new Date(2026, 9, 9).getTime();
  const end = new Date(2026, 9, 10).getTime();
  const calls: string[] = [];
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
    const path = String(input); calls.push(path);
    if (path.endsWith('/keys')) return Response.json({data: []});
    return Response.json({data: [makeRequest('day', null, 'fast')], next_cursor: null,
      summary: {...summary, request_histogram: [{start_ms: start, end_ms: end, request_count: 1}]}});
  }));
  render(<MemoryRouter initialEntries={['/workspaces/demo/executions?from=2026-10-09&to=2026-10-09']}><GatewayActivity token="test" models={['fast']} initialScope={{organizationId: 'org-1', projectId: 'project-1'}} /></MemoryRouter>);
  const chart = await screen.findByRole('img', {name: 'Requests over time'});
  const query = new URL(calls.find(path => path.includes('/requests?'))!, 'http://localhost').searchParams;
  expect(query.get('from_ms')).toBe(String(start));
  expect(query.get('to_ms')).toBe(String(end));
  const format = new Intl.DateTimeFormat(undefined, {dateStyle: 'medium', timeStyle: 'medium'});
  expect(screen.getByText(format.format(new Date(start)))).toBeTruthy();
  expect(screen.getByText(format.format(new Date(end)))).toBeTruthy();
  expect(chart.querySelector('rect')?.getAttribute('x')).toBe('464');
  expect(chart.querySelector('rect')?.getAttribute('width')).toBe('28');
});

it('explains durable failure classifications when request payloads are unavailable', async () => {
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async input => {
    const path=String(input);
    if(path.endsWith('/keys')) return Response.json({data:knownKeys});
    if(path.includes('/payload')) return Response.json({data:null});
    if(path.endsWith('/guardrails')) return Response.json({data:null});
    return Response.json({data:[{...makeRequest('rejected',null,'fast'),execution:'may_have_executed',failure:{kind:'upstream_region_unavailable',upstream_http_status:403},timing:{http_status:502,total_ms:1200,complete:true}}],next_cursor:null,summary});
  }));
  render(<MemoryRouter><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}}/></MemoryRouter>);
  await userEvent.setup().click(await screen.findByRole('button',{name:'fast',exact:true}));
  const dialog=await screen.findByRole('dialog',{name:'Request details'});
  expect(within(dialog).getByText('This model is unavailable in the upstream account’s region.')).toBeTruthy();
  expect(within(dialog).getByText('Provider 403')).toBeTruthy();
  expect(within(dialog).getByText('Unresolved')).toBeTruthy();
  expect(await within(dialog).findByText('Request and response bodies were not retained or have expired.')).toBeTruthy();
});

it('keeps unknown video execution distinct from saved submission HTTP diagnostics', async () => {
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
    const path = String(input);
    if (path.endsWith('/keys')) return Response.json({data: []});
    if (path.includes('/payload') || path.endsWith('/guardrails')) return Response.json({data: null});
    return Response.json({data: [{...makeRequest('video-unknown', null, 'video-model'),
      request_kind: 'video', execution: 'may_have_executed', usage_confidence: 'unknown',
      prompt_tokens: null, completion_tokens: null,
      customer_charge_status: 'unknown', customer_charge_nanos: null,
      failure: {kind: 'upstream_http_error', upstream_http_status: 401},
      timing: {http_status: 202, total_ms: 1200, complete: true},
    }], next_cursor: null, summary});
  }));
  render(<MemoryRouter><GatewayActivity token="test" models={['video-model']} initialScope={{organizationId: 'org-1', projectId: 'project-1'}} /></MemoryRouter>);
  await userEvent.setup().click(await screen.findByRole('button', {name: 'video-model', exact: true}));
  const dialog = await screen.findByRole('dialog', {name: 'Request details'});
  expect(within(dialog).getByText('Provider 401')).toBeTruthy();
  expect(within(dialog).getByText('202')).toBeTruthy();
  expect(within(dialog).getByText('Unresolved')).toBeTruthy();
  expect(within(dialog).queryByText('Finish reason')).toBeNull();
  expect(within(dialog).queryByText('Not charged')).toBeNull();
  expect(within(dialog).queryByText('Completed')).toBeNull();
});

it('requests a short overview preview while preserving totals and access to the full logs', async () => {
  const fetcher = vi.fn<typeof fetch>(async input => {
    const query = new URL(String(input), 'http://localhost').searchParams;
    expect(query.get('limit')).toBe('10');
    return Response.json({data: Array.from({length:10}, (_, index) => makeRequest(`recent-${index}`, null, `model-${index}`)), next_cursor:'older', summary:{...summary, request_count:61}});
  });
  vi.stubGlobal('fetch', fetcher);
  const { container } = render(<MemoryRouter initialEntries={['/workspaces/demo']}><GatewayActivity compact token="test" models={[]} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  await screen.findByRole('button', {name:'model-9'});
  expect(screen.getByText('61')).toBeTruthy();
  expect(screen.getByText('All time')).toBeTruthy();
  expect(screen.getByText('Showing latest 10')).toBeTruthy();
  expect(screen.getByRole('region', {name:'Workspace request totals'})).toBeTruthy();
  expect(container.querySelectorAll('.gateway-activity-summary article')).toHaveLength(4);
  expect(screen.getByRole('heading', {name:'Requests over time'})).toBeTruthy();
  expect(screen.queryByRole('heading', {name:'Requests by model'})).toBeNull();
  expect(within(screen.getByRole('region', {name:'Recent requests'})).getAllByRole('row')).toHaveLength(11);
  expect(screen.getByRole('link', {name:/Workspace usage/}).getAttribute('href')).toBe('/workspaces/demo/usage');
  expect(screen.getByRole('link', {name:/View all requests/}).getAttribute('href')).toBe('/workspaces/demo/executions');
  expect(screen.queryByRole('button', {name:'Load older requests'})).toBeNull();
  for (const heading of ['Customer charge breakdown', 'Top keys', 'Delivery status', 'Model usage']) {
    expect(screen.queryByRole('heading', {name: heading})).toBeNull();
  }
});

it('offers first-use guidance instead of zeroed analytics when a workspace has no requests', async () => {
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
    if (String(input).endsWith('/keys')) return Response.json({data: []});
    return Response.json({data: [], next_cursor: null, summary: {...summary, request_count: 0, usage_count: 0, prompt_tokens: '0', completion_tokens: '0', customer_charges: [], usage_by_model: [], usage_by_key: []}});
  }));
  const { container } = render(<MemoryRouter initialEntries={['/workspaces/demo']}><GatewayActivity compact emptyState={<div>First request setup</div>} token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  expect(await screen.findByText('First request setup')).toBeTruthy();
  expect(screen.getByRole('heading', {name:'Get started'})).toBeTruthy();
  expect(screen.queryByRole('heading', {name:'No requests yet'})).toBeNull();
  expect(container.querySelector('.gateway-activity-summary')).toBeNull();
  expect(screen.queryByRole('heading', {name:'Requests over time'})).toBeNull();
  expect(screen.queryByRole('heading', {name:'Model usage'})).toBeNull();
  expect(screen.getByRole('link', {name:/Workspace usage/}).getAttribute('href')).toBe('/workspaces/demo/usage');
  expect(screen.getByRole('link', {name:/View all requests/}).getAttribute('href')).toBe('/workspaces/demo/executions');
});

it('keeps the compact key preview empty state quiet instead of offering workspace onboarding', async () => {
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async () => Response.json({data: [], next_cursor: null, summary: {...summary, request_count: 0}})));
  render(<MemoryRouter initialEntries={['/workspaces/demo/keys/key-1']}><GatewayActivity compact emptyState={<div>Workspace onboarding</div>} token="test" models={[]} preferredKeyId="key-1" initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  expect(await screen.findByRole('heading', {name:'No requests yet'})).toBeTruthy();
  expect(screen.queryByText('Workspace onboarding')).toBeNull();
});

it('names clickable request rows with human-readable details and supports keyboard inspection', async()=>{
  const id='11111111-1111-4111-8111-111111111111';
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async()=>Response.json({data:[makeRequest(id,null,'openai/fast')],next_cursor:null,summary})));
  render(<MemoryRouter initialEntries={['/workspaces/demo']}><GatewayActivity compact token="test" models={[]} initialScope={{organizationId:'org-1',projectId:'project-1'}}/></MemoryRouter>);
  const row=await screen.findByRole('row',{name:/fast · .* · Completed/});
  expect(row.getAttribute('aria-label')).not.toContain(id);
  row.focus();await userEvent.setup().keyboard('{Enter}');
  const dialog=await screen.findByRole('dialog',{name:'Request details'});
  await waitFor(()=>expect(document.activeElement).toBe(within(dialog).getByRole('heading',{name:'Request details'})));
  await userEvent.setup().keyboard('{Escape}');
  await waitFor(()=>expect(document.activeElement).toBe(row));
});

it('preserves the API key scope when opening full logs from a compact preview', async () => {
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async () => Response.json({data:[],next_cursor:null,summary})));
  render(<MemoryRouter initialEntries={['/workspaces/demo/keys/key-1']}><GatewayActivity compact token="test" models={[]} preferredKeyId="key-1" preferredKeySlug="build-app" initialScope={{organizationId:'org-1',projectId:'project-1'}}/></MemoryRouter>);
  await screen.findByRole('link',{name:/View all requests/});
  expect(screen.getByRole('region', {name:'Filtered request totals'})).toBeTruthy();
  expect(screen.queryByRole('region', {name:'Workspace request totals'})).toBeNull();
  expect(screen.getByRole('link',{name:/View all requests/}).getAttribute('href')).toBe('/workspaces/demo/executions?key=build-app');
});

it('does not offer to clear the fixed key scope of an empty key preview', async () => {
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async () => Response.json({data:[],next_cursor:null,summary:{...summary,request_count:0}})));
  render(<MemoryRouter initialEntries={['/workspaces/demo/keys/key-1']}><GatewayActivity compact token="test" models={[]} preferredKeyId="key-1" initialScope={{organizationId:'org-1',projectId:'project-1'}}/></MemoryRouter>);
  await screen.findByRole('heading',{name:'No requests yet'});
  expect(screen.queryByRole('button',{name:'Clear filters'})).toBeNull();
  expect(screen.getByRole('link',{name:/View all requests/}).getAttribute('href')).toContain('keyId=key-1');
});

it('shows exact reported token subsets, zero and unknown independently without losing filters', async () => {
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => Response.json(String(input).endsWith('/keys') ? {data: []} : {data: [], next_cursor: null, summary: {...summary, request_count: 151, token_categories: {cached_input_tokens: '18446744073709551614', cached_input_requests: 2, cached_input_unknown_requests: 149, reasoning_output_tokens: '0', reasoning_output_requests: 1, reasoning_output_unknown_requests: 150}}})));
  render(<MemoryRouter initialEntries={['/workspaces/demo/usage?modelAlias=fast&chargeBy=key&latency=p95']}><RouteQuery /><GatewayActivity token="test" models={['fast']} statisticsOnly initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  await screen.findByText('2 requests reported · 149 unknown · 24 prompt · 12 output');
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', {name: 'Token metric'}));
  await user.click(await screen.findByRole('menuitemradio', {name: 'Cached input'}));
  const card = screen.getByRole('button', {name: 'Token metric'}).closest('article')!;
  expect(within(card).getByText(BigInt('18446744073709551614').toLocaleString())).toBeTruthy();
  expect(within(card).getByText('2 requests reported · 149 unknown · included in input')).toBeTruthy();
  const query = new URLSearchParams(screen.getByLabelText('Route query').textContent!);
  expect(query.get('tokens')).toBe('cached');
  expect(query.get('modelAlias')).toBe('fast');
  expect(query.get('chargeBy')).toBe('key');
  expect(query.get('latency')).toBe('p95');
  await user.click(screen.getByRole('button', {name: 'Token metric'}));
  await user.click(await screen.findByRole('menuitemradio', {name: 'Reasoning'}));
  expect(within(card).getByText('0')).toBeTruthy();
  expect(within(card).getByText('1 request reported · 150 unknown · included in output')).toBeTruthy();
  await user.click(screen.getByRole('button', {name: 'Token metric'}));
  await user.click(await screen.findByRole('menuitemradio', {name: 'Token usage'}));
  expect(within(card).getByText('36')).toBeTruthy();
  expect(new URLSearchParams(screen.getByLabelText('Route query').textContent!).has('tokens')).toBe(false);
});

it.each([null, undefined])('keeps unreported category tokens unknown (%s)', async value => {
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => Response.json(String(input).endsWith('/keys') ? {data: []} : {data: [], next_cursor: null, summary: {...summary, token_categories: value === undefined ? undefined : {cached_input_tokens: null, cached_input_requests: 0, cached_input_unknown_requests: 2, reasoning_output_tokens: null, reasoning_output_requests: 0, reasoning_output_unknown_requests: 2}}})));
  render(<MemoryRouter initialEntries={['/workspaces/demo/usage?tokens=cached']}><GatewayActivity token="test" models={['fast']} statisticsOnly initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  await screen.findByText(value === undefined ? 'Category reporting unavailable' : '0 requests reported · 2 unknown · included in input');
  const card = screen.getByRole('button', {name: 'Token metric'}).closest('article')!;
  expect(within(card).getByText('—')).toBeTruthy();
  expect(within(card).queryByText('0')).toBeNull();
});

it('keeps row selection and adjacent request details in the URL while retaining filters', async () => {
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async input => {
    const path=String(input);
    if (path.endsWith('/keys')) return Response.json({data:knownKeys});
    if (path.includes('/payload')) return new Response('{}',{status:404});
    if (path.endsWith('/guardrails')) return Response.json({data:[]});
    return Response.json({data:[makeRequest('first',null,'fast'),makeRequest('second',null,'slow')],next_cursor:null,summary});
  }));
  render(<MemoryRouter initialEntries={['/workspaces/demo/executions?keyId=key-1']}><GatewayActivity token="test" models={['fast','slow']} initialScope={{organizationId:'org-1',projectId:'project-1'}}/><RouteQuery/><RouteHash/></MemoryRouter>);
  const user=userEvent.setup();
  await user.click(await screen.findByRole('button',{name:'fast',exact:true}));
  expect(screen.getByLabelText('Selected request URL').textContent).toBe('#gateway-attempt-first');
  const dialog=await screen.findByRole('dialog',{name:'Request details'});
  await user.click(within(dialog).getByRole('button',{name:'Next request'}));
  expect(screen.getByLabelText('Selected request URL').textContent).toBe('#gateway-attempt-second');
  expect(screen.getByLabelText('Route query').textContent).toBe('?keyId=key-1');
  await user.click(within(dialog).getByRole('button',{name:'Previous request'}));
  expect(screen.getByLabelText('Selected request URL').textContent).toBe('#gateway-attempt-first');
  await user.click(within(dialog).getByRole('button',{name:'Close',exact:true}));
  expect(screen.getByLabelText('Selected request URL').textContent).toBe('');
});

it('closes request details when navigation removes the request URL fragment', async () => {
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async input => {
    const path=String(input);
    if (path.endsWith('/keys')) return Response.json({data:knownKeys});
    if (path.endsWith('/guardrails')) return Response.json({data:[]});
    if (path.includes('/payload')) return new Response('{}',{status:404});
    return Response.json({data:[makeRequest('linked',null,'fast')],next_cursor:null,summary});
  }));
  let navigate!: ReturnType<typeof useNavigate>;
  function NavigationProbe() { navigate=useNavigate(); return <RouteQuery/>; }
  render(<MemoryRouter initialEntries={['/workspaces/demo/executions?keyId=key-1#gateway-attempt-linked']}><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}}/><NavigationProbe/></MemoryRouter>);
  await screen.findByRole('dialog',{name:'Request details'});
  await act(async()=>{await navigate('/workspaces/demo/executions?keyId=key-1');});
  await waitFor(()=>expect(screen.queryByRole('dialog',{name:'Request details'})).toBeNull());
  expect(screen.getByLabelText('Route query').textContent).toBe('?keyId=key-1');
});

it('keeps a dismissed deep-linked sheet closed after refresh and retains key filters', async () => {
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async input => {
    const path=String(input);
    if (path.endsWith('/keys')) return Response.json({data:knownKeys});
    if (path.includes('/payload')) return new Response('{}',{status:404});
    if (path.endsWith('/guardrails')) return Response.json({data:[]});
    return Response.json({data:[makeRequest('linked',null,'fast')],next_cursor:null,summary});
  }));
  render(<MemoryRouter initialEntries={['/workspaces/demo/executions?keyId=key-1#gateway-attempt-linked']}><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}}/><RouteQuery/></MemoryRouter>);
  const user=userEvent.setup();
  const dialog=await screen.findByRole('dialog',{name:'Request details'});
  await user.click(within(dialog).getByRole('button',{name:'Close',exact:true}));
  await waitFor(()=>expect(screen.queryByRole('dialog',{name:'Request details'})).toBeNull());
  await waitFor(()=>expect(document.activeElement).toBe(document.getElementById('gateway-attempt-linked')));
  expect(screen.getByLabelText('Route query').textContent).toBe('?keyId=key-1');
  await user.click(screen.getByRole('button',{name:'Refresh requests'}));
  await screen.findByRole('button',{name:'fast',exact:true});
  expect(screen.queryByRole('dialog',{name:'Request details'})).toBeNull();
});

it('shows request cache and reasoning subsets without changing totals, preserving zero and unknown', async () => {
  const first = {...makeRequest('first', null, 'fast'), prompt_tokens: '9007199254740993', cached_input_tokens: '9007199254740993', reasoning_output_tokens: '0', finish_reasons: [{index: 0, reason: 'length'}, {index: 1, reason: 'tool_calls'}]};
  const second = {...makeRequest('second', null, 'fast'), cached_input_tokens: null, reasoning_output_tokens: null};
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
    const path = String(input);
    if (path.endsWith('/keys')) return Response.json({data: []});
    if (path.includes('/payload')) return Response.json({error: 'not retained'}, {status: 404});
    if (path.endsWith('/guardrails')) return Response.json({data: []});
    return Response.json({data: [first, second], next_cursor: null, summary});
  }));
  render(<MemoryRouter><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  const user = userEvent.setup();
  await user.click((await screen.findAllByRole('button', {name: 'fast', exact: true}))[0]);
  const dialog = await screen.findByRole('dialog');
  expect(within(dialog).getByText(`Cached: ${BigInt('9007199254740993').toLocaleString()}`)).toBeTruthy();
  expect(within(dialog).getByText('Reasoning: 0')).toBeTruthy();
  expect(within(dialog).getByText('Choice 1: Token limit reached')).toBeTruthy();
  expect(within(dialog).getByText('Choice 2: Tool calls')).toBeTruthy();
  expect(within(dialog).getByText(BigInt('9007199254740993').toLocaleString())).toBeTruthy();
  expect(within(dialog).getByText('6')).toBeTruthy();
  const detailContent = within(dialog).getByLabelText("Request detail content");
  detailContent.scrollTop = 500;
  await user.click(within(dialog).getByRole('button', {name: 'Next request'}));
  expect(detailContent.scrollTop).toBe(0);
  expect(document.activeElement).toBe(within(dialog).getByRole('heading', {name:'Request details'}));
  expect(within(dialog).getByText('Cached: Unknown')).toBeTruthy();
  expect(within(dialog).getByText('Reasoning: Unknown')).toBeTruthy();
  expect(within(dialog).getByText('Not reported')).toBeTruthy();
  expect(within(dialog).queryByText('Choice 1: Token limit reached')).toBeNull();
  expect(within(dialog).getByText('12')).toBeTruthy();
  expect(within(dialog).getByText('6')).toBeTruthy();
});

it('shows full-range latency percentiles and preserves filters when changing the metric', async () => {
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async input => Response.json(String(input).endsWith('/keys') ? {data:[]} : {data:[],next_cursor:null,summary:{...summary,request_count:151,timing_count:100,average_duration_ms:25,latency_percentiles:{boundary:'gateway_body_ms',sample_count:100,p50_ms:10,p95_ms:800,p99_ms:900}}})));
  render(<MemoryRouter initialEntries={['/workspaces/demo/usage?modelAlias=fast&chargeBy=key']}><RouteQuery /><GatewayActivity token="test" models={['fast']} statisticsOnly initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  await screen.findByText('25 ms');
  const user=userEvent.setup();
  await user.click(screen.getByRole('button',{name:'Latency metric'}));
  await user.click(await screen.findByRole('menuitemradio',{name:'P95 latency'}));
  expect(screen.getByText('800 ms')).toBeTruthy();
  expect(screen.getByText('100 complete gateway timings')).toBeTruthy();
  const query=new URLSearchParams(screen.getByLabelText('Route query').textContent!);
  expect(query.get('modelAlias')).toBe('fast');expect(query.get('chargeBy')).toBe('key');expect(query.get('latency')).toBe('p95');
});

it('keeps latency unavailable when there are no completed timing samples', async () => {
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async input => Response.json(String(input).endsWith('/keys') ? {data:[]} : {data:[],next_cursor:null,summary:{...summary,timing_count:0,average_duration_ms:null,latency_percentiles:{boundary:'gateway_body_ms',sample_count:0,p50_ms:null,p95_ms:null,p99_ms:null}}})));
  render(<MemoryRouter initialEntries={['/workspaces/demo/usage?latency=p99']}><GatewayActivity token="test" models={['fast']} statisticsOnly initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  await screen.findByText('0 complete gateway timings');
  const card=screen.getByRole('button',{name:'Latency metric'}).closest('article')!;
  expect(within(card).getByText('—')).toBeTruthy();
  expect(card.textContent).not.toContain('0 ms');
});

it('investigates full-range charges by model and key without mixing currencies or exposing IDs', async () => {
  const covered = {request_count:1,charged_requests:1,unresolved_requests:0,unpriced_requests:0,not_charged_requests:0};
  const unknown = {...covered,charged_requests:0,unresolved_requests:1,currency:null,amount_nanos:null};
  const keyId='12345678-1234-1234-1234-123456789abc';
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async input => Response.json(String(input).endsWith('/keys') ? {data:[{...knownKeys[0],id:keyId,slug:'production'}]} : {data:[],next_cursor:null,summary:{...summary,
    charges_by_model:[{...covered,model_alias:'fast',currency:'USD',amount_nanos:'9007199254740993'},{...covered,model_alias:'fast',currency:'EUR',amount_nanos:'1000000000'},{...unknown,model_alias:'fast'}],
    charges_by_key:[{...covered,api_key_id:keyId,key_name:'Production',currency:'USD',amount_nanos:'9007199254740993'},{...unknown,api_key_id:keyId,key_name:'Production'}],
  }})));
  render(<MemoryRouter initialEntries={['/workspaces/demo/usage?from=2026-09-01&modelAlias=fast&httpStatus=502']}><RouteQuery /><GatewayActivity token="test" models={['fast']} statisticsOnly initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  const region=await screen.findByRole('region',{name:'Customer charge breakdown'});
  await within(region).findByText('$9007199.254740993');
  expect(within(region).getByText('€1.00')).toBeTruthy();
  expect(within(region).getByText('2 charged · 1 unresolved')).toBeTruthy();
  expect(within(region).getAllByRole('row')).toHaveLength(2);
  const user=userEvent.setup();
  await user.click(within(region).getByRole('button',{name:'Group customer charges'}));
  await user.click(await screen.findByRole('menuitemradio',{name:'API key',exact:true}));
  expect(within(region).getByText('1 charged · 1 unresolved')).toBeTruthy();
  expect(region.textContent).not.toContain(keyId);
  const url=new URL(within(region).getByRole('link',{name:'View charge requests for Production'}).getAttribute('href')!,'http://localhost');
  expect(Object.fromEntries(url.searchParams)).toEqual({from:'2026-09-01',modelAlias:'fast',key:'production',httpStatus:'502'});
  expect(screen.getByLabelText('Route query').textContent).toContain('chargeBy=key');
});

describe('gateway activity', () => {
  it('links full-range delivery counts to scoped Logs while preserving date, model and key filters', async () => {
    vi.stubGlobal('fetch',vi.fn<typeof fetch>(async(input)=>Response.json(String(input).endsWith('/keys') ? {data:knownKeys} : {data:[],next_cursor:null,summary:{...summary,request_count:151,delivery_statuses:[{http_status:200,request_count:20},{http_status:502,request_count:1},{http_status:null,request_count:130}]}})));
    render(<MemoryRouter initialEntries={['/workspaces/demo/usage?from=2026-09-01&to=2026-09-05&modelAlias=fast&keyId=key-1']}><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}} statisticsOnly /></MemoryRouter>);
    const failed=await screen.findByRole('link',{name:'502'});
    const url=new URL(failed.getAttribute('href')!,'http://localhost');
    expect(url.pathname).toBe('/workspaces/demo/executions');
    expect(Object.fromEntries(url.searchParams)).toEqual({from:'2026-09-01',to:'2026-09-05',modelAlias:'fast',keyId:'key-1',httpStatus:'502'});
    expect(screen.getByRole('link',{name:'Unknown'}).getAttribute('href')).toContain('httpStatus=unknown');
    expect(screen.getByRole('row',{name:'Unknown 130'})).toBeTruthy();
  });

  it('filters by recorded HTTP status and clears it without losing other URL parameters', async () => {
    const calls:string[]=[];
    vi.stubGlobal('fetch',vi.fn<typeof fetch>(async input=>{
      const url=String(input);calls.push(url);
      return Response.json(url.endsWith('/keys')?{data:[]}:{data:[makeRequest('first',null,'fast')],next_cursor:null,summary:{...summary,delivery_statuses:[{http_status:502,request_count:1},{http_status:null,request_count:1}]}});
    }));
    render(<MemoryRouter initialEntries={['/workspaces/demo/executions?modelAlias=fast&sort=input_desc&columns=status,charge']}><RouteQuery /><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
    await screen.findByRole('button',{name:'fast',exact:true});
    const user=userEvent.setup();
    await user.click(screen.getByRole('button',{name:'Filter requests'}));
    fireEvent.click(screen.getByRole('menuitem',{name:'HTTP status',exact:true}));
    await user.click(await screen.findByRole('menuitemradio',{name:'502'}));
    await waitFor(()=>expect(calls.some(url=>url.includes('http_status=502&sort=input_desc'))).toBe(true));
    expect(screen.getByLabelText('Route query').textContent).toContain('columns=status%2Ccharge');
    await user.click(await screen.findByRole('button',{name:/502.*Remove filter/}));
    expect(screen.getByLabelText('Route query').textContent).not.toContain('httpStatus=');
    expect(screen.getByLabelText('Route query').textContent).toContain('sort=input_desc');
  });
  it('sends sorting to the server for initial pages, cursor pages and exports while preserving URL view state', async () => {
    const calls: string[] = [];
    const fetcher=vi.fn<typeof fetch>(async input => {
      const url=String(input);calls.push(url);
      if(url.endsWith('/keys'))return Response.json({data:[]});
      if(url.includes('/requests/export'))return new Response('Time (UTC),Model\r\n', {status:413});
      const params=new URL(url,'http://localhost').searchParams;
      return Response.json({data:[makeRequest(params.has('after')?'second':'first',null,'fast')],next_cursor:params.has('after')?null:'older-cursor',summary});
    });
    vi.stubGlobal('fetch',fetcher);
    render(<MemoryRouter initialEntries={['/workspaces/demo/executions?modelAlias=fast&columns=status,charge&view=diagnosis']}><RouteQuery /><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
    await screen.findByRole('button',{name:'fast',exact:true});
    const user=userEvent.setup();
    await user.click(screen.getByRole('button',{name:'Request actions'}));
    await user.click(screen.getByRole('menuitemradio',{name:'Most output tokens'}));
    await waitFor(()=>expect(calls.some(url=>url.includes('model_alias=fast&sort=output_desc&limit=100'))).toBe(true));
    expect(screen.getByLabelText('Route query').textContent).toContain('columns=status%2Ccharge');
    expect(screen.getByLabelText('Route query').textContent).toContain('view=diagnosis');
    await user.click(await screen.findByRole('button',{name:'Load older requests'}));
    await waitFor(()=>expect(calls.some(url=>url.includes('sort=output_desc&limit=100&after=older-cursor'))).toBe(true));
    await user.click(screen.getByRole('button',{name:'Request actions'}));
    expect(screen.getByRole('menuitemradio',{name:'Most output tokens'}).getAttribute('aria-checked')).toBe('true');
    await user.click(screen.getByRole('menuitem',{name:'Export CSV'}));
    await waitFor(()=>expect(calls.some(url=>url.endsWith('/requests/export?model_alias=fast&sort=output_desc'))).toBe(true));
    await user.click(await screen.findByRole('button',{name:'Request actions'}));
    await user.click(screen.getByRole('menuitemradio',{name:'Newest first'}));
    expect(screen.getByLabelText('Route query').textContent).not.toContain('sort=');
    await waitFor(()=>expect(screen.getAllByRole('button',{name:'fast',exact:true})).toHaveLength(1));
  });
  it('keeps column choices in the URL, preserves filters and restores defaults without refetching', async () => {
    const fetcher = vi.fn<typeof fetch>(async input => ({ ok: true, json: async () => String(input).endsWith('/keys') ? {data: []} : {data:[makeRequest('first',null,'fast')],next_cursor:null,summary} } as Response));
    vi.stubGlobal('fetch', fetcher);
    render(<MemoryRouter initialEntries={['/workspaces/demo/executions?modelAlias=fast&view=diagnosis']}><RouteQuery /><GatewayActivity token="admin-session" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
    await screen.findByRole('button',{name:'fast',exact:true});
    const calls = fetcher.mock.calls.length;
    const user = userEvent.setup();
    await user.click(screen.getByRole('button',{name:'Table settings'}));
    expect(screen.getByRole('menuitemcheckbox',{name:'Model'}).getAttribute('aria-disabled')).toBe('true');
    await user.click(screen.getByRole('menuitemcheckbox',{name:'Input tokens'}));
    expect(screen.getByRole('menuitemcheckbox',{name:'Input tokens'}).getAttribute('aria-checked')).toBe('false');
    expect(screen.getByLabelText('Route query').textContent).toContain('modelAlias=fast');
    expect(screen.getByLabelText('Route query').textContent).toContain('view=diagnosis');
    expect(screen.getByLabelText('Route query').textContent).toContain('columns=');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('columnheader',{name:'Input tokens'})).toBeNull();
    expect(fetcher.mock.calls.length).toBe(calls);
    await user.click(screen.getByRole('button',{name:'Table settings'}));
    await user.click(screen.getByRole('menuitem',{name:'Reset columns'}));
    expect(await screen.findByRole('columnheader',{name:'Input tokens'})).toBeTruthy();
    expect(screen.getByLabelText('Route query').textContent).not.toContain('columns=');
  });

  it('prioritizes model identity and time on mobile while keeping charges selectable', async () => {
    vi.stubGlobal('innerWidth',390);
    vi.stubGlobal('matchMedia',vi.fn(()=>({matches:true,addEventListener:vi.fn(),removeEventListener:vi.fn()})));
    vi.stubGlobal('fetch',vi.fn<typeof fetch>(async input => ({ok:true,json:async()=>String(input).endsWith('/keys')?{data:[]}:{data:[makeRequest('first',null,'fast')],next_cursor:null,summary}} as Response)));
    const view=render(<MemoryRouter><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
    expect(await screen.findByRole('columnheader',{name:'Status'})).toBeTruthy();
    expect(screen.queryByRole('columnheader',{name:'Customer charge'})).toBeNull();
    expect(screen.queryByRole('columnheader',{name:'Time'})).toBeNull();
    expect(view.container.querySelector('.request-summary-time')?.textContent).toBeTruthy();
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', {name: 'Table settings'}));
    await user.click(screen.getByRole('menuitemcheckbox', {name: 'Customer charge'}));
    await user.keyboard('{Escape}');
    expect(screen.getByRole('columnheader', {name: 'Customer charge'})).toBeTruthy();
    view.unmount();
    render(<MemoryRouter initialEntries={['/workspaces/demo/executions?columns=time,latency,invalid']}><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
    expect(await screen.findByRole('columnheader',{name:'Time'})).toBeTruthy();
    expect(screen.getByRole('columnheader',{name:'Duration'})).toBeTruthy();
    expect(screen.queryByRole('columnheader',{name:'invalid'})).toBeNull();
    expect(screen.queryByRole('columnheader',{name:'Customer charge'})).toBeNull();
  });
  it.each([200, 413])('exports the full filtered range or shows actionable size guidance (%s)', async status => {
    const createUrl = vi.fn(() => 'blob:request-export');
    const revokeUrl = vi.fn();
    Object.defineProperty(URL, 'createObjectURL', { configurable: true, value: createUrl });
    Object.defineProperty(URL, 'revokeObjectURL', { configurable: true, value: revokeUrl });
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    const content = new Blob(['Time (UTC),Model\r\n2026-09-01,fast\r\n'], { type: 'text/csv' });
    const fetcher = vi.fn<typeof fetch>(async (input, init) => {
      const path = String(input);
      if (path.endsWith('/keys')) return Response.json({data:knownKeys});
      if (path.includes('/requests/export')) {
        const query = new URL(path, 'http://localhost').searchParams;
        expect(query.get('model_alias')).toBe('fast');
        expect(query.get('key_id')).toBe('key-1');
        expect(query.get('status')).toBe('confirmed_completed');
        expect(query.has('from_ms')).toBe(true);
        expect(query.has('to_ms')).toBe(true);
        expect(query.has('limit')).toBe(false);
        expect(query.has('after')).toBe(false);
        expect(init?.headers).toEqual({ authorization: 'Bearer admin-session', accept: 'text/csv' });
        return { ok: status === 200, status, headers: new Headers({'content-type':'text/csv; charset=utf-8'}), blob: async () => content } as Response;
      }
      return { ok: true, json: async () => path.endsWith('/keys') ? { data: [] } : { data: [makeRequest('first', null, 'fast')], summary, next_cursor: 'older-page' } } as Response;
    });
    vi.stubGlobal('fetch', fetcher);
    render(<MemoryRouter initialEntries={['/workspaces/demo/executions?from=2026-09-01&to=2026-09-05&modelAlias=fast&keyId=key-1&status=confirmed_completed']}><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);
    await screen.findByRole('button', { name: 'fast' });
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Request actions' }));
    await user.click(screen.getByRole('menuitem', { name: 'Export CSV' }));
    if (status === 200) {
      await waitFor(() => expect(click).toHaveBeenCalledTimes(1));
      expect(createUrl).toHaveBeenCalledWith(content);
      expect(click.mock.instances[0].download).toBe('niu-requests.csv');
      await waitFor(() => expect(revokeUrl).toHaveBeenCalledWith('blob:request-export'));
    } else {
      expect(await screen.findByRole('alert')).toHaveProperty('textContent', 'Too many requests to export. Narrow the date range, model or API key filter to 10,000 requests or fewer.');
      expect(click).not.toHaveBeenCalled();
    }
    expect(fetcher.mock.calls.filter(([input]) => String(input).includes('/requests/export'))).toHaveLength(1);
  });

  it.each(['text/html', 'application/json', null])('rejects a successful non-CSV export (%s) and waits for explicit retry', async contentType => {
    const createUrl = vi.fn(() => 'blob:valid-export');
    Object.defineProperty(URL, 'createObjectURL', { configurable: true, value: createUrl });
    Object.defineProperty(URL, 'revokeObjectURL', { configurable: true, value: vi.fn() });
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    let exports = 0;
    vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
      if (String(input).includes('/requests/export')) {
        exports += 1;
        return new Response(exports === 1 ? '<html>Sign in</html>' : 'Time (UTC),Model\r\n', {
          headers: exports > 1 ? {'content-type':'text/csv; charset=utf-8'} : contentType ? {'content-type':contentType} : {},
        });
      }
      return { ok:true, json:async()=>String(input).endsWith('/keys') ? {data:[]} : {data:[makeRequest('first',null,'fast')],summary,next_cursor:null} } as Response;
    }));
    render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}}/></MemoryRouter>);
    await screen.findByRole('button',{name:'fast'});
    const user=userEvent.setup();
    await user.click(screen.getByRole('button',{name:'Request actions'}));
    await user.click(screen.getByRole('menuitem',{name:'Export CSV'}));
    expect(await screen.findByText('The export response was not CSV. Refresh Logs and try again.')).toBeTruthy();
    expect(createUrl).not.toHaveBeenCalled();
    expect(click).not.toHaveBeenCalled();
    expect(exports).toBe(1);
    await user.click(screen.getByRole('button',{name:'Request actions'}));
    await user.click(screen.getByRole('menuitem',{name:'Export CSV'}));
    await waitFor(()=>expect(click).toHaveBeenCalledTimes(1));
    expect(exports).toBe(2);
    expect(screen.queryByText('The export response was not CSV. Refresh Logs and try again.')).toBeNull();
  });

  it('cancels a pending export when the active filters change', async () => {
    let exportSignal: AbortSignal | undefined;
    vi.stubGlobal('fetch', vi.fn<typeof fetch>(async (input, init) => {
      if (String(input).includes('/requests/export')) {
        exportSignal = init?.signal as AbortSignal;
        return new Promise<Response>((_, reject) => exportSignal?.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError'))));
      }
      return { ok: true, json: async () => String(input).endsWith('/keys') ? { data: [] } : { data: [makeRequest('first', null, 'fast')], summary, next_cursor: null } } as Response;
    }));
    render(<MemoryRouter initialEntries={['/workspaces/demo/executions?modelAlias=fast']}><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);
    await screen.findByRole('button', { name: 'fast' });
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Request actions' }));
    await user.click(screen.getByRole('menuitem', { name: 'Export CSV' }));
    expect(await screen.findByRole('status')).toHaveProperty('textContent', 'Preparing export…');
    await user.click(await screen.findByRole('button', { name: /Remove filter/ }));
    await waitFor(() => expect(exportSignal?.aborted).toBe(true));
    expect(screen.queryByText('Preparing export…')).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('shows failed delivery independently of completed upstream execution and its charge', async () => {
    const request = { ...makeRequest('failed-delivery', null, 'fast'),
      timing: { total_ms: 100, dispatch_ms: 2, headers_ms: 100, first_output_ms: null, complete: true, http_status: 502 },
      customer_charge_currency: 'USD', customer_charge_nanos: '17', customer_charge_status: 'charged' };
    vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
      const path = String(input);
      const ok = (body: unknown) => ({ ok: true, status: 200, json: async () => body } as Response);
      if (path.endsWith('/keys')) return ok({ data: [] });
      if (path === `${base}/requests?limit=100`) return ok({ data: [request], next_cursor: null, summary });
      if (path.endsWith('/payloads')) return ok({ data: null });
      if (path.endsWith('/guardrails')) return ok({ data: null });
      throw new Error(`Unexpected request: ${path}`);
    }));
    render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);
    expect((await screen.findByText('Failed · 502')).classList.contains('is-failed')).toBe(true);
    await userEvent.setup().click(screen.getByRole('button', { name: 'fast' }));
    const dialog = await screen.findByRole('dialog', { name: 'Request details' });
    expect(await within(dialog).findByText('502')).toBeTruthy();
    expect(screen.getByText('Provider status')).toBeTruthy();
    expect(screen.getByText('Completed')).toBeTruthy();
    expect(screen.getAllByText('$0.000000017').length).toBeGreaterThan(0);
  });
  it.each([true, false])('opens retained payloads with consistent complete timing (%s)', async complete => {
    const request = { ...makeRequest('retained-attempt', null, 'fast'), duration_ms: 1437, timing: { total_ms: 1486, dispatch_ms: 40, headers_ms: 1486, first_output_ms: null, complete, http_status: 200 } };
    const fetcher = vi.fn<typeof fetch>(async input => {
      const path = String(input);
      const ok = (body: unknown) => ({ ok: true, status: 200, json: async () => body } as Response);
      if (path.endsWith('/keys')) return ok({ data: [] });
      if (path === `${base}/requests?limit=100`) return ok({ data: [request], next_cursor: null, summary });
      if (path === `${base}/requests/retained-attempt/payloads`) return ok({ data: {
        request: { messages: [{ role: 'user', content: 'Diagnose this request' }] },
        response: 'data: {"content":"Useful answer"}\n\ndata: [DONE]',
        content_type: 'text/event-stream', complete: true, truncated: false,
        expires_at: '2026-09-28T00:05:00Z',
      } });
      throw new Error(`Unexpected request: ${path}`);
    });
    vi.stubGlobal('fetch', fetcher);
    const user = userEvent.setup();
    render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);
    await user.click(await screen.findByRole('button', { name: 'fast' }));
    expect(await screen.findByText('Diagnose this request')).toBeTruthy();
    await userEvent.setup().click(screen.getByRole('tab', { name: 'Raw data' }));
    const prompt = await screen.findByRole('textbox', { name: 'Request payload' });
    expect((prompt as HTMLTextAreaElement).value).toContain('Diagnose this request');
    expect((screen.getByRole('textbox', { name: 'Response payload' }) as HTMLTextAreaElement).value).toContain('Useful answer');
    expect(screen.queryByText('Timeline')).toBeNull();
    expect(screen.queryByText('Usage evidence')).toBeNull();
    expect(screen.queryByText('Task evidence')).toBeNull();
    expect(prompt.hasAttribute('readonly')).toBe(true);
    expect(screen.queryByText('1,437 ms')).toBeNull();
    if (complete) expect(within(screen.getByRole('region', {name: 'Request detail content'})).getByText('1,486 ms')).toBeTruthy();
    else {
      expect(screen.queryByText('1,486 ms')).toBeNull();
      expect(screen.getByText(/Response interrupted/)).toBeTruthy();
    }
  });

  it('distinguishes withheld and redacted output without hiding incurred customer charges', async () => {
    const rows = ['blocked', 'indeterminate', 'redacted', null].map((outcome, index) => ({
      ...makeRequest(`attempt-${index}`, null, 'fast', null, { customer_charge_currency: 'USD', customer_charge_nanos: '250000000', customer_charge_status: 'charged' }),
      output_guardrail_outcome: outcome,
    }));
    const calls: string[] = [];
    vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
      const path = String(input); calls.push(path);
      if (path.endsWith('/keys')) return Response.json({ data: [] });
      const filtered = path.includes('status=output_withheld');
      return Response.json({ data: filtered ? rows.slice(0, 2) : rows, next_cursor: null, summary: { ...summary, request_count: filtered ? 2 : 4 } });
    }));
    const user = userEvent.setup();
    render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);
    await screen.findByRole('button', { name: 'Filter requests' });
    await waitFor(() => expect(screen.getAllByText('Output withheld')).toHaveLength(2));
    expect(screen.getByText('Completed · Redacted')).toBeTruthy();
    expect(screen.getByText('Completed')).toBeTruthy();
    expect(screen.getAllByText('$0.25')).toHaveLength(4);
    await user.click(screen.getByRole('button', { name: 'Filter requests' }));
    await user.click(screen.getByRole('menuitem', { name: 'Status', exact: true }));
    fireEvent.click(await screen.findByRole('menuitemradio', { name: 'Output withheld', exact: true }));
    await waitFor(() => expect(calls.some(path => path.includes('status=output_withheld'))).toBe(true));
    await waitFor(() => expect(screen.queryByText('Completed · Redacted')).toBeNull());
    expect(screen.getAllByText('$0.25')).toHaveLength(2);
    expect(screen.getAllByRole('row')).toHaveLength(3);
  });

  it('uses a single mobile menu for status choice and returns to filter categories', async () => {
    vi.stubGlobal('innerWidth', 390);
    vi.stubGlobal('matchMedia', vi.fn(() => ({ matches: true, addEventListener: vi.fn(), removeEventListener: vi.fn() })));
    vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => String(input).endsWith('/keys') ? Response.json({ data: [] }) : Response.json({ data: [], next_cursor: null, summary })));
    const user = userEvent.setup();
    render(<MemoryRouter initialEntries={['/workspaces/demo/executions?view=diagnosis']}><RouteQuery /><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);
    await user.click(await screen.findByRole('button', { name: 'Filter requests' }));
    await user.click(screen.getByRole('menuitem', { name: 'Status', exact: true }));
    expect(screen.getAllByRole('menu')).toHaveLength(1);
    expect(screen.getByRole('menuitemradio', { name: 'Completed', exact: true })).toBeTruthy();
    await user.click(screen.getByRole('menuitem', { name: '← Filters', exact: true }));
    expect(screen.getByRole('menuitem', { name: 'Model', exact: true })).toBeTruthy();
    await user.click(screen.getByRole('menuitem', { name: 'Status', exact: true }));
    await user.click(screen.getByRole('menuitemradio', { name: 'Output withheld', exact: true }));
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    const query = new URLSearchParams(screen.getByLabelText('Route query').textContent || '');
    expect(query.get('status')).toBe('output_withheld');
    expect(query.get('view')).toBe('diagnosis');
    await user.click(screen.getByRole('button', { name: /Output withheld\s*Remove filter/ }));
    await waitFor(() => expect(new URLSearchParams(screen.getByLabelText('Route query').textContent || '').get('status')).toBeNull());
    expect(new URLSearchParams(screen.getByLabelText('Route query').textContent || '').get('view')).toBe('diagnosis');
  });

  it('uses authoritative acceptance evidence while keeping agent claims unverified', () => {
    const claim = { authority: 'agent_claim' as const, result: 'accepted' as const };
    expect(taskOutcome({ execution_id: 'exec-claim', source: 'agent', record_id: 'claim-only', coverage: 'partial', outcomes: [claim] })).toBe('Unverified');
    expect(taskOutcome({ execution_id: 'exec-validated', source: 'agent', record_id: 'validated', coverage: 'complete', outcomes: [claim, { authority: 'deterministic_validator', result: 'accepted' }] })).toBe('Accepted');
    expect(taskOutcome({ execution_id: 'exec-conflict', source: 'agent', record_id: 'conflict', coverage: 'complete', outcomes: [{ authority: 'deterministic_validator', result: 'accepted' }, { authority: 'human_acceptance', result: 'rejected' }] })).toBe('Conflicting evidence');
  });

  it('searches the full range and uses only the matching cursor on subsequent pages', async () => {
    const fetcher = vi.fn<typeof fetch>(async input => {
      const url = new URL(String(input), window.location.origin);
      const { searchParams } = url;
      if (url.pathname.endsWith('/keys')) return Response.json({data: []});
      if (searchParams.get('q') === 'archived') {
        return searchParams.get('after') === 'match-1'
          ? Response.json({data: [makeRequest('match-2', null, 'archived/older')], next_cursor: null, summary})
          : Response.json({data: [makeRequest('match-1', null, 'archived/first')], next_cursor: 'match-1', summary});
      }
      return Response.json({data: [makeRequest('latest', null, 'current')], next_cursor: 'latest', summary});
    });
    vi.stubGlobal('fetch', fetcher);
    const user = userEvent.setup();
    render(<MemoryRouter><RouteQuery/><GatewayActivity token="search-pagination" models={[]} initialScope={{organizationId: 'org-1', projectId: 'project-1'}} /></MemoryRouter>);
    await screen.findByRole('button', {name: 'current'});
    await user.type(screen.getByRole('searchbox', {name: 'Search requests'}), 'archived');
    await screen.findByRole('row', {name: /^first ·/});
    expect(screen.getByLabelText('Route query').textContent).toContain('q=archived');
    expect(screen.queryByRole('button', {name: 'current'})).toBeNull();
    await user.click(screen.getByRole('button', {name: 'Load older requests'}));
    await screen.findByRole('row', {name: /^older ·/});
    expect(fetcher.mock.calls.some(([path]) => String(path).includes('q=archived&limit=100&after=match-1'))).toBe(true);
    expect(fetcher.mock.calls.some(([path]) => String(path).includes('after=latest'))).toBe(false);
  });

  it('shows gateway requests as a filterable log and pages older evidence without mixing in workspace statistics', async () => {
    const first = makeRequest('attempt-new', 'task-history', 'fast', {
      execution_id: 'execution-1', source: 'sample-agent', record_id: 'record-1', coverage: 'partial',
      outcomes: [{ authority: 'agent_claim', result: 'accepted' }],
    });
    const second = makeRequest('attempt-old', 'task-history', 'fast', null, { customer_charge_currency: 'USD', customer_charge_nanos: '250000000', customer_charge_status: 'charged' });
    const calls: Array<{ path: string; init?: RequestInit }> = [];
    const fetcher = vi.fn<typeof fetch>(async (input, init) => {
      const path = String(input);
      calls.push({ path, init });
      const ok = (body: unknown) => ({ ok: true, status: 200, json: async () => body } as Response);
      if (path.endsWith('/keys')) return ok({ data: [{ id: 'key-1', name: 'Dev key', allowed_models: ['fast'], revoked: false, expired: false }] });
      if (path === `${base}/requests?limit=100`) return ok({
        data: [first], next_cursor: 'attempt-new',
        summary: {...summary, request_histogram: [
          ...summary.request_histogram,
          {start_ms: 1767225601000, end_ms: 1767225602000, request_count: 1},
        ]},
      });
      if (path === `${base}/requests?limit=100&after=attempt-new`) return ok({ data: [second], next_cursor: null, summary });
      throw new Error(`Unexpected request: ${path}`);
    });
    vi.stubGlobal('fetch', fetcher);

    const user = userEvent.setup();
    const { container } = render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);

    expect(await screen.findByRole('button', { name: 'fast' })).toBeTruthy();
    expect(screen.getByRole('heading', { name: /Requests/ })).toBeTruthy();
    expect(container.querySelector('.gateway-activity-summary')).toBeNull();
    const chart = screen.getByRole('img', {name: 'Requests over time'});
    expect(chart.textContent).toContain('2 requests');
    const [firstBar, secondBar] = chart.querySelectorAll('rect');
    expect(Number(secondBar.getAttribute('x'))).toBeGreaterThan(Number(firstBar.getAttribute('x')));
    expect(Number(firstBar.getAttribute('width'))).toBeLessThanOrEqual(28);
    expect(Number(secondBar.getAttribute('width'))).toBeLessThanOrEqual(28);
    expect(screen.queryByText(/Latest .* loaded requests/)).toBeNull();
    expect(screen.queryByText('Niu base URL')).toBeNull();
    expect(screen.queryByText('Provider · provider-fast-v2')).toBeNull();
    expect(screen.getByRole('columnheader', { name: 'Customer charge' })).toBeTruthy();
    expect(screen.getAllByText('Unknown').length).toBeGreaterThan(0);

    await user.click(screen.getByRole('button', { name: 'Load older requests' }));

    await waitFor(() => expect(screen.getAllByRole('button', { name: 'fast' })).toHaveLength(2));
    expect(screen.getByText('$0.25')).toBeTruthy();
    await user.click(screen.getAllByText('2 ms')[0]);
    expect(await screen.findByRole('dialog')).toBeTruthy();
    expect(screen.queryByText('attempt-new')).toBeNull();
    expect(screen.getByRole('button', { name: 'Previous request' }).hasAttribute('disabled')).toBe(true);
    await user.click(screen.getByRole('button', { name: 'Next request' }));
    expect(screen.queryByText('attempt-old')).toBeNull();
    expect(screen.getByRole('button', { name: 'Next request' }).hasAttribute('disabled')).toBe(true);
    await user.keyboard('{Escape}');
    expect(screen.getByRole('heading', { name: /Requests/ })).toBeTruthy();
    expect(calls.some(call => call.path.endsWith('/requests?limit=100&after=attempt-new'))).toBe(true);
    expect(screen.queryByRole('button', { name: 'Load older requests' })).toBeNull();
  });

  it('caps single-day request histogram bar width instead of stretching across the page', async () => {
    const req = makeRequest('attempt-single', 'task-single', 'fast', null);
    vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
      const path = String(input);
      const ok = (body: unknown) => ({ ok: true, status: 200, json: async () => body } as Response);
      if (path.endsWith('/keys')) return ok({ data: [] });
      return ok({
        data: [req],
        next_cursor: null,
        summary: {
          ...summary,
          request_count: 1,
          request_histogram: [{ start_ms: 1767225600000, end_ms: 1767312000000, request_count: 1 }],
        },
      });
    }));
    render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);
    const chart = await screen.findByRole('img', { name: 'Requests over time' });
    const bars = chart.querySelectorAll('rect');
    expect(bars).toHaveLength(1);
    expect(Number(bars[0].getAttribute('width'))).toBeLessThanOrEqual(28);
    expect(Number(bars[0].getAttribute('x'))).toBeGreaterThan(400);
  });

  it('applies date, model, key, and status filters to the scoped feed', async () => {
    const calls: string[] = [];
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      calls.push(path);
      if (path.endsWith('/keys')) return { ok: true, status: 200, json: async () => ({ data: [{ id: 'key-1', name: 'Build key', revoked: false, expired: false }] }) } as Response;
      if (path.startsWith(`${base}/requests?`)) return { ok: true, status: 200, json: async () => ({ data: [makeRequest('filtered-attempt', null, 'fast')], next_cursor: null, summary: { ...summary, request_count: 1 } }) } as Response;
      throw new Error(`Unexpected request: ${path}`);
    }));

    const user = userEvent.setup();
    render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast', 'careful']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);
    await screen.findByRole('button', { name: 'Filter requests' });
    await user.click(await screen.findByRole('button', { name: 'Filter requests' }));
    await user.click(await screen.findByRole('menuitem', { name: 'Model', exact: true }));
    fireEvent.click(await screen.findByRole('menuitemradio', { name: 'fast', exact: true }));
    await user.click(await screen.findByRole('button', { name: 'Filter requests' }));
    await user.click(await screen.findByRole('menuitem', { name: 'API key', exact: true }));
    fireEvent.click(await screen.findByRole('menuitemradio', { name: 'Build key', exact: true }));
    await user.click(await screen.findByRole('button', { name: 'Filter requests' }));
    await user.click(await screen.findByRole('menuitem', { name: 'Status', exact: true }));
    fireEvent.click(await screen.findByRole('menuitemradio', { name: 'Completed', exact: true }));
    await user.click(screen.getByRole('button', { name: 'All time' }));
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-09-27' } });
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '2026-09-27' } });

    await waitFor(() => expect(calls.some(path => path.includes('to_ms='))).toBe(true));
    const filteredPath = calls.find(path => path.includes('key_id=key-1') && path.includes('status=confirmed_completed') && path.includes('from_ms=') && path.includes('to_ms='));
    expect(filteredPath).toBeTruthy();
    const query = new URLSearchParams(filteredPath!.split('?')[1]);
    expect(query.get('model_alias')).toBe('fast');
    expect(query.get('key_id')).toBe('key-1');
    expect(query.get('status')).toBe('confirmed_completed');
    expect(query.has('from_ms')).toBe(true);
    expect(query.has('to_ms')).toBe(true);
    expect(query.get('limit')).toBe('100');
  });

  it('does not inject client setup into request investigation', async () => {
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path.endsWith('/keys')) return { ok: true, status: 200, json: async () => ({ data: [{ id: 'key-1', name: 'Slow key', allowed_models: ['slow'], revoked: false, expired: false }] }) } as Response;
      if (path === `${base}/requests?limit=100`) return { ok: true, status: 200, json: async () => ({ data: [], next_cursor: null, summary: { ...summary, request_count: 0, usage_count: 0, prompt_tokens: '0', completion_tokens: '0', timing_count: 0, average_duration_ms: null, unresolved_customer_charge_count: 0, unpriced_request_count: 0, customer_charges: [], usage_by_model: [] } }) } as Response;
      throw new Error(`Unexpected request: ${path}`);
    }));

    render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast', 'slow']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);

    await screen.findByRole('heading', { name: 'No requests yet' });
    expect(screen.queryByText('Niu base URL')).toBeNull();
    expect(screen.queryByText('Investigate gateway requests, outcomes, timing, and cost evidence.')).toBeNull();
    expect(screen.queryByText('Gateway calls, outcomes, and evidence for this workspace.')).toBeNull();
    expect(await screen.findByRole('button', { name: 'Filter requests' })).toBeTruthy();
  });

  it('keeps the overview empty state quiet when Chat is already a primary action', async () => {
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path.endsWith('/keys')) return { ok: true, status: 200, json: async () => ({ data: [] }) } as Response;
      if (path === `${base}/requests?limit=10`) return { ok: true, status: 200, json: async () => ({ data: [], next_cursor: null, summary: { ...summary, request_count: 0, usage_count: 0, prompt_tokens: '0', completion_tokens: '0', timing_count: 0, average_duration_ms: null, unresolved_customer_charge_count: 0, unpriced_request_count: 0, customer_charges: [], usage_by_model: [] } }) } as Response;
      throw new Error(`Unexpected request: ${path}`);
    }));

    render(<MemoryRouter><GatewayActivity compact token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} /></MemoryRouter>);

    expect(await screen.findByRole('heading', { name: 'No requests yet' })).toBeTruthy();
    expect(screen.queryByRole('link', { name: /Open Generations/i })).toBeNull();
  });

  it('keeps detailed breakdown tables on Activity and leaves request investigation separate', async () => {
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path === `${base}/requests?limit=100`) return { ok: true, status: 200, json: async () => ({
        data: [makeRequest('activity-attempt', null, 'fast')], next_cursor: null,
        summary: {...summary, delivery_statuses: [{ http_status: 200, request_count: 2 }]},
      }) } as Response;
      throw new Error(`Unexpected request: ${path}`);
    }));

    const { container } = render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} statisticsOnly /></MemoryRouter>);

    for (const heading of ['Customer charge breakdown', 'Top keys', 'Delivery status', 'Model usage']) {
      expect(await screen.findByRole('heading', { name: heading })).toBeTruthy();
    }
    expect(screen.getByText('Matching requests')).toBeTruthy();
    expect(screen.getByText('24')).toBeTruthy();
    expect(screen.getByText('12')).toBeTruthy();
    expect(container.querySelector('.gateway-task-feed')).toBeNull();
    expect(screen.getByRole('link', {name: 'View billing'}).getAttribute('href')).toBe('/workspaces/default/billing');
    expect(screen.getAllByRole('link', { name: /Investigate requests/i }).map(link => link.getAttribute('href'))).toEqual([
      '/workspaces/default/executions',
      '/workspaces/default/executions',
    ]);
  });

  it('preserves the selected date, model, and status when opening request evidence', async () => {
    window.history.replaceState({}, '', '/workspaces/default/usage?from=2026-09-01&to=2026-09-05&modelAlias=fast&status=confirmed_completed');
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path.endsWith('/keys')) return Response.json({data:[{...knownKeys[0],slug:'build-app'}]});
      if (path.startsWith(`${base}/requests?`)) return { ok: true, status: 200, json: async () => ({ data: [], next_cursor: null, summary }) } as Response;
      throw new Error(`Unexpected request: ${path}`);
    }));

    render(<MemoryRouter initialEntries={['/workspaces/default/usage?from=2026-09-01&to=2026-09-05&modelAlias=fast&status=confirmed_completed']}><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} statisticsOnly /></MemoryRouter>);

    expect(await screen.findByRole('heading', { name: 'Top keys' })).toBeTruthy();
    expect(screen.getByRole('link', { name: 'View requests' }).getAttribute('href')).toBe('/workspaces/default/executions?from=2026-09-01&to=2026-09-05&modelAlias=fast&key=build-app&status=confirmed_completed');
  });

  it('ranks key usage and links the named key to filtered request evidence without displaying its identifier', async () => {
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path.endsWith('/keys')) return Response.json({data:[{...knownKeys[0],slug:'build-app'}]});
      if (path === `${base}/requests?limit=100`) return { ok: true, status: 200, json: async () => ({
        data: [], next_cursor: null, summary: { ...summary, request_count: 2 },
      }) } as Response;
      throw new Error(`Unexpected request: ${path}`);
    }));

    const { container } = render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} statisticsOnly /></MemoryRouter>);

    expect(await screen.findByRole('heading', { name: 'Top keys' })).toBeTruthy();
    expect(screen.getByText('Build app')).toBeTruthy();
    expect(screen.getByText('36 tokens')).toBeTruthy();
    expect(screen.getByText(/2 requests · 2 with reported usage/)).toBeTruthy();
    expect(screen.getAllByRole('link', { name: /View requests/i }).find(link => link.getAttribute('href') === '/workspaces/default/executions?key=build-app')).toBeTruthy();
    expect(container.textContent).not.toContain('key-1');
  });

  it('links each model usage row to matching requests while preserving active workspace filters', async () => {
    window.history.replaceState({}, '', '/workspaces/default/usage?from=2026-09-01&to=2026-09-05&keyId=key-1&status=confirmed_completed');
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path.endsWith('/keys')) return Response.json({data:[{...knownKeys[0],slug:'build-app'}]});
      if (path.startsWith(`${base}/requests?`)) return { ok: true, status: 200, json: async () => ({ data: [], next_cursor: null, summary }) } as Response;
      throw new Error(`Unexpected request: ${path}`);
    }));

    render(<MemoryRouter initialEntries={['/workspaces/default/usage?from=2026-09-01&to=2026-09-05&keyId=key-1&status=confirmed_completed']}><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} statisticsOnly /></MemoryRouter>);

    const modelEvidence = await screen.findByRole('link', { name: 'View requests for fast' });
    expect(modelEvidence.getAttribute('href')).toBe('/workspaces/default/executions?from=2026-09-01&to=2026-09-05&modelAlias=fast&key=build-app&status=confirmed_completed');
  });

  it('keeps API-key token totals unknown when the gateway has no reported usage', async () => {
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path === `${base}/requests?limit=100`) return { ok: true, status: 200, json: async () => ({
        data: [], next_cursor: null,
        summary: { ...summary, request_count: 1, usage_count: 0, prompt_tokens: '0', completion_tokens: '0', usage_by_key: [{
          api_key_id: 'key-unknown', key_name: 'Background sync', request_count: 1, usage_count: 0,
          prompt_tokens: '0', completion_tokens: '0', unknown_usage_count: 1,
        }] },
      }) } as Response;
      throw new Error(`Unexpected request: ${path}`);
    }));

    render(<MemoryRouter><GatewayActivity token="admin-session" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} statisticsOnly /></MemoryRouter>);

    expect(await screen.findByRole('heading', { name: 'Top keys' })).toBeTruthy();
    expect(screen.getAllByText('Unknown').length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText(/1 request · 0 with reported usage · 1 unknown/)).toBeTruthy();
  });

  it.each(['older-request','run-1001'])('opens an older request by %s without changing list totals', async reference => {
    const fetcher=vi.fn(async(input:RequestInfo | URL)=>{
      const path=String(input);
      if (path.endsWith('/requests/older-request')||path.endsWith('/requests/run-1001')) return Response.json({data:{...makeRequest('older-request',null,'slow'),reference:'run-1001'}});
      if (path.endsWith('/payloads')) return Response.json({data:null});
      if (path.endsWith('/keys')) return Response.json({data:knownKeys});
      return Response.json({data:[makeRequest('recent-request',null,'fast')],next_cursor:'next-page',summary:{...summary,request_count:105}});
    });
    vi.stubGlobal('fetch',fetcher);
    render(<MemoryRouter initialEntries={[`/workspaces/project-1/executions#gateway-attempt-${reference}`]}><GatewayActivity token="admin-session" models={['fast','slow']} initialScope={{organizationId:'org-1',projectId:'project-1'}} /><RouteHash/></MemoryRouter>);
    const dialog=await screen.findByRole('dialog');
    expect(dialog.textContent).toContain('slow');
    expect(fetcher.mock.calls.some(([url])=>String(url).endsWith(`/requests/${reference}`))).toBe(true);
    await waitFor(()=>expect(screen.getByLabelText('Selected request URL').textContent).toBe('#gateway-attempt-run-1001'));
    expect(document.getElementById('gateway-attempt-older-request')).toBeNull();
    expect(document.getElementById('gateway-attempt-recent-request')).toBeTruthy();
  });

  it.each(['row', 'button'])('returns keyboard focus to the opening %s after closing request details', async target => {
    vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo | URL)=>Response.json(String(input).includes('/payloads')
      ? {data:null}
      : {data:[makeRequest('keyboard-request',null,'slow')],next_cursor:null,summary:{...summary,request_count:1}})));
    render(<MemoryRouter><GatewayActivity token="admin-session" models={['slow']} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
    const user=userEvent.setup();
    const button = await screen.findByRole('button', {name: 'slow', exact: true});
    const opener = target === 'row' ? button.closest('tr')! : button;
    opener.focus();
    await user.keyboard('{Enter}');
    await screen.findByRole('dialog');
    await user.keyboard('{Escape}');
    await waitFor(()=>expect(document.activeElement).toBe(opener));
  });

  it('highlights the linked request and moves focus into its details', async () => {
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const path = String(input);
      if (path.startsWith(`${base}/requests?`)) {
        return { ok: true, status: 200, json: async () => ({
          data: [makeRequest('attempt-focused', null, 'slow')], next_cursor: null,
          summary: { ...summary, request_count: 1 },
        }) } as Response;
      }
      throw new Error(`Unexpected request: ${path}`);
    }));

    render(<MemoryRouter initialEntries={['/workspaces/project-1/executions?modelAlias=slow#gateway-attempt-attempt-focused']}><GatewayActivity token="admin-session" models={['fast', 'slow']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }} preferredModelAlias="slow" /></MemoryRouter>);

    const dialog = await screen.findByRole('dialog');
    await waitFor(() => expect(document.getElementById('gateway-attempt-attempt-focused')?.classList.contains('is-focused')).toBe(true));
    await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));
  });
});

it('shows owner-funded coverage without presenting missing pricing or zero charges', async () => {
  const funding = {request_count: 2, charged_requests: 0, unresolved_requests: 0, unpriced_requests: 0, not_charged_requests: 0, owner_funded_requests: 2, currency: null, amount_nanos: null};
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => Response.json(String(input).endsWith('/keys') ? {data: []} : {data: [], next_cursor: null, summary: {...summary, owner_funded_request_count: 2, unpriced_request_count: 0, customer_charges: [], charges_by_model: [{...funding, model_alias: 'fast'}], charges_by_key: [{...funding, api_key_id: 'key-1', key_name: 'Personal client'}]}})));
  render(<MemoryRouter><GatewayActivity token="test" models={['fast']} statisticsOnly initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  const totals = await screen.findByRole('region', {name: 'Filtered request totals'});
  await within(totals).findByText('No Niu charge');
  expect(within(totals).getByText(/2 with own API keys/)).toBeTruthy();
  expect(within(totals).getByText(/Provider charges may still apply/)).toBeTruthy();
  const breakdown = screen.getByRole('region', {name: 'Customer charge breakdown'});
  expect(within(breakdown).getByText('No Niu charge')).toBeTruthy();
  expect(within(breakdown).queryByText('No rate')).toBeNull();
  expect(within(breakdown).queryByText('Not charged')).toBeNull();
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', {name: 'Group customer charges'}));
  await user.click(screen.getByRole('menuitemradio', {name: 'API key'}));
  expect(within(breakdown).getByText('Personal client')).toBeTruthy();
  expect(within(breakdown).getByText('2 with own API keys')).toBeTruthy();
});


it('retries a failed content read without closing the selected request', async () => {
  let failed=true;
  const fetcher=vi.fn<typeof fetch>(async input=>{
    const path=String(input);
    if(path.endsWith('/keys')) return Response.json({data:knownKeys});
    if(path.endsWith('/guardrails')) return Response.json({data:null});
    if(path.endsWith('/payloads')) return failed ? Response.json({}, {status:503}) : Response.json({data:null});
    return Response.json({data:[makeRequest('content-retry',null,'retry-model')],next_cursor:null,summary});
  });
  vi.stubGlobal('fetch',fetcher);
  render(<MemoryRouter><GatewayActivity token="test" models={[]} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
  const user=userEvent.setup();
  await user.click(await screen.findByRole('button',{name:'retry-model',exact:true}));
  const sheet=screen.getByRole('dialog');
  expect((await within(sheet).findByRole('alert')).textContent).toContain('Could not load request content');
  failed=false;
  await user.click(within(sheet).getByRole('button',{name:'Retry request content'}));
  expect(await within(sheet).findByText('Request and response bodies were not retained or have expired.')).toBeTruthy();
  expect(within(sheet).queryByRole('alert')).toBeNull();
  expect(screen.getByRole('dialog')).toBe(sheet);
  expect(fetcher.mock.calls.filter(call=>String(call[0]).endsWith('/payloads'))).toHaveLength(2);
});

it.each([undefined, {}, {request:{},response:'Body',content_type:'application/json',complete:true,truncated:false,expires_at:'invalid'}])('treats malformed retained content as a read failure rather than absent data (%j)', async data => {
  vi.stubGlobal('fetch',vi.fn<typeof fetch>(async input=>{
    const path=String(input);
    if(path.endsWith('/keys')) return Response.json({data:knownKeys});
    if(path.endsWith('/guardrails')) return Response.json({data:null});
    if(path.endsWith('/payloads')) return Response.json({data});
    return Response.json({data:[makeRequest('invalid-content',null,'content-model')],next_cursor:null,summary});
  }));
  render(<MemoryRouter><GatewayActivity token="test" models={[]} initialScope={{organizationId:'org-1',projectId:'project-1'}}/></MemoryRouter>);
  const user=userEvent.setup();await user.click(await screen.findByRole('button',{name:'content-model',exact:true}));
  const sheet=screen.getByRole('dialog');
  expect(await within(sheet).findByText('Could not load request content.')).toBeTruthy();
  expect(within(sheet).getByRole('button',{name:'Retry request content'})).toBeTruthy();
  expect(within(sheet).queryByText('Request and response bodies were not retained or have expired.')).toBeNull();
  expect(within(sheet).queryByRole('tab',{name:'Messages'})).toBeNull();
});

it('opens a historical video request with its original workspace/key and omits text-only diagnosis',async()=>{
 const job='44444444-4444-4444-8444-444444444444';
 const key='33333333-3333-4333-8333-333333333333';
 vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo | URL)=>{
  const path=String(input);
  if(path.endsWith(`/requests/${job}`))return Response.json({data:{...makeRequest(job,null,'Saved video'),request_kind:'video',api_key_id:key,key_name:'Video key'}});
  if(path.endsWith('/payloads') || path.endsWith('/guardrails'))return Response.json({data:null});
  if(path.endsWith('/keys'))return Response.json({data:[]});
  return Response.json({data:[],next_cursor:null,summary:{...summary,request_count:0}});
 }));
 render(<MemoryRouter initialEntries={[`/workspaces/demo-workspace/executions#gateway-attempt-${job}`]}><GatewayActivity token="member" models={[]} initialScope={{organizationId:'org-1',projectId:'project-1'}}/></MemoryRouter>);
 const dialog=await screen.findByRole('dialog');
 const link=within(dialog).getByRole('link',{name:'Open video result'});
 const query=new URL(link.getAttribute('href')!,'http://localhost').searchParams;
 expect(query.get('workspace')).toBe('demo-workspace');
 expect(query.get('key')).toBe(key);
 expect(query.get('job')).toBe(job);
 expect(within(dialog).queryByText('Input tokens')).toBeNull();
 expect(within(dialog).queryByText('Finish reason')).toBeNull();
 expect(within(dialog).queryByRole('region',{name:'Request timing'})).toBeNull();
 expect(dialog.textContent).not.toContain(job);
 expect(dialog.textContent).not.toContain(key);
});

 it.each(['usage', 'executions'])('keeps the workspace when starting Chat from empty %s', async section => {
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async () => Response.json({data: [], next_cursor: null, summary: {...summary, request_count: 0, usage_by_model: []}})));
  render(<MemoryRouter initialEntries={[`/workspaces/other-workspace/${section}`]}><GatewayActivity token="test" models={[]} statisticsOnly={section === 'usage'} initialScope={{organizationId: 'org-1', projectId: 'project-1'}} /></MemoryRouter>);
  const link = await screen.findByRole('link', {name: /Open Generations/});
  expect(link.getAttribute('href')).toBe('/generations?new=1&workspace=other-workspace');
});

it.each([true, false])('respects key creation permission in an empty workspace (write=%s)', async canCreateKey => {
 vi.stubGlobal('fetch', vi.fn<typeof fetch>(async () => Response.json({data: [], next_cursor: null, summary: {...summary, request_count: 0}})));
 render(<MemoryRouter initialEntries={['/workspaces/demo/executions']}><GatewayActivity token="member" models={[]} activeKeyCount={0} canCreateKey={canCreateKey} /></MemoryRouter>);
 await screen.findByText('No requests yet');
 const link = screen.queryByRole('link', {name: 'Create API key'});
 if (canCreateKey) expect(link?.getAttribute('href')).toBe('/workspaces/demo/keys/new');
 else expect(link).toBeNull();
});

it('offers filter recovery instead of implying the workspace has never had activity', async () => {
 vi.stubGlobal('fetch', vi.fn<typeof fetch>(async () => Response.json({data: [], next_cursor: null, summary: {...summary, request_count: 0, usage_by_model: [], usage_by_key: []}})));
 render(<MemoryRouter initialEntries={['/workspaces/demo/usage?from=2030-01-01&modelAlias=fast&httpStatus=500&tokens=reasoning']}><RouteQuery /><GatewayActivity token="test" models={[]} statisticsOnly initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
 await screen.findByText('No matching requests');
 expect(screen.queryByRole('link', {name: /Open Generations/})).toBeNull();
 fireEvent.click(screen.getByRole('button', {name:'Clear filters'}));
 await waitFor(() => expect(screen.getByLabelText('Route query').textContent).toBe('?tokens=reasoning'));
 expect(await screen.findByRole('link', {name:/Open Generations/})).toBeTruthy();
});

it('preserves operation scope through pagination and export and removes it without exposing the identifier', async () => {
  const operationId = 'd642d223-641d-4e32-87c8-595db464eefe';
  const calls: string[] = [];
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
    const url = String(input); calls.push(url);
    if (url.endsWith('/keys')) return Response.json({data: []});
    if (url.includes('/requests/export')) return new Response('', {status: 413});
    const params = new URL(url, 'http://localhost').searchParams;
    return Response.json({data: [makeRequest(params.has('after') ? 'second' : 'first', null, 'fast')], next_cursor: params.has('after') ? null : 'next', summary});
  }));
  render(<MemoryRouter initialEntries={[`/workspaces/demo/executions?operationId=${operationId}&modelAlias=fast`]}><GatewayActivity token="test" models={['fast']} initialScope={{organizationId: 'org-1', projectId: 'project-1'}} /></MemoryRouter>);
  const user = userEvent.setup();
  await screen.findByRole('button', {name: 'fast', exact: true});
  expect(document.body.textContent).not.toContain(operationId);
  await user.click(screen.getByRole('button', {name: 'Load older requests'}));
  await waitFor(() => expect(calls.some(url => url.includes(`operation_id=${operationId}`) && url.includes('after=next'))).toBe(true));
  await user.click(screen.getByRole('button', {name: 'Request actions'}));
  await user.click(screen.getByRole('menuitem', {name: 'Export CSV'}));
  await waitFor(() => expect(calls.some(url => url.includes('/requests/export?') && url.includes(`operation_id=${operationId}`))).toBe(true));
  await user.click(screen.getByRole('button', {name: 'Related requestsRemove filter'}));
  await waitFor(() => expect(calls.filter(url => url.includes('/requests?')).at(-1)).not.toContain('operation_id='));
  expect(calls.filter(url => url.includes('/requests?')).at(-1)).toContain('model_alias=fast');
});

it.each([
  ['response_stream_cancelled', 'Response delivery ended before the stream completed. This does not confirm that the Provider stopped processing.'],
  ['upstream_timeout', 'The upstream request exceeded its deadline.'],
])('explains %s without inferring nonexecution from delivered HTTP 200', async (kind, description) => {
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
    const path = String(input);
    if (path.endsWith('/keys')) return Response.json({ data: [] });
    if (path.includes('/payload') || path.endsWith('/guardrails')) return Response.json({ data: null });
    return Response.json({ data: [{ ...makeRequest('interrupted', null, 'fast'), execution: 'may_have_executed', usage_confidence: 'unknown', prompt_tokens: null, completion_tokens: null,
      customer_charge_status: 'unknown', failure: { kind, upstream_http_status: null }, timing: { http_status: 200, total_ms: 1200, complete: false } }], next_cursor: null, summary });
  }));
  render(<MemoryRouter><GatewayActivity token="test" models={['fast']} initialScope={{ organizationId: 'org-1', projectId: 'project-1' }}/></MemoryRouter>);
  await userEvent.click(await screen.findByRole('button', { name: 'fast', exact: true }));
  const dialog = await screen.findByRole('dialog', { name: 'Request details' });
  expect(within(dialog).getByText(description)).toBeTruthy();
  expect(within(dialog).getByText('200')).toBeTruthy();
  expect(within(dialog).getByText('Unresolved')).toBeTruthy();
  expect(within(dialog).queryByText('Not charged')).toBeNull();
  expect(within(dialog).queryByText(/before sending response headers/)).toBeNull();
  expect(within(dialog).queryByText(/Provider \d+/)).toBeNull();
});

it('opens an exact capacity contributor independently of the current key list without changing its URL',async()=>{
 const calls:string[]=[];vi.stubGlobal('fetch',vi.fn(async input=>{
  const path=String(input);calls.push(path);
  if(path===`${base}/requests/old-key-attempt`)return Response.json({data:{...makeRequest('old-key-attempt',null,'fast'),key_name:'Previous secret'}});
  if(path.endsWith('/keys'))return Response.json({data:[]});
  return Response.json({error:{message:'List unavailable'}},{status:503});
 }));
 const closed=vi.fn(),user=userEvent.setup();
 render(<MemoryRouter initialEntries={['/workspaces/demo/keys/current-key']}><RouteHash/><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}} compact preferredKeyId="current-key" externalRequest={{attemptId:'old-key-attempt',nonce:1,opener:null}} onExternalRequestClose={closed}/></MemoryRouter>);
 const dialog=await screen.findByRole('dialog');
 expect(within(dialog).getByText('Previous secret')).toBeTruthy();
 expect(screen.getByLabelText('Selected request URL').textContent).toBe('');
 expect(calls).toContain(`${base}/requests/old-key-attempt`);
 await user.keyboard('{Escape}');
 await waitFor(()=>expect(closed).toHaveBeenCalledOnce());
});

it.each(['keyId=key-1','key=build-app'])('resolves a key bookmark %s without broadening its scope',async(query)=>{
 const calls:string[]=[];
 vi.stubGlobal('fetch',vi.fn(async(input)=>{const path=String(input);calls.push(path);
 if(path.endsWith('/keys'))return Response.json({data:[{...knownKeys[0],slug:'build-app'}]});
 if(path.includes('/payload'))return new Response('{}',{status:404});
 if(path.endsWith('/guardrails'))return Response.json({data:[]});
 return Response.json({data:[makeRequest('linked',null,'fast')],next_cursor:null,summary});}));
 render(<MemoryRouter initialEntries={[`/workspaces/demo/executions?${query}&from=2026-09-01#gateway-attempt-linked`]}><GatewayActivity token="test" models={['fast']} initialScope={{organizationId:'org-1',projectId:'project-1'}}/><RouteQuery/><RouteHash/></MemoryRouter>);
 await screen.findByRole('dialog',{name:'Request details'});
 await waitFor(()=>expect(new URLSearchParams(screen.getByLabelText('Route query').textContent??'').get('key')).toBe('build-app'));
 expect(screen.getByLabelText('Route query').textContent).not.toContain('keyId');
 expect(screen.getByLabelText('Route query').textContent).toContain('from=2026-09-01');
 expect(screen.getByLabelText('Selected request URL').textContent).toBe('#gateway-attempt-linked');
 const reads=calls.filter(path=>path.includes('/requests?'));expect(reads.length).toBeGreaterThan(0);
 expect(reads.every(path=>new URL(path,'https://example.test').searchParams.get('key_id')==='key-1')).toBe(true);
});
it('does not load unfiltered requests for an unavailable key slug',async()=>{
 const calls:string[]=[];vi.stubGlobal('fetch',vi.fn(async(input)=>{calls.push(String(input));return Response.json({data:knownKeys});}));
 render(<MemoryRouter initialEntries={['/workspaces/demo/executions?key=missing']}><GatewayActivity token="test" models={[]} initialScope={{organizationId:'org-1',projectId:'project-1'}}/></MemoryRouter>);
 await screen.findByText('The requested API key is unavailable or you no longer have access. Choose another key or clear the filter.');
 expect(calls.some(path=>path.includes('/requests'))).toBe(false);
 await userEvent.click(screen.getByRole('button',{name:'Try again'}));
 await waitFor(()=>expect(calls.filter(path=>path.endsWith('/keys'))).toHaveLength(2));
 expect(calls.some(path=>path.includes('/requests'))).toBe(false);
});

it('keeps aggregate key usage visible when its public link cannot be resolved',async()=>{
 vi.stubGlobal('fetch',vi.fn(async(input)=>String(input).endsWith('/keys') ? Response.json({error:{message:'Unavailable'}},{status:503}) : Response.json({data:[],next_cursor:null,summary})));
 render(<MemoryRouter><GatewayActivity token="test" models={['fast']} statisticsOnly initialScope={{organizationId:'org-1',projectId:'project-1'}}/></MemoryRouter>);
 await screen.findByText('36 tokens');
 expect(screen.getByText('Build app')).toBeTruthy();
 expect(screen.getByText('Key link unavailable')).toBeTruthy();
 expect(screen.queryByRole('link',{name:'View requests',exact:true})).toBeNull();
});

it('explains Niu charges clearly on Overview for mixed own-key and pending requests', async () => {
 vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => Response.json(
  String(input).endsWith('/keys')
   ? { data: [] }
   : {
     data: [],
     next_cursor: null,
     summary: {
      ...summary,
      request_count: 68,
      unresolved_customer_charge_count: 12,
      unpriced_request_count: 0,
      owner_funded_request_count: 49,
      customer_charges: [{ currency: 'USD', amount_nanos: '0', charged_requests: 7 }],
     },
    },
 )));
 render(
  <MemoryRouter initialEntries={['/workspaces/default']}>
   <GatewayActivity
    compact
    workspaceRoute="/workspaces/default"
    token="test"
    models={['fast']}
    initialScope={{ organizationId: 'org-1', projectId: 'project-1' }}
   />
  </MemoryRouter>,
 );
 const totals = await screen.findByRole('region', { name: 'Workspace request totals' });
 expect(within(totals).getByText('Niu charges')).toBeTruthy();
 expect(await within(totals).findByText('Pending settlement')).toBeTruthy();
 expect(within(totals).queryByText('$0.00')).toBeNull();
 expect(within(totals).queryByText('Unresolved')).toBeNull();
 expect(within(totals).getByText('12 requests awaiting settlement')).toBeTruthy();
 expect(within(totals).getByRole('link', { name: 'Inspect' }).getAttribute('href')).toBe('/workspaces/default/executions?status=may_have_executed');
 expect(within(totals).getByText('49 with own API keys (not billed by Niu; Provider charges may still apply)')).toBeTruthy();

 const user = userEvent.setup();
 const helpTrigger = within(totals).getByRole('button', { name: 'About Niu charges' });
 await user.click(helpTrigger);
 const helpDialog = await screen.findByText('How Niu charges work');
 expect(helpDialog).toBeTruthy();
 expect(screen.getByText('Totals show only settled charges billed through Niu.')).toBeTruthy();
 expect(screen.getByRole('link', { name: 'Inspect pending requests' }).getAttribute('href')).toBe('/workspaces/default/executions?status=may_have_executed');
 expect(screen.getByRole('link', { name: 'Charge breakdown' }).getAttribute('href')).toBe('/workspaces/default/usage#charge-breakdown-title');
 expect(screen.getByRole('link', { name: 'Billing and rates' }).getAttribute('href')).toBe('/workspaces/default/billing');
 await user.keyboard('{Escape}');
 expect(document.activeElement).toBe(helpTrigger);
});

it('shows settled Niu charges alongside unpriced and pending action links and hides billing links in internal mode', async () => {
 vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => Response.json(
  String(input).endsWith('/keys')
   ? { data: [] }
   : {
     data: [],
     next_cursor: null,
     summary: {
      ...summary,
      request_count: 15,
      unresolved_customer_charge_count: 3,
      unpriced_request_count: 2,
      owner_funded_request_count: 0,
      customer_charges: [{ currency: 'USD', amount_nanos: '12450000000', charged_requests: 10 }],
     },
    },
 )));
 const view = render(
  <MemoryRouter initialEntries={['/workspaces/default']}>
   <GatewayActivity
    compact
    workspaceRoute="/workspaces/default"
    token="test"
    models={['fast']}
    initialScope={{ organizationId: 'org-1', projectId: 'project-1' }}
   />
  </MemoryRouter>,
 );
 const totals = await screen.findByRole('region', { name: 'Workspace request totals' });
 await within(totals).findByText('$12.45');
 expect(within(totals).getByText('3 requests awaiting settlement')).toBeTruthy();
 expect(within(totals).getByRole('link', { name: 'Inspect' }).getAttribute('href')).toBe('/workspaces/default/executions?status=may_have_executed');
 expect(within(totals).getByText('2 requests without a customer rate')).toBeTruthy();
 expect(within(totals).getByRole('link', { name: 'Review rates' }).getAttribute('href')).toBe('/workspaces/default/billing?tab=rates');

 view.rerender(
  <MemoryRouter initialEntries={['/workspaces/default']}>
   <GatewayActivity
    compact
    hideBillingLink
    workspaceRoute="/workspaces/default"
    token="test"
    models={['fast']}
    initialScope={{ organizationId: 'org-1', projectId: 'project-1' }}
   />
  </MemoryRouter>,
 );
 expect(within(totals).queryByRole('link', { name: 'Review rates' })).toBeNull();
 expect(within(totals).getByRole('link', { name: 'View breakdown' }).getAttribute('href')).toBe('/workspaces/default/usage#charge-breakdown-title');
});

it('localizes Niu charge summary, breakdown states, and request charge hints cleanly in zh-CN', async () => {
 saveLocale('zh-CN');
 try {
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => {
   const path = String(input);
   if (path.endsWith('/keys')) return Response.json({ data: [] });
   if (path.endsWith('/guardrails') || path.includes('/payloads')) return Response.json({ data: null });
   return Response.json({
    data: [
     {
      ...makeRequest('pending-1', null, 'fast', null, { customer_charge_currency: null, customer_charge_nanos: null, customer_charge_status: 'pending' }),
      execution: 'may_have_executed',
     },
     {
      ...makeRequest('own-key-1', null, 'slow', null, { customer_charge_currency: null, customer_charge_nanos: null, customer_charge_status: 'owner_funded' }),
     },
    ],
    next_cursor: null,
    summary: {
     ...summary,
     request_count: 68,
     unresolved_customer_charge_count: 12,
     unpriced_request_count: 0,
     owner_funded_request_count: 49,
     customer_charges: [{ currency: 'USD', amount_nanos: '0', charged_requests: 7 }],
    },
   });
  }));
  render(
   <MemoryRouter initialEntries={['/workspaces/default']}>
    <GatewayActivity
     compact
     workspaceRoute="/workspaces/default"
     token="test"
     models={['fast', 'slow']}
     initialScope={{ organizationId: 'org-1', projectId: 'project-1' }}
    />
   </MemoryRouter>,
  );
  const totals = await screen.findByRole('region', { name: '工作空间请求合计' });
  expect(within(totals).getByText('Niu 费用')).toBeTruthy();
  expect(await within(totals).findByText('待结算')).toBeTruthy();
  expect(within(totals).getByText('12 个请求待结算')).toBeTruthy();
  expect(within(totals).getByRole('link', { name: '查看请求' }).getAttribute('href')).toBe('/workspaces/default/executions?status=may_have_executed');
  expect(within(totals).getByText('49 个请求使用自有 API 密钥（不经 Niu 扣费，Provider 仍可能计费）')).toBeTruthy();
  expect(within(totals).queryByText(/未核定/)).toBeNull();

  const user = userEvent.setup();
  await user.click(within(totals).getByRole('button', { name: '了解 Niu 费用' }));
  expect(await screen.findByText('Niu 费用说明')).toBeTruthy();
  expect(screen.getByRole('link', { name: '查看待结算请求' })).toBeTruthy();
  await user.keyboard('{Escape}');

  await user.click(await screen.findByRole('button', { name: 'fast', exact: true }));
  const pendingDialog = await screen.findByRole('dialog', { name: '请求详情' });
  expect(within(pendingDialog).getByText('待结算')).toBeTruthy();
  expect(within(pendingDialog).getByText('结果或用量尚未确认，暂未结算也不记为零费用。')).toBeTruthy();
  await user.keyboard('{Escape}');

  await user.click(await screen.findByRole('button', { name: 'slow', exact: true }));
  const ownKeyDialog = await screen.findByRole('dialog', { name: '请求详情' });
  const charge = within(ownKeyDialog).getByText('无 Niu 扣费').parentElement!;
  expect(charge.querySelector('small')).toBeNull();
 } finally {
  saveLocale('en');
 }
});

it('shows No rate set headline when unpriced platform requests exist without settled or pending charges', async () => {
 vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => Response.json(
  String(input).endsWith('/keys')
   ? { data: [] }
   : {
     data: [],
     next_cursor: null,
     summary: {
      ...summary,
      request_count: 4,
      unresolved_customer_charge_count: 0,
      unpriced_request_count: 4,
      owner_funded_request_count: 0,
      customer_charges: [],
     },
    },
 )));
 render(
  <MemoryRouter initialEntries={['/workspaces/default']}>
   <GatewayActivity
    compact
    workspaceRoute="/workspaces/default"
    token="test"
    models={['fast']}
    initialScope={{ organizationId: 'org-1', projectId: 'project-1' }}
   />
  </MemoryRouter>,
 );
 const totals = await screen.findByRole('region', { name: 'Workspace request totals' });
 await within(totals).findByText('No rate set');
 expect(within(totals).getByText('4 requests without a customer rate')).toBeTruthy();
 expect(within(totals).getByRole('link', { name: 'Review rates' }).getAttribute('href')).toBe('/workspaces/default/billing?tab=rates');
});

it('preserves settled $0.00 customer charges when no unresolved, unpriced, or own-key exceptions remain', async () => {
 vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => Response.json(String(input).endsWith('/keys')
  ? {data: []}
  : {
      data: [],
      next_cursor: null,
      summary: {
        ...summary,
        request_count: 7,
        owner_funded_request_count: 0,
        unresolved_customer_charge_count: 0,
        unpriced_request_count: 0,
        customer_charges: [{ currency: 'USD', amount_nanos: '0', charged_requests: 7 }],
        charges_by_model: [
          { model_alias: 'free-model', request_count: 7, charged_requests: 7, unresolved_requests: 0, unpriced_requests: 0, not_charged_requests: 0, owner_funded_requests: 0, currency: 'USD', amount_nanos: '0' },
        ],
        charges_by_key: [],
      },
    })));
 render(<MemoryRouter><GatewayActivity token="test" models={['free-model']} statisticsOnly initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
 const totals = await screen.findByRole('region', {name: 'Filtered request totals'});
 await within(totals).findByText('$0.00');
 expect(within(totals).queryByText('No Niu charge')).toBeNull();
 const chargeModelLink = screen.getByRole('link', { name: 'View charge requests for free-model' });
 expect(chargeModelLink.className).not.toContain('text-primary');
});

it('renders request row model buttons with neutral foreground styling and medium weight instead of primary accent', async () => {
 vi.stubGlobal('fetch', vi.fn<typeof fetch>(async input => String(input).endsWith('/keys')
  ? Response.json({data: []})
  : Response.json({data: [makeRequest('row-1', null, 'openai/gpt-4o')], next_cursor: null, summary})));
 render(<MemoryRouter><GatewayActivity token="test" models={['openai/gpt-4o']} initialScope={{organizationId:'org-1',projectId:'project-1'}} /></MemoryRouter>);
 const modelButton = await screen.findByRole('button', { name: /GPT-4o|gpt-4o/i });
 expect(modelButton.className).toContain('text-foreground');
 expect(modelButton.className).toContain('font-medium');
 expect(modelButton.className).not.toContain('text-primary');
});
