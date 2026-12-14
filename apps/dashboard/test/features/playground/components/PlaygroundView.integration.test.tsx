import { SidebarProvider } from '@/components/ui/sidebar';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Link, Route, Routes, createMemoryRouter, RouterProvider, useParams, useLocation } from 'react-router';
import SessionView from '../../../../app/features/playground/components/PlaygroundView';

import GenerationsLayout from '@/features/generations/GenerationsLayout';
import { createContext, useContext, useState, type ComponentProps, type ReactNode } from 'react';
const MemoryRouterChildrenContext = createContext<ReactNode>(null);
function MemoryRouterOutlet() { return <>{useContext(MemoryRouterChildrenContext)}</>; }
function MemoryRouter({ initialEntries, children }: { initialEntries?: string[]; children: ReactNode }) {
  const [router] = useState(() => createMemoryRouter([{ path: '*', element: <MemoryRouterOutlet /> }], { initialEntries }));
  return <MemoryRouterChildrenContext.Provider value={children}><RouterProvider router={router} /></MemoryRouterChildrenContext.Provider>;
}
function PlaygroundView(props: ComponentProps<typeof SessionView>) { return <GenerationsLayout><SessionView {...props} /></GenerationsLayout>; }

vi.mock('../../../../app/shell/dashboard-context', () => ({
  canManagePlatform: () => false,
  useDashboardContext: () => ({
    chatKeys: [],
    models: [{id:'fast',billing_source:'own_api_key'}, {id:'strong',billing_source:'niu_credits'}],
    workspace: { id: 'workspace-a', name: 'Workspace A', organization_id: 'org-a', organization_name: 'Org A' },
    workspaces: [
      { id: 'workspace-a', name: 'Workspace A', organization_id: 'org-a', organization_name: 'Org A' },
      { id: 'workspace-b', name: 'Workspace B', organization_id: 'org-a', organization_name: 'Org A' },
    ],
  }),
}));

const scope = { organizationId: 'org-a', workspaceId: 'workspace-a', workspaceName: 'Workspace A' };

function jsonResponse(body: unknown, headers: HeadersInit = {}) {
  return new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json', ...Object.fromEntries(new Headers(headers)) } });
}

function streamResponse(model: string, completion: number, attemptId: string, finishReason: string | null = 'stop') {
  const encoder = new TextEncoder();
  const chunks = [
    { choices: [{ delta: { content: `**${model}** ` } }] },
    { choices: [{ delta: { content: 'response' }, finish_reason: finishReason }] },
    { choices: [], usage: { prompt_tokens: 40, completion_tokens: completion, total_tokens: 40 + completion } },
  ];
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const chunk of chunks) controller.enqueue(encoder.encode(`data: ${JSON.stringify(chunk)}\n\n`));
      controller.enqueue(encoder.encode('data: [DONE]\n\n'));
      controller.close();
    },
  });
  return new Response(body, { headers: { 'content-type': 'text/event-stream', 'x-niu-attempt-id': attemptId } });
}

async function setWorkspaceKey(_user: ReturnType<typeof userEvent.setup>) {
  await screen.findByRole('button', { name: 'API key: Default' });
}

async function addComparisonModel(user: ReturnType<typeof userEvent.setup>, model = 'strong') {
  await screen.findByRole('button', { name: 'Edit comparison models (1 selected)' });
  await user.click(screen.getByRole('button', { name: 'Choose models', exact: true }));
  await user.click(await screen.findByRole('button', { name: new RegExp(model) }));
  await user.click(screen.getByRole('button', { name: 'Close dialog', exact: true }));
  await screen.findByRole('button', { name: 'Edit comparison models (2 selected)' });
}

function renderPlayground(models = ['fast', 'strong', 'balanced', 'unused', 'spare']) {
  return render(<SidebarProvider><MemoryRouter initialEntries={['/workspaces/workspace-a/playground']}>
    <Routes><Route path="/workspaces/:workspace/playground" element={<PlaygroundView token="admin-session" models={models} initialScope={scope} />} /><Route path="/generations/:session?" element={<PlaygroundView token="admin-session" models={models} initialScope={scope} />} /></Routes>
  </MemoryRouter></SidebarProvider>);
}

const serverChats = new Map<string, unknown>();
type MockUnsentDraft = {
  id: string;
  session_id: string | null;
  payload: Record<string, unknown>;
  revision: number;
  created_at: string;
  updated_at: string;
  expires_at: string;
};
const serverDrafts = new Map<string, MockUnsentDraft>();
let mockDraftClock = 1_797_300_000_000;

function makeMockDraft(id: string, payload: Record<string, unknown>, revision = 1): MockUnsentDraft {
  mockDraftClock += 1000;
  const iso = new Date(mockDraftClock).toISOString();
  return {
    id,
    session_id: typeof payload.sessionId === 'string' ? payload.sessionId : null,
    payload,
    revision,
    created_at: iso,
    updated_at: iso,
    expires_at: new Date(mockDraftClock + 30 * 86_400_000).toISOString(),
  };
}

function stubChatFetch(fallback: ReturnType<typeof vi.fn>) {
  vi.stubGlobal('fetch', vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    const method = init?.method ?? 'GET';
    if (url.endsWith('/chats/drafts')) {
      const drafts = [...serverDrafts.values()].sort(
        (a, b) => Date.parse(b.updated_at) - Date.parse(a.updated_at),
      );
      return Promise.resolve(jsonResponse({ data: { drafts } }));
    }
    const itemMatch = /\/chats\/drafts\/([^?]+)(?:\?expected_revision=(\d+))?$/.exec(url);
    if (itemMatch) {
      const draftId = decodeURIComponent(itemMatch[1]);
      const expectedQuery = itemMatch[2] ? Number(itemMatch[2]) : null;
      if (method === 'PUT') {
        const body = JSON.parse(String(init?.body ?? '{}')) as {
          expected_revision: number;
          payload: Record<string, unknown>;
        };
        const existing = serverDrafts.get(draftId);
        if (body.expected_revision === 0 && existing) {
          return Promise.resolve(new Response(null, { status: 409 }));
        }
        if (body.expected_revision > 0 && (!existing || existing.revision !== body.expected_revision)) {
          return Promise.resolve(new Response(null, { status: 409 }));
        }
        const saved = makeMockDraft(draftId, body.payload, (existing?.revision ?? 0) + 1);
        serverDrafts.set(draftId, saved);
        return Promise.resolve(jsonResponse({ data: { draft: saved, draft_count: serverDrafts.size } }));
      }
      if (method === 'DELETE') {
        const existing = serverDrafts.get(draftId);
        if (existing && expectedQuery !== null && existing.revision !== expectedQuery) {
          return Promise.resolve(new Response(null, { status: 409 }));
        }
        serverDrafts.delete(draftId);
        return Promise.resolve(jsonResponse({ data: { deleted: true, draft_count: serverDrafts.size } }));
      }
    }
    return fallback(input, init);
  }));
}

function stubFetch(fallback: ReturnType<typeof vi.fn>) {
  stubChatFetch( vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.includes('/chats')) {
      if (init?.method === 'DELETE') { serverChats.delete(url); return Promise.resolve(new Response(null, { status: 204 })); }
      if (init?.method === 'PUT') { serverChats.set(url, JSON.parse(String(init.body))); return Promise.resolve(jsonResponse({ saved: true })); }
      if (!url.endsWith('/chats')) {
        const saved = serverChats.get(url);
        return Promise.resolve(saved ? jsonResponse({data:saved}) : new Response(null,{status:404}));
      }
      return Promise.resolve(jsonResponse({ data: [...serverChats.entries()].filter(([key]) => key.startsWith(url + '/')).map(([, value]) => value) }));
    }
    return fallback(input, init);
  }));
}

beforeEach(() => { localStorage.clear(); serverChats.clear(); serverDrafts.clear(); vi.stubGlobal('crypto', webcrypto); });

describe('Global Chat', () => {
  it('guides a user with no active keys to creation while preserving the draft return path', async () => {
    stubFetch(vi.fn(async () => jsonResponse({data:[]})));
    function Target() { const location=useLocation(); return <output data-testid="key-handoff">{JSON.stringify(location.state)}</output>; }
    const user=userEvent.setup();
    render(<SidebarProvider><MemoryRouter initialEntries={['/generations/chat-42?workspace=workspace-a']}><Routes>
      <Route path="/generations/:session" element={<PlaygroundView token="admin-session" models={['fast']} initialScope={scope}/>}/>
      <Route path="/workspaces/:workspace/keys" element={<Target/>}/>
    </Routes></MemoryRouter></SidebarProvider>);
    const prompt=await screen.findByLabelText('Prompt for all selected models');
    await waitFor(()=>expect(prompt).toHaveProperty('disabled',true));
    expect(screen.getByRole('button',{name:'Send to 1 model'})).toHaveProperty('disabled',true);
    expect(await screen.findByText('Create an API key to start using models in this workspace.')).toBeTruthy();
    expect(screen.queryByLabelText('Key secret')).toBeNull();
    await user.click(screen.getByRole('button',{name:'Create API key'}));
    await user.click(within(await screen.findByRole('dialog')).getByRole('button', {name: 'Custom key'}));
    expect(JSON.parse((await screen.findByTestId('key-handoff')).textContent!)).toEqual({createKey:true,returnTo:'/generations/chat-42?workspace=workspace-a'});
  });
  it('enables message entry only after explicit key creation', async () => {
    let created = false;
    stubFetch(vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith('/keys') && init?.method === 'POST') {
        created = true;
        return jsonResponse({ id: 'key-auto', token: 'niu_auto_secret', allowed_models: ['*'], key: { id: 'key-auto', slug: 'playground', name: 'Playground', allowed_models: ['*'], invocation_allowed: true, revoked: false, expired: false } });
      }
      if (url.endsWith('/keys')) {
        return jsonResponse({ data: created ? [{ id: 'key-auto', slug: 'playground', name: 'Playground', allowed_models: ['*'], revoked: false, expired: false }] : [] });
      }
      if (url === '/v1/chat/completions') {
        return streamResponse('fast', 12, 'att-auto-1');
      }
      if (url.includes('/requests/att-auto-1')) {
        return jsonResponse({ data: { attempt_id: 'att-auto-1', customer_charge_status: 'owner_funded', customer_charge_nanos: null, customer_charge_currency: null } });
      }
      return jsonResponse({ data: [] });
    }));
    const user = userEvent.setup();
    renderPlayground(['fast']);
    const prompt = await screen.findByLabelText('Prompt for all selected models');
    expect(prompt).toHaveProperty('disabled', true);
    expect(screen.queryByRole('button', { name: 'Auto-create key' })).toBeNull();
    await user.click(await screen.findByRole('button', { name: 'Create API key' }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: 'Auto-create key' }));
    await waitFor(() => expect(prompt).toHaveProperty('disabled', false));
    await user.type(prompt, 'Hello with a key');
    await user.click(screen.getByRole('button', { name: 'Send to 1 model' }));
    expect(await screen.findByText(/response/)).toBeTruthy();
    expect(await screen.findByRole('button', { name: 'API key: Playground' })).toBeTruthy();
  });
  it('consumes new-generation intent and restores an unsent server draft after remount', async () => {
    stubFetch(vi.fn(async () => jsonResponse({data:[]})));
    function LocationProbe() { const location=useLocation(); return <output data-testid="draft-location">{location.pathname+location.search}</output>; }
    function mount(url:string) { return render(<SidebarProvider><MemoryRouter initialEntries={[url]}><LocationProbe/><PlaygroundView token="admin-session" models={['fast']} initialScope={scope}/></MemoryRouter></SidebarProvider>); }
    const first=mount('/generations?new=1&workspace=workspace-a');
    await waitFor(()=>expect(screen.getByTestId('draft-location').textContent).toBe('/generations?workspace=workspace-a'));
    await userEvent.type(screen.getByLabelText('Prompt for all selected models'),'Keep my unsent work');
    await waitFor(()=>expect([...serverDrafts.values()].some(draft=>(draft.payload as {prompt:string})?.prompt==='Keep my unsent work')).toBe(true));
    first.unmount();
    mount('/generations?workspace=workspace-a');
    await waitFor(()=>expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).value).toBe('Keep my unsent work'));
    expect(vi.mocked(fetch).mock.calls.some(([path])=>String(path).includes('/v1/chat/completions'))).toBe(false);
  });
  it('opens Video via a distinct mode switch link without offering it as a prompt filter tab', async () => {
    stubFetch(vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith('/keys')) return jsonResponse({data:[{id:'key-video',slug:'video-key',name:'Video key',allowed_models:['*'],revoked:false,expired:false}]});
      if (url === '/v1/video/models') return jsonResponse({data:[{id:'video/fast'}]});
      return jsonResponse({data:[]});
    }));
    render(<SidebarProvider><MemoryRouter initialEntries={['/generations?new=1']}>
      <PlaygroundView token="admin-session" models={['fast']} initialScope={scope}/>
    </MemoryRouter></SidebarProvider>);
    const videoLink = await screen.findByRole('link', {name:'Video',exact:true});
    expect(videoLink.getAttribute('href')).toContain('new=video');
    expect(videoLink.getAttribute('href')).toContain('key=video-key');
    expect(screen.queryByRole('tab', {name:'Video'})).toBeNull();
    expect(screen.queryByRole('button', {name:/Video generation/})).toBeNull();
    await userEvent.click(videoLink);
    expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).value).toBe('');
    expect(vi.mocked(fetch).mock.calls.some(([path])=>String(path).includes('/v1/chat/completions'))).toBe(false);
  });

  it('keeps Chat-to-Video switcher visible and links to the discovered video key slug when workspace splits text-only and video keys', async () => {
    stubFetch(vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const headers = new Headers(init?.headers);
      if (url.endsWith('/keys')) {
        return jsonResponse({
          data: [
            { id: 'key-text', slug: 'text-only', name: 'Text only', allowed_models: ['fast'], revoked: false, expired: false },
            { id: 'key-video', slug: 'video-studio', name: 'Video studio', allowed_models: ['seedance/2.0'], revoked: false, expired: false },
          ],
        });
      }
      if (url === '/v1/video/models') {
        const keyHeader = headers.get('x-niu-key-id');
        return jsonResponse({ data: keyHeader === 'key-video' ? [{ id: 'seedance/2.0' }] : [] });
      }
      return jsonResponse({ data: [] });
    }));
    render(<SidebarProvider><MemoryRouter initialEntries={['/generations?new=1&key=text-only']}>
      <PlaygroundView token="admin-session" models={['fast']} initialScope={scope}/>
    </MemoryRouter></SidebarProvider>);
    await screen.findByRole('button', { name: 'API key: Text only' });
    const videoLink = await screen.findByRole('link', { name: 'Video', exact: true });
    expect(videoLink.getAttribute('href')).toContain('new=video');
    expect(videoLink.getAttribute('href')).toContain('key=video-studio');
    expect(videoLink.getAttribute('href')).not.toContain('key=text-only');
  });
  it.each(['older', 'missing'])('opens only the explicitly requested saved session: %s', async requested => {
    for (const [id, prompt, createdAt] of [['latest', 'Latest conversation', 2], ['older', 'Requested conversation', 1]] as const) {
      serverChats.set(`/api/v1/workspaces/workspace-a/chats/${id}`, {
        id, prompt, createdAt, results: [],
      });
    }
    stubFetch(vi.fn(async () => jsonResponse({data:[]})));
    render(<SidebarProvider><MemoryRouter initialEntries={[`/generations?session=${requested}`]}>
      <PlaygroundView token="admin-session" models={['fast']} initialScope={scope}/>
    </MemoryRouter></SidebarProvider>);
    if (requested === 'older') {
      await screen.findByRole('heading', {name:'Requested conversation', level:1});
    } else {
      await screen.findByText('This session is unavailable or you no longer have access.');
      expect(screen.queryByRole('heading', {name:'Requested conversation', level:1})).toBeNull();
    }
    expect(screen.queryByRole('heading', {name:'Latest conversation', level:1})).toBeNull();
  });
  it('does not reset comparison models when opening global Settings',async()=>{
    stubFetch(vi.fn(async()=>jsonResponse({data:[]})));
    const user=userEvent.setup();
    render(<SidebarProvider><MemoryRouter initialEntries={['/chat?model=fast&new=1']}>
      <Link to="/chat?model=fast&new=1&settings=appearance">Open global Settings</Link>
      <PlaygroundView token="admin-session" models={['fast','other']} initialScope={scope}/>
    </MemoryRouter></SidebarProvider>);
    await screen.findByRole('button',{name:'Edit comparison models (1 selected)'});
    await user.click(screen.getByRole('button',{name:'Choose models',exact:true}));
    await user.click(screen.getByRole('button',{name:'other',exact:true}));
    await user.click(screen.getByRole('button',{name:'Close dialog',exact:true}));
    expect(screen.getByRole('button',{name:'Edit comparison models (2 selected)'})).toBeTruthy();
    await user.click(screen.getByRole('link',{name:'Open global Settings'}));
    expect(screen.getByRole('button',{name:'Edit comparison models (2 selected)'})).toBeTruthy();
  });
  it('caps comparison selection at four while allowing replacement of a selected model', async () => {
    stubFetch(vi.fn(async () => jsonResponse({data:[]})));
    const user = userEvent.setup();
    renderPlayground();
    await addComparisonModel(user);
    await user.click(screen.getByRole('button', {name:'Choose models',exact:true}));
    const dialog = screen.getByRole('dialog', {name:'Choose models'});
    expect(within(dialog).getByText('2 of 4 selected')).toBeTruthy();
    await user.click(within(dialog).getByRole('button', {name:'balanced',exact:true}));
    await user.click(within(dialog).getByRole('button', {name:'unused',exact:true}));
    expect(within(dialog).getByText('4 of 4 selected')).toBeTruthy();
    expect((within(dialog).getByRole('button', {name:'spare',exact:true}) as HTMLButtonElement).disabled).toBe(true);
    await user.click(within(dialog).getByRole('button', {name:'Remove strong',exact:true}));
    expect(within(dialog).getByText('3 of 4 selected')).toBeTruthy();
    expect((within(dialog).getByRole('button', {name:'spare',exact:true}) as HTMLButtonElement).disabled).toBe(false);
    await user.click(within(dialog).getByRole('button', {name:'spare',exact:true}));
    await user.type(within(dialog).getByLabelText('Search models'), 'spa');
    expect(within(dialog).getByRole('button', {name:'spare',exact:true})).toBeTruthy();
    await user.click(within(dialog).getByRole('button', {name:'Clear search',exact:true}));
    await user.click(within(dialog).getByRole('button', {name:'Done',exact:true}));
    expect(screen.queryByRole('dialog', {name:'Choose models'})).toBeNull();
    expect(screen.getByRole('button', {name:'Edit comparison models (4 selected)'})).toBeTruthy();
  });
  it('returns focus to the archive button after archived chats closes', async () => {
    stubFetch(vi.fn(async () => jsonResponse({ data: [] })));
    const user = userEvent.setup();
    renderPlayground();
    await user.click(screen.getByRole('button', { name: 'Archived sessions', exact: true }));
    const dialog = screen.getByRole('dialog', { name: 'Archived sessions' });
    await user.click(within(dialog).getByRole('button', { name: 'Close', exact: true }));
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Archived sessions', exact: true })));
    expect(screen.queryByRole('dialog', { name: 'Archived sessions' })).toBeNull();
  });

  it('waits for draft confirmation on load failure and unlocks after retrying', async () => {
    const fallback = vi.fn(async () => jsonResponse({data: []}));
    let failDraftRead = true;
    vi.stubGlobal('fetch', vi.fn((input: RequestInfo | URL, init?: RequestInit) => String(input).endsWith('/chats/drafts')
      ? (failDraftRead
        ? Promise.resolve(new Response(null, {status: 503}))
        : Promise.resolve(jsonResponse({data: {drafts: []}})))
      : fallback(input, init)));
    const user = userEvent.setup();
    renderPlayground(['fast']);
    const prompt = await screen.findByLabelText('Prompt for all selected models') as HTMLTextAreaElement;
    expect(await screen.findByText('Could not load your saved draft.')).toBeTruthy();
    expect(prompt.disabled).toBe(true);
    failDraftRead = false;
    await user.click(screen.getByRole('button', { name: 'Retry loading draft' }));
    await waitFor(() => expect(prompt.disabled).toBe(false));
    await user.type(prompt, 'Recovered after retry');
    expect(prompt.value).toBe('Recovered after retry');
  });

  it('preserves both competing tab drafts automatically without a conflict alert when editing composer and settings (BC1 376–378)',async()=>{
    stubFetch(vi.fn(async()=>jsonResponse({data:[]})));
    const user=userEvent.setup();renderPlayground(['fast','other']);
    await waitFor(()=>expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).disabled).toBe(false));
    const otherTabDraft = makeMockDraft('11111111-1111-4111-8111-111111111111', {sessionId:null,prompt:'Other tab',models:['fast'],attachments:[],settings:{systemPrompt:'Remote instructions',maxTokens:512,temperature:0.7,logPayloads:true}}, 1);
    serverDrafts.set(otherTabDraft.id, otherTabDraft);
    await user.type(screen.getByLabelText('Prompt for all selected models'),'My local draft');
    await user.click(screen.getByRole('button',{name:'Chat settings',exact:true}));
    await user.type(screen.getByLabelText('System instructions'),'My local instructions');
    await user.click(screen.getByRole('button',{name:'Close chat settings'}));
    expect(screen.queryByRole('dialog',{name:'Chat settings'})).toBeNull();
    expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).value).toBe('My local draft');
    // Both drafts coexist on the server with quiet Drafts (2) trigger and zero conflict banner!
    expect(await screen.findByRole('button',{name:'Drafts (2)'})).toBeTruthy();
    expect(serverDrafts.size).toBe(2);
    await user.click(screen.getByRole('button',{name:'Chat settings',exact:true}));
    expect((screen.getByLabelText('System instructions') as HTMLTextAreaElement).value).toBe('My local instructions');
  });
  it('restores an unsent composer and settings without creating a conversation',async()=>{
    stubFetch(vi.fn(async()=>jsonResponse({data:[]})));
    const user=userEvent.setup();const first=renderPlayground(['fast','other']);
    await waitFor(()=>expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).disabled).toBe(false));
    await user.type(screen.getByLabelText('Prompt for all selected models'),'Unsent question');
    await user.click(screen.getByRole('button',{name:'Chat settings',exact:true}));
    await user.type(screen.getByLabelText('System instructions'),'Be concise');
    await user.click(screen.getByRole('button',{name:'Close chat settings'}));
    await waitFor(()=>expect(serverDrafts.values().next().value?.payload).toMatchObject({prompt:'Unsent question',settings:{systemPrompt:'Be concise'}}));
    expect(serverChats.size).toBe(0);first.unmount();
    renderPlayground(['fast','other']);
    await waitFor(()=>expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).value).toBe('Unsent question'));
    await user.click(screen.getByRole('button',{name:'Chat settings',exact:true}));
    expect((screen.getByLabelText('System instructions') as HTMLTextAreaElement).value).toBe('Be concise');
    expect(serverChats.size).toBe(0);
  });
  it('discards a file read that finishes after starting a new chat', async () => {
    stubFetch(vi.fn(async () => jsonResponse({data:[]})));
    renderPlayground();
    const user=userEvent.setup();
    await screen.findByRole('button',{name:'Chat settings',exact:true});
    let finish!: (content:string)=>void;
    const file=new File(['private content'],'pending.md',{type:'text/plain'});
    const read=vi.fn(()=>new Promise<string>(resolve=>{finish=resolve;}));
    Object.defineProperty(file,'text',{value:read});
    await user.upload(screen.getByLabelText('Upload chat attachments'),file);
    expect(read).toHaveBeenCalledOnce();
    await user.click(screen.getByRole('button',{name:'New generation',exact:true}));
    await act(async()=>{finish('private content');});
    expect(screen.queryByRole('button',{name:'Remove pending.md'})).toBeNull();
    const next=new File(['next content'],'next.md',{type:'text/plain'});
    Object.defineProperty(next,'text',{value:async()=>'next content'});
    await user.upload(screen.getByLabelText('Upload chat attachments'),next);
    expect(await screen.findByRole('button',{name:'Remove next.md'})).toBeTruthy();
  });
  it('retries failed history without reporting an empty chat list', async () => {
    let historyReads=0;
    stubChatFetch(vi.fn(async (input:RequestInfo | URL) => {
      if (String(input).endsWith('/chats')) {
        historyReads++;
        return historyReads===1 ? new Response('{}',{status:503}) : jsonResponse({data:[{id:'saved',prompt:'Recovered conversation',createdAt:1,results:[]}]});
      }
      return jsonResponse({data:[]});
    }));
    renderPlayground();
    const user=userEvent.setup();
    expect(await screen.findByText('Could not load chat history.')).toBeTruthy();
    expect(screen.queryByText('No sessions yet')).toBeNull();
    await user.click(screen.getByRole('button',{name:'Retry chat history'}));
    await screen.findByRole('heading',{name:'Recovered conversation',level:1});
    expect(historyReads).toBe(2);
    expect(screen.queryByText('Could not load chat history.')).toBeNull();
  });

  it('preserves a saved model selection while the account catalog reloads', async () => {
    serverChats.set('/api/v1/workspaces/workspace-a/chats/saved', {
      id: 'saved', prompt: 'Saved selection', createdAt: 1,
      results: [{ model: 'fast', content: 'Saved answer', phase: 'complete', elapsedMs: 10,
        promptTokens: 1, completionTokens: 1, totalTokens: 2, attemptId: null, error: null }],
    });
    stubFetch(vi.fn(async () => jsonResponse({ data: [] })));
    const view = (models: string[], modelsLoading: boolean, modelsError = '') => <SidebarProvider><MemoryRouter>
      <PlaygroundView token="admin-session" models={models} modelsLoading={modelsLoading} modelsError={modelsError} initialScope={scope} />
    </MemoryRouter></SidebarProvider>;
    const user = userEvent.setup();
    const rendered = render(view(['fast', 'strong'], false));
    await screen.findByRole('heading', { name: 'Saved selection', level: 1 });
    await screen.findByRole('button', { name: 'Edit comparison models (1 selected)' });
    rendered.rerender(view([], true));
    expect(screen.getByText('Saved answer')).toBeTruthy();
    rendered.rerender(view([], false, 'Could not load the model catalog.'));
    expect(screen.getByText('Saved answer')).toBeTruthy();
    expect(screen.queryByRole('link', {name:'Connect provider'})).toBeNull();
    rendered.rerender(view(['fast', 'strong'], false));
    await user.click(await screen.findByRole('button', { name: 'Choose models', exact: true }));
    const dialog = screen.getByRole('dialog', { name: 'Choose models' });
    expect(within(dialog).getByRole('button', { name: 'fast', exact: true }).getAttribute('aria-pressed')).toBe('true');
    expect(within(dialog).getByRole('button', { name: 'strong', exact: true }).getAttribute('aria-pressed')).toBe('false');
  });

  it('exports the saved backend conversation instead of browser history', async () => {
    const item = { id: 'saved', prompt: 'Saved diagnosis', createdAt: 1, results: [] };
    const exported = { format: 'niu-chat', version: 1, turns: [{ prompt: 'Authoritative saved content', results: [{model:'fast',content:'195. Continue the sequence.\n196. Keep numbering.\n     - Nested detail\n\n> Preserve quotations.\n\n```js\nconst step = 195;\n```'}] }] };
    const fetch = vi.fn(async (input: RequestInfo | URL) => String(input).endsWith('/export')
      ? jsonResponse(exported) : jsonResponse({ data: [item] }));
    stubChatFetch( fetch);
    let blob: Blob | undefined;
    vi.spyOn(URL, 'createObjectURL').mockImplementation(value => { blob = value as Blob; return 'blob:test-export'; });
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    const user = userEvent.setup(); renderPlayground();
    await user.click(await screen.findByRole('button', { name: 'Actions for Saved diagnosis' }));
    await user.click(screen.getByRole('menuitem', { name: 'Export', exact: true }));
    await waitFor(() => expect(click).toHaveBeenCalledTimes(1));
    expect(click.mock.instances[0].download).toBe('niu-chat.json');
    const content = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader(); reader.onload = () => resolve(String(reader.result)); reader.onerror = reject; reader.readAsText(blob!);
    });
    expect(JSON.parse(content)).toEqual(exported);
    const call = fetch.mock.calls.find(([input]) => String(input).endsWith('/export'));
    expect(String(call?.[0])).toBe('/api/v1/workspaces/workspace-a/chats/saved/export');
  });
  it('keeps history and reports failed export without downloading', async () => {
    const item = { id: 'saved', prompt: 'Saved diagnosis', createdAt: 1, results: [] };
    stubChatFetch( vi.fn(async (input: RequestInfo | URL) => String(input).endsWith('/export')
      ? new Response(null, { status: 503 }) : jsonResponse({ data: [item] })));
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    const user = userEvent.setup(); renderPlayground();
    await user.click(await screen.findByRole('button', { name: 'Actions for Saved diagnosis' }));
    await user.click(screen.getByRole('menuitem', { name: 'Export', exact: true }));
    await screen.findByText('Could not export this chat. Try again from its history menu.');
    expect(click).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Actions for Saved diagnosis' })).toBeTruthy();
  });
  it('restores customer charge states without displaying legacy Provider accounting', async () => {
    serverChats.set('/api/v1/workspaces/workspace-a/chats/accounting', {
      id: 'accounting', prompt: 'Customer accounting', createdAt: 1,
      results: ['charged', 'pending', 'unpriced', 'not_charged', 'owner_funded'].map((status, index) => ({
        model: ['fast', 'strong', 'balanced', 'unused', 'personal'][index], content: 'Fixture response', phase: 'complete', elapsedMs: 10,
        promptTokens: 1, completionTokens: 1, totalTokens: 2, attemptId: null, error: null,
        customerChargeStatus: status, customerChargeNanos: status === 'charged' ? '4300' : null, customerChargeCurrency: status === 'charged' ? 'USD' : null,
        cashNanos: '999999999999', apiEquivalentNanos: '999999999999', currency: 'EUR',
      })),
    });
    stubFetch(vi.fn(async () => jsonResponse({ data: [] })));
    renderPlayground();
    expect(await screen.findAllByText('$0.0000043')).toHaveLength(2);
    expect(screen.getAllByText('Unresolved')).toHaveLength(2);
    expect(screen.getAllByText('No rate')).toHaveLength(2);
    expect(screen.getAllByText('Not charged')).toHaveLength(2);
    expect(screen.getAllByText('No Niu charge')).toHaveLength(2);
    expect(screen.queryByText(/EUR /)).toBeNull();
    expect(screen.queryByText('API-equivalent cost')).toBeNull();
  });
  it('persists follow-up turns and sends only each model’s completed branch after reload', async () => {
    const sent: Array<{ model: string; messages: unknown[] }> = [];
    stubFetch(vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input).endsWith('/keys')) return jsonResponse({ data: [{ id: 'key-a', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] });
      if (String(input) === '/v1/chat/completions') {
        const body = JSON.parse(String(init?.body));
        sent.push(body);
        return streamResponse(body.model, 2, 'attempt-' + body.model);
      }
      return jsonResponse({ data: [] });
    }));
    const user = userEvent.setup();
    const view = renderPlayground(['fast', 'strong']);
    await addComparisonModel(user);
    await setWorkspaceKey(user);
    await user.click(screen.getByLabelText('Prompt for all selected models'));
    await user.paste('First turn');
    await user.click(screen.getByRole('button', { name: 'Send to 2 models' }));
    await waitFor(() => expect(screen.getAllByText('Complete')).toHaveLength(2));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Stop generating' })).toBeNull());
    view.unmount();
    localStorage.clear();
    renderPlayground(['fast', 'strong']);
    await screen.findByRole('heading', { name: 'First turn', exact: true });
    await setWorkspaceKey(user);
    await user.click(screen.getByLabelText('Prompt for all selected models'));
    await user.paste('Follow-up');
    await user.click(screen.getByRole('button', { name: 'Send to 2 models' }));
    await waitFor(() => expect(screen.getAllByText('Complete')).toHaveLength(4));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Stop generating' })).toBeNull());
    expect(serverChats.size).toBe(1);
    expect((Array.from(serverChats.values())[0] as { turns: unknown[] }).turns).toHaveLength(2);
    expect(screen.getByRole('heading', { name: 'First turn', exact: true })).toBeTruthy();
    for (const body of sent.slice(2)) expect(body.messages).toEqual([
      { role: 'user', content: 'First turn' },
      { role: 'assistant', content: `**${body.model}** response` },
      { role: 'user', content: 'Follow-up' },
    ]);
  });
  it('confirms server deletion and clears the active conversation after success', async () => {
    const url = '/api/v1/workspaces/workspace-a/chats/saved';
    serverChats.set(url, { id: 'saved', prompt: 'Saved diagnosis', createdAt: 1, results: [] });
    stubFetch(vi.fn(async () => jsonResponse({ data: [] })));
    const user = userEvent.setup();
    const view = renderPlayground();
    await screen.findByRole('heading', { name: 'Saved diagnosis', level: 1 });
    await user.click(await screen.findByRole('button', { name: 'Actions for Saved diagnosis' }));
    await user.click(screen.getByRole('menuitem', { name: 'Delete' }));
    expect(serverChats.has(url)).toBe(true);
    await user.click(screen.getByRole('button', { name: 'Delete chat', exact: true }));
    await waitFor(() => expect(serverChats.has(url)).toBe(false));
    await screen.findByRole('heading', { name: 'New generation', level: 1 });
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Actions for Saved diagnosis' })).toBeNull());
    view.unmount();
    renderPlayground();
    await screen.findByRole('button',{name:'Chat settings',exact:true});
  });

  it('keeps saved history on rejected deletion and cancels without a request', async () => {
    const item = { id: 'saved', prompt: 'Saved diagnosis', createdAt: 1, results: [] };
    const fetch = vi.fn(async (_input: RequestInfo | URL, init?: RequestInit) => init?.method === 'DELETE'
      ? new Response(null, { status: 409 }) : jsonResponse({ data: [item] }));
    stubChatFetch( fetch);
    const user = userEvent.setup();
    renderPlayground();
    await user.click(await screen.findByRole('button', { name: 'Actions for Saved diagnosis' }));
    await user.click(screen.getByRole('menuitem', { name: 'Delete' }));
    await user.click(screen.getByRole('button', { name: 'Cancel', exact: true }));
    expect(fetch.mock.calls.filter(([, init]) => init?.method === 'DELETE')).toHaveLength(0);
    await user.click(screen.getByRole('button', { name: 'Actions for Saved diagnosis' }));
    await user.click(screen.getByRole('menuitem', { name: 'Delete' }));
    await user.click(screen.getByRole('button', { name: 'Delete chat', exact: true }));
    await screen.findByText('Could not delete this chat. Try again.');
    expect(screen.getByRole('dialog')).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Cancel', exact: true }));
    expect(screen.getByRole('button', { name: 'Actions for Saved diagnosis' })).toBeTruthy();
  });
  it('opens a catalog model in a fresh draft while preserving earlier conversations', async () => {
    serverChats.set('/api/v1/workspaces/workspace-a/chats/older', {
      id:'older', prompt:'Earlier task', createdAt:1,
      results:[{model:'other',content:'Earlier response',phase:'complete',elapsedMs:10,promptTokens:null,completionTokens:null,totalTokens:null,attemptId:null,error:null}],
    });
    stubFetch(vi.fn(async () => jsonResponse({data:[]})));
    render(<SidebarProvider><MemoryRouter initialEntries={['/chat?model=fast&new=1']}><PlaygroundView token="admin-session" models={['fast','other']} initialScope={scope}/></MemoryRouter></SidebarProvider>);
    await screen.findByRole('link',{name:'Earlier task',exact:true});
    expect(screen.getByRole('heading',{name:'New generation',level:1})).toBeTruthy();
    expect(screen.queryByText('Earlier response')).toBeNull();
    expect(screen.getByRole('button',{name:'Edit comparison models (1 selected)'})).toBeTruthy();
    expect(serverChats.size).toBe(1);
  });
  it.each(['one-key','one-model'])('starts a fresh single-model draft from key setup (%s) without replacing saved history', async (keyReference) => {
    function KeyLocation() { const location=useLocation(); return <output data-testid="key-location">{location.search}</output>; }
    serverChats.set('/api/v1/workspaces/workspace-a/chats/older', {
      id: 'older', prompt: 'Earlier task', createdAt: 1,
      results: [{ model: 'other', content: 'Earlier response', phase: 'complete', elapsedMs: 10,
        promptTokens: null, completionTokens: null, totalTokens: null, attemptId: null,
        error: null, cashNanos: null, apiEquivalentNanos: null, currency: null }],
    });
    stubFetch(vi.fn(async () => jsonResponse({ data: [{ id: 'other-key', name: 'Other key', allowed_models: ['other'], revoked: false, expired: false }, { id: 'one-key', slug: 'one-model', name: 'One model', allowed_models: ['fast'], revoked: false, expired: false }] })));
    const user = userEvent.setup();
    render(<SidebarProvider><MemoryRouter initialEntries={[`/chat?key=${keyReference}&new=1`]}>
      <KeyLocation/><PlaygroundView token="admin-session" models={['fast', 'other']} initialScope={scope} />
    </MemoryRouter></SidebarProvider>);
    await screen.findByRole('link', { name: 'Earlier task', exact: true });
    await screen.findByRole('button', { name: 'API key: One model' });
    await waitFor(()=>expect(new URLSearchParams(screen.getByTestId('key-location').textContent ?? '').get('key')).toBe('one-model'));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Edit comparison models (1 selected)' })).toBeTruthy());
    expect(screen.queryByText('Earlier response')).toBeNull();
    await user.type(screen.getByLabelText('Prompt for all selected models'), 'New task');
    expect((screen.getByRole('button', { name: 'Send to 1 model' }) as HTMLButtonElement).disabled).toBe(false);
    expect(serverChats.size).toBe(1);
  });

  it('aborts pending charge reads on leaving while retaining completed responses',async()=>{
    let finish!: (response:Response)=>void;
    let chargeSignal:AbortSignal|undefined;
    stubFetch(vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input);
      if(url.endsWith('/chat/completions'))return streamResponse(JSON.parse(String(init?.body)).model,3,'attempt-fixture');
      if(url.includes('/requests/')){chargeSignal=init?.signal??undefined;return new Promise<Response>(resolve=>{finish=resolve;});}
      if(url.endsWith('/keys'))return jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['*'],revoked:false,expired:false}]});
      return jsonResponse({data:[]});
    }));
    const user=userEvent.setup();const view=renderPlayground(['fast']);
    await screen.findByRole('button',{name:'Chat settings',exact:true});
    await screen.findByRole('button',{name:'API key: Default'});
    await user.click(screen.getByRole('button',{name:/Car wash/i}));
    await user.click(screen.getByRole('button',{name:'Send to 1 model'}));
    await waitFor(()=>expect(finish).toBeTypeOf('function'));
    expect(chargeSignal?.aborted).toBe(false);
    view.unmount();expect(chargeSignal?.aborted).toBe(true);
    await act(async()=>{finish(jsonResponse({data:[]}));});
    const saved=Array.from(serverChats.values())[0] as {results:Array<{phase:string;content:string}>};
    expect(saved.results[0].phase).toBe('complete');
    expect(saved.results[0].content).toContain('response');
  });

  it('does not start inference after leaving while conversation creation is pending',async()=>{
    const calls:string[]=[];
    let finish!: (response:Response)=>void;
    stubChatFetch(vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input);calls.push(url);
      if(init?.method==='PUT' && url.includes('/chats/'))return new Promise<Response>(resolve=>{finish=resolve;});
      if(url.endsWith('/keys'))return jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['*'],revoked:false,expired:false}]});
      return jsonResponse({data:[]});
    }));
    const user=userEvent.setup();const view=renderPlayground(['fast','strong']);
    await addComparisonModel(user);
    await screen.findByRole('button',{name:'Chat settings',exact:true});
    await screen.findByRole('button',{name:'API key: Default'});
    await user.click(screen.getByRole('button',{name:/Car wash/i}));
    await user.click(screen.getByRole('button',{name:'Send to 2 models'}));
    await waitFor(()=>expect(finish).toBeTypeOf('function'));
    view.unmount();
    await act(async()=>{finish(jsonResponse({saved:true}));});
    expect(calls.some(url=>url.endsWith('/chat/completions'))).toBe(false);
  });

  it('stops during draft persistence without creating a session or dispatching', async () => {
    const chatWrites: Array<{url:string;body:{id:string;results:Array<{phase:string}>}}> = [];
    const dispatches: string[] = [];
    let releaseDraft!: (response: Response) => void;
    let draftWriteStarted = false;
    let draftId = '';
    let draftPayload: Record<string, unknown> = {};
    vi.stubGlobal('fetch', vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith('/chats/drafts')) {
        return Promise.resolve(jsonResponse({ data: { drafts: [] } }));
      }
      if (url.includes('/chats/drafts/') && init?.method === 'PUT') {
        draftWriteStarted = true;
        draftId = url.split('/chats/drafts/')[1].split('?')[0];
        draftPayload = JSON.parse(String(init.body)).payload as Record<string, unknown>;
        return new Promise<Response>(resolve => { releaseDraft = resolve; });
      }
      if (url.includes('/chats/') && init?.method === 'PUT') {
        chatWrites.push({url,body:JSON.parse(String(init.body))});
        return Promise.resolve(jsonResponse({saved:true,reference:'chat-persisted'}));
      }
      if (url.endsWith('/chats')) return Promise.resolve(jsonResponse({data:[]}));
      if (url.endsWith('/keys')) return Promise.resolve(jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['*'],revoked:false,expired:false}]}));
      if (url.endsWith('/chat/completions')) { dispatches.push(url); return new Promise<Response>(() => {}); }
      return Promise.resolve(jsonResponse({data:[]}));
    }));
    const user = userEvent.setup();
    renderPlayground(['fast']);
    await screen.findByRole('button',{name:'API key: Default'});
    const prompt = screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement;
    await waitFor(() => expect(prompt.disabled).toBe(false));
    await user.type(prompt, 'Stop before sending');
    await user.click(screen.getByRole('button', { name: 'Send to 1 model' }));
    await waitFor(() => expect(draftWriteStarted).toBe(true));
    await user.click(screen.getByRole('button', { name: 'Stop generating' }));
    // Stop is effective while the draft write is still in flight.
    await waitFor(() => expect(screen.getByRole('button', { name: 'Send to 1 model' })).toBeTruthy());
    await act(async () => {
      releaseDraft(jsonResponse({data:{draft:makeMockDraft(draftId, draftPayload, 1), draft_count: 1}}));
    });
    await waitFor(() => expect(chatWrites).toHaveLength(0));
    expect(dispatches).toHaveLength(0);
    expect(screen.getByLabelText('Prompt for all selected models')).toHaveProperty('value', 'Stop before sending');
    expect(chatWrites).toHaveLength(0);
  });

  it('stops while the session is being persisted without dispatching or creating a second session', async () => {
    const chatWrites: Array<{url:string;body:{id:string;results:Array<{phase:string;content:string}>}}> = [];
    const dispatches: string[] = [];
    const savedChats = new Map<string, unknown>();
    let releaseFirstSave!: (response: Response) => void;
    vi.stubGlobal('fetch', vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith('/chats/drafts')) {
        return Promise.resolve(jsonResponse({ data: { drafts: [] } }));
      }
      if (url.includes('/chats/drafts/')) {
        const id = url.split('/chats/drafts/')[1].split('?')[0];
        if (init?.method === 'PUT') return Promise.resolve(jsonResponse({data:{draft:makeMockDraft(id, JSON.parse(String(init.body)).payload, 1), draft_count: 1}}));
        if (init?.method === 'DELETE') return Promise.resolve(jsonResponse({data:{deleted:true, draft_count: 0}}));
      }
      if (url.includes('/chats/') && init?.method === 'PUT') {
        chatWrites.push({url,body:JSON.parse(String(init.body))});
        savedChats.set(url, JSON.parse(String(init.body)));
        if (chatWrites.length === 1) return new Promise<Response>(resolve => { releaseFirstSave = resolve; });
        return Promise.resolve(jsonResponse({saved:true,reference:'chat-persisted'}));
      }
      if (url.endsWith('/chats')) return Promise.resolve(jsonResponse({data:[...savedChats.values()]}));
      if (url.endsWith('/keys')) return Promise.resolve(jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['*'],revoked:false,expired:false}]}));
      if (url.endsWith('/chat/completions')) { dispatches.push(url); return Promise.resolve(streamResponse('fast', 4, 'attempt-should-not-exist')); }
      return Promise.resolve(jsonResponse({data:[]}));
    }));
    const user = userEvent.setup();
    const view = renderPlayground(['fast']);
    await screen.findByRole('button',{name:'API key: Default'});
    const prompt = screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement;
    await waitFor(() => expect(prompt.disabled).toBe(false));
    await user.type(prompt, 'Stop during persistence');
    await user.click(screen.getByRole('button', { name: 'Send to 1 model' }));
    await waitFor(() => expect(chatWrites).toHaveLength(1));
    await user.click(screen.getByRole('button', { name: 'Stop generating' }));
    await act(async () => { releaseFirstSave(jsonResponse({saved:true,reference:'chat-persisted'})); });
    await waitFor(() => expect(chatWrites).toHaveLength(2));
    expect(dispatches).toHaveLength(0);
    expect(new Set(chatWrites.map(write => write.url)).size).toBe(1);
    expect(chatWrites[1].body.id).toBe(chatWrites[0].body.id);
    expect(chatWrites[1].body.results.every(result => result.phase === 'cancelled')).toBe(true);
    expect(await screen.findByText('Cancelled')).toBeTruthy();
    expect(await screen.findByText('Cancelled before any output arrived.')).toBeTruthy();
    expect(screen.getByLabelText('Prompt for all selected models')).toHaveProperty('value', '');
    // Reload shows one truthfully cancelled saved session, never a connecting duplicate.
    view.unmount();
    renderPlayground(['fast']);
    await waitFor(() => expect(screen.getAllByText('Cancelled')).toHaveLength(1));
    expect(screen.queryByText('Connecting')).toBeNull();
    expect(savedChats.size).toBe(1);
  });

  it('stops while clearing the composer draft after the session was saved and still terminalizes it', async () => {
    const chatWrites: Array<{url:string;body:{id:string;results:Array<{phase:string}>}}> = [];
    const dispatches: string[] = [];
    let releaseClearedDraft!: (response: Response) => void;
    let clearedDraftStarted = false;
    vi.stubGlobal('fetch', vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith('/chats/drafts')) {
        return Promise.resolve(jsonResponse({ data: { drafts: [] } }));
      }
      if (url.includes('/chats/drafts/')) {
        const id = url.split('/chats/drafts/')[1].split('?')[0];
        if (init?.method === 'DELETE') {
          clearedDraftStarted = true;
          return new Promise<Response>(resolve => { releaseClearedDraft = resolve; });
        }
        if (init?.method === 'PUT') {
          const body = JSON.parse(String(init.body));
          return Promise.resolve(jsonResponse({data:{draft:makeMockDraft(id, body.payload, 1), draft_count: 1}}));
        }
      }
      if (url.includes('/chats/') && init?.method === 'PUT') {
        chatWrites.push({url,body:JSON.parse(String(init.body))});
        return Promise.resolve(jsonResponse({saved:true,reference:'chat-cleared'}));
      }
      if (url.endsWith('/chats')) return Promise.resolve(jsonResponse({data:[]}));
      if (url.endsWith('/keys')) return Promise.resolve(jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['*'],revoked:false,expired:false}]}));
      if (url.endsWith('/chat/completions')) { dispatches.push(url); return new Promise<Response>(() => {}); }
      return Promise.resolve(jsonResponse({data:[]}));
    }));
    const user = userEvent.setup();
    renderPlayground(['fast']);
    await screen.findByRole('button',{name:'API key: Default'});
    const prompt = screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement;
    await waitFor(() => expect(prompt.disabled).toBe(false));
    await user.type(prompt, 'Stop while clearing draft');
    await user.click(screen.getByRole('button', { name: 'Send to 1 model' }));
    await waitFor(() => expect(clearedDraftStarted).toBe(true));
    await user.click(screen.getByRole('button', { name: 'Stop generating' }));
    // The terminal save must not wait for a stuck draft clear.
    await waitFor(() => expect(chatWrites).toHaveLength(2));
    expect(chatWrites[1].body.id).toBe(chatWrites[0].body.id);
    expect(chatWrites[1].body.results.every(result => result.phase === 'cancelled')).toBe(true);
    expect(dispatches).toHaveLength(0);
    await act(async () => { releaseClearedDraft(jsonResponse({data:{deleted:true,draft_count:0}})); });
  });

  it('aborts the live dispatch and persists exactly one cancelled session on stop', async () => {
    const chatWrites: Array<{url:string;body:{id:string;results:Array<{phase:string;content:string}>}}> = [];
    const dispatches: Array<{url:string;signal?:AbortSignal}> = [];
    let releaseStream!: (error: unknown) => void;
    vi.stubGlobal('fetch', vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith('/chats/drafts')) {
        return Promise.resolve(jsonResponse({ data: { drafts: [] } }));
      }
      if (url.includes('/chats/drafts/')) {
        const id = url.split('/chats/drafts/')[1].split('?')[0];
        if (init?.method === 'PUT') return Promise.resolve(jsonResponse({data:{draft:makeMockDraft(id, JSON.parse(String(init.body)).payload, 1), draft_count: 1}}));
        if (init?.method === 'DELETE') return Promise.resolve(jsonResponse({data:{deleted:true, draft_count: 0}}));
      }
      if (url.includes('/chats/') && init?.method === 'PUT') {
        chatWrites.push({url,body:JSON.parse(String(init.body))});
        return Promise.resolve(jsonResponse({saved:true,reference:'chat-streaming'}));
      }
      if (url.endsWith('/chats')) return Promise.resolve(jsonResponse({data:[]}));
      if (url.endsWith('/keys')) return Promise.resolve(jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['*'],revoked:false,expired:false}]}));
      if (url.endsWith('/chat/completions')) {
        dispatches.push({url,signal:init?.signal ?? undefined});
        const body = new ReadableStream<Uint8Array>({
          start(controller) {
            controller.enqueue(new TextEncoder().encode('data: {"choices":[{"delta":{"content":"Partial"}}]}\n\n'));
            releaseStream = error => controller.error(error);
          },
        });
        init?.signal?.addEventListener('abort', () => releaseStream(new DOMException('Aborted','AbortError')), { once: true });
        return Promise.resolve(new Response(body,{headers:{'content-type':'text/event-stream','x-niu-attempt-id':'attempt-stream'}}));
      }
      return Promise.resolve(jsonResponse({data:[]}));
    }));
    const user = userEvent.setup();
    renderPlayground(['fast']);
    await screen.findByRole('button',{name:'API key: Default'});
    const prompt = screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement;
    await waitFor(() => expect(prompt.disabled).toBe(false));
    await user.type(prompt, 'Stop during streaming');
    await user.click(screen.getByRole('button', { name: 'Send to 1 model' }));
    await waitFor(() => expect(dispatches).toHaveLength(1));
    await user.click(screen.getByRole('button', { name: 'Stop generating' }));
    await waitFor(() => expect(dispatches[0].signal?.aborted).toBe(true));
    await waitFor(() => expect(chatWrites.at(-1)?.body.results.every(result => result.phase === 'cancelled')).toBe(true));
    expect(dispatches).toHaveLength(1);
    expect(new Set(chatWrites.map(write => write.body.id)).size).toBe(1);
    expect(chatWrites[0].body.results.every(result => result.phase === 'connecting')).toBe(true);
    expect(chatWrites.at(-1)?.body.results.every(result => result.phase === 'cancelled')).toBe(true);
    expect(await screen.findByText('Cancelled')).toBeTruthy();
  });

  it('rejects a synchronous double submission before startup persistence begins', async () => {
    const chatWrites: Array<{url:string;body:{id:string}}> = [];
    let releaseSave!: (response: Response) => void;
    vi.stubGlobal('fetch', vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith('/chats/drafts')) {
        return Promise.resolve(jsonResponse({ data: { drafts: [] } }));
      }
      if (url.includes('/chats/drafts/')) {
        const id = url.split('/chats/drafts/')[1].split('?')[0];
        if (init?.method === 'PUT') return Promise.resolve(jsonResponse({data:{draft:makeMockDraft(id, JSON.parse(String(init.body)).payload, 1), draft_count: 1}}));
        if (init?.method === 'DELETE') return Promise.resolve(jsonResponse({data:{deleted:true, draft_count: 0}}));
      }
      if (url.includes('/chats/') && init?.method === 'PUT') {
        chatWrites.push({url,body:JSON.parse(String(init.body))});
        if (chatWrites.length === 1) return new Promise<Response>(resolve => { releaseSave = resolve; });
        return Promise.resolve(jsonResponse({saved:true,reference:'chat-double'}));
      }
      if (url.endsWith('/chats')) return Promise.resolve(jsonResponse({data:[]}));
      if (url.endsWith('/keys')) return Promise.resolve(jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['*'],revoked:false,expired:false}]}));
      if (url.endsWith('/chat/completions')) return Promise.resolve(streamResponse('fast', 4, 'attempt-double'));
      return Promise.resolve(jsonResponse({data:[]}));
    }));
    const user = userEvent.setup();
    renderPlayground(['fast']);
    await screen.findByRole('button',{name:'API key: Default'});
    const prompt = screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement;
    await waitFor(() => expect(prompt.disabled).toBe(false));
    await user.type(prompt, 'Send exactly once');
    const form = prompt.closest('form')!;
    // Two submits in the same task: the second must be rejected synchronously,
    // before React can flush the running state, startup persistence or dispatch.
    act(() => {
      form.dispatchEvent(new Event('submit', {bubbles:true, cancelable:true}));
      form.dispatchEvent(new Event('submit', {bubbles:true, cancelable:true}));
    });
    await act(async () => { await new Promise(resolve => setTimeout(resolve, 50)); });
    expect(chatWrites).toHaveLength(1);
    await act(async () => { releaseSave(jsonResponse({saved:true,reference:'chat-double'})); });
    await waitFor(() => expect(chatWrites.length).toBeGreaterThanOrEqual(2));
    expect(new Set(chatWrites.map(write => write.url)).size).toBe(1);
    expect(new Set(chatWrites.map(write => write.body.id)).size).toBe(1);
  });

  it('does not send inference when durable session creation fails', async () => {
    const calls: string[] = [];
    stubChatFetch( vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input); calls.push(url);
      if (init?.method === 'PUT') return new Response('{}', { status: 503 });
      if (url.endsWith('/keys')) return jsonResponse({ data: [{ id: 'key-a', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] });
      return jsonResponse({ data: [] });
    }));
    const user = userEvent.setup();
    renderPlayground(['fast', 'strong']);
    await addComparisonModel(user);
    await screen.findByRole('button',{name:'Chat settings',exact:true});
    await screen.findByRole('button', { name: 'API key: Default' });
    await user.click(screen.getByRole('button', { name: /Car wash/i }));
    await user.click(screen.getByRole('button', { name: 'Send to 2 models' }));
    await screen.findByText('Could not save this chat. Check your connection and try again.');
    expect(calls.some(url => url.endsWith('/chat/completions'))).toBe(false);
  });

  it('keeps the selected key visible while the picker refreshes', async () => {
    let calls = 0;
    stubFetch(vi.fn(async (input: RequestInfo | URL) => {
      if (!String(input).endsWith('/keys')) return jsonResponse({ data: [] });
      calls += 1;
      if (calls === 1) return jsonResponse({ data: [{ id: 'key-a', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] });
      return new Promise<Response>(() => {});
    }));
    const user = userEvent.setup();
    renderPlayground(['fast', 'strong']);
    await user.click(await screen.findByRole('button', { name: 'API key: Default' }));
    await waitFor(() => expect(calls).toBe(2));
    expect(screen.getByRole('button', { name: 'API key: Default', hidden: true }).textContent).toContain('Default');
    expect(screen.getByRole('menuitemradio', { name: 'Default' })).toBeTruthy();
    expect(screen.queryByLabelText('Key secret')).toBeNull();
    await user.keyboard('{Escape}');
    expect(screen.getByRole('button', { name: 'API key: Default' })).toBeTruthy();
  });

  it('runs Chat with one available model and a managed workspace key', async () => {
    const requests: string[] = [];
    stubFetch(vi.fn(async (url: string, init?: RequestInit) => {
      if (url.endsWith('/keys')) return jsonResponse({ data: [{id:'key-a',name:'Default',allowed_models:['fast'],revoked:false,expired:false}] });
      if (url.endsWith('/chat/completions')) {
        expect(new Headers(init?.headers).get('x-niu-log-payloads')).toBe('true');
        requests.push(JSON.parse(String(init?.body)).model);
        return streamResponse('fast',4,'attempt-single');
      }
      return jsonResponse({data:[]});
    }));
    const user = userEvent.setup();
    renderPlayground(['fast']);
    await screen.findByRole('button',{name:'API key: Default'});
    expect(screen.getByText(/Usage is billed by your Provider, not deducted from Niu credits/)).toBeTruthy();
    await waitFor(()=>expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).disabled).toBe(false));
    await user.type(screen.getByRole('textbox',{name:'Prompt for all selected models'}),'Hello');
    await user.click(screen.getByRole('button',{name:'Send to 1 model'}));
    await waitFor(()=>expect(requests).toEqual(['fast']));
    expect(await screen.findByText('Complete')).toBeTruthy();
  });

  it.each([
    ['data: {"error":{"message":"Upstream stream failed"}}\n\ndata: [DONE]\n\n', 'Upstream stream failed'],
    ['event: error\ndata: {}\n\n', 'Niu reported an error during generation.'],
    ['data: null\n\ndata: [DONE]\n\n', 'Niu returned invalid streaming data. Inspect the request before trying again.'],
    ['data: {broken\n\ndata: [DONE]\n\n', 'Niu returned malformed streaming data.'],
    ['data: {"choices":[{"delta":{"content":"Partial"},"finish_reason":"stop"}]}\n\n', 'The response stream ended before completion. Inspect the request before trying again.'],
  ])('does not mark an unsuccessful HTTP 200 stream complete', async (events, expectedError) => {
    stubFetch(vi.fn(async (url: string) => {
      if (url.endsWith('/keys')) return jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['fast'],revoked:false,expired:false}]});
      if (url.endsWith('/chat/completions')) return new Response(events,{headers:{'content-type':'text/event-stream','x-niu-attempt-id':'attempt-error'}});
      return jsonResponse({data:[]});
    }));
    const user=userEvent.setup();
    renderPlayground(['fast']);
    await screen.findByRole('button',{name:'API key: Default'});
    await waitFor(()=>expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).disabled).toBe(false));
    await user.type(screen.getByRole('textbox',{name:'Prompt for all selected models'}),'Hello');
    await user.click(screen.getByRole('button',{name:'Send to 1 model'}));
    expect(await screen.findByText(expectedError)).toBeTruthy();
    expect(screen.queryByText('Complete')).toBeNull();
    expect(screen.queryByText('Waiting for response…')).toBeNull();
    if (events.includes('Partial')) expect(screen.getByText('Partial')).toBeTruthy();
    await waitFor(()=>expect([...serverChats.values()].some(value => JSON.stringify(value).includes(expectedError))).toBe(true));
  });

  it('cancels and unlocks an open response stream after a terminal error without retrying', async () => {
    const cancel = vi.fn();
    const body = new ReadableStream<Uint8Array>({
      start(controller) { controller.enqueue(new TextEncoder().encode('event: error\ndata: {"error":{"message":"Stream rejected"}}\n\n')); },
      cancel,
    });
    let dispatches = 0;
    stubFetch(vi.fn(async (url: string) => {
      if (url.endsWith('/keys')) return jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['fast'],revoked:false,expired:false}]});
      if (url.endsWith('/chat/completions')) {
        dispatches++;
        return new Response(body, {headers:{'content-type':'text/event-stream'}});
      }
      return jsonResponse({data:[]});
    }));
    const user = userEvent.setup();
    renderPlayground(['fast']);
    await screen.findByRole('button', {name:'API key: Default'});
    await waitFor(() => expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).disabled).toBe(false));
    await user.type(screen.getByRole('textbox', {name:'Prompt for all selected models'}), 'Hello');
    await user.click(screen.getByRole('button', {name:'Send to 1 model'}));
    expect(await screen.findByText('Stream rejected')).toBeTruthy();
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(body.locked).toBe(false);
    expect(dispatches).toBe(1);
  });

  it.each([
    ['{"error":{"message":"Generation rejected"}}', 'Generation rejected'],
    ['not json', 'Niu returned an invalid chat response. Inspect the request before trying again.'],
    ['null', 'Niu returned an invalid chat response. Inspect the request before trying again.'],
    ['{"choices":[]}', 'Niu returned an invalid chat response. Inspect the request before trying again.'],
    ['{"choices":[{"message":{"content":"JSON_OK"},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":1,"total_tokens":4}}', null],
  ])('classifies HTTP 200 non-streaming responses and saves their actual outcome', async (body, message) => {
    stubFetch(vi.fn(async (url: string) => {
      if (url.endsWith('/keys')) return jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['fast'],revoked:false,expired:false}]});
      if (url.endsWith('/chat/completions')) return new Response(body, {headers:{'content-type':'application/json','x-niu-attempt-id':'attempt-invalid-json'}});
      return jsonResponse({data:[]});
    }));
    const user = userEvent.setup();
    renderPlayground(['fast']);
    await screen.findByRole('button', {name:'API key: Default'});
    await waitFor(() => expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).disabled).toBe(false));
    await user.type(screen.getByRole('textbox', {name:'Prompt for all selected models'}), 'Hello');
    await user.click(screen.getByRole('button', {name:'Send to 1 model'}));
    if (message) {
      expect(await screen.findByText(message)).toBeTruthy();
      expect(screen.queryByText('Complete')).toBeNull();
    } else {
      expect(await screen.findByText('JSON_OK')).toBeTruthy();
      expect(screen.getByText('Complete')).toBeTruthy();
      expect(screen.getByText('4')).toBeTruthy();
    }
    await waitFor(() => expect([...serverChats.values()].some(value => JSON.stringify(value).includes(message ?? 'JSON_OK'))).toBe(true));
    expect(screen.getByRole('link', {name:'Inspect request'}).getAttribute('href')).toContain('attempt-invalid-json');
  });

  it('runs an example with the selected managed key without requesting its secret', async () => {
    const requests: string[] = [];
    stubFetch(vi.fn(async (url: string, init?: RequestInit) => {
      if (url.endsWith('/keys')) return jsonResponse({ data: [{ id: 'key-a', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] });
      if (url.endsWith('/chat/completions')) {
        requests.push(url);
        expect(new Headers(init?.headers).get('authorization')).toBe('Bearer admin-session');
        expect(new Headers(init?.headers).get('x-niu-key-id')).toBe('key-a');
        const body = JSON.parse(String(init?.body));
        expect(body.messages[0].content).toContain('car');
        return streamResponse(body.model, 4, 'attempt-example');
      }
      return jsonResponse({ data: [] });
    }));
    const user = userEvent.setup();
    const view = renderPlayground(['fast', 'strong']);
    await addComparisonModel(user);
    await screen.findByRole('button', { name: 'API key: Default' });
    await user.click(screen.getByRole('button', { name: /Car wash/i }));
    await user.click(screen.getByRole('button', { name: 'Send to 2 models' }));
    await waitFor(() => expect(requests).toHaveLength(2));
    expect(requests.every(url => url === '/v1/chat/completions')).toBe(true);
    expect(screen.queryByLabelText('Key secret')).toBeNull();
    await screen.findAllByText('Complete');
    await waitFor(() => expect([...serverChats.values()].some(item => (item as {results: {phase: string}[]}).results.every(result => result.phase === 'complete'))).toBe(true));
    localStorage.clear();
    view.unmount();
    renderPlayground(['fast', 'strong']);
    await screen.findAllByText('Complete');
    expect(screen.getByRole('textbox', { name: 'Prompt for all selected models' })).toHaveProperty('value', '');
    expect(requests).toHaveLength(2);
    expect(JSON.stringify(localStorage)).not.toContain('admin-session');
  });

  it('returns to the complete task gallery when starting a new comparison', async () => {
    stubFetch(vi.fn(async()=>jsonResponse({data:[]})));
    const user = userEvent.setup();
    renderPlayground(['fast', 'strong']);

    await user.click(screen.getByRole('tab', { name: 'Reasoning' }));
    expect(screen.getByRole('button', { name: /Car wash/i })).toBeTruthy();
    expect(screen.queryByRole('button', { name: /Snake game/i })).toBeNull();

    await waitFor(()=>expect((screen.getByRole('button',{name:'New generation'}) as HTMLButtonElement).disabled).toBe(false));
    await user.click(screen.getByRole('button', { name: 'New generation' }));
    expect(screen.getByRole('tab', { name: 'All tasks' }).getAttribute('aria-selected')).toBe('true');
    expect(screen.getByRole('button', { name: /Snake game/i })).toBeTruthy();
    expect(screen.getByRole('button', { name: /Backend engineer job post/i })).toBeTruthy();
  });

  it('starts with the task, keeps key/model setup in the header, and compares identical requests with measured evidence', async () => {
    const requests: Array<{ url: string; headers: Headers; body?: string }> = [];
    const pendingInference: Array<{ model: string; resolve: (response: Response) => void }> = [];
    let allInferenceStarted!: () => void;
    const inferenceStarted = new Promise<void>(resolve => { allInferenceStarted = resolve; });
    stubFetch(vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const headers = new Headers(init?.headers);
      const body = typeof init?.body === 'string' ? init.body : undefined;
      requests.push({ url, headers, body });
      if (url === '/v1/chat/completions') {
        const payload = JSON.parse(body ?? '{}') as { model: string };
        return new Promise<Response>(resolve => {
          pendingInference.push({ model: payload.model, resolve });
          if (pendingInference.length === 3) allInferenceStarted();
        });
      }
      if (url.startsWith(`/api/v1/workspaces/${scope.workspaceId}/requests/`)) {
        const attempt = url.split('/').at(-1);
        const entries = [
          { attempt_id: 'attempt-fast', customer_charge_status: 'charged', customer_charge_nanos: '1000000', customer_charge_currency: 'USD', cash_nanos: '999999999999', api_equivalent_nanos: '999999999999', currency: 'EUR' },
          { attempt_id: 'attempt-strong', customer_charge_status: 'charged', customer_charge_nanos: '2000000', customer_charge_currency: 'USD', cash_nanos: '999999999999', currency: 'EUR' },
        ];
        const entry = entries.find(item => item.attempt_id === attempt);
        return Promise.resolve(entry ? jsonResponse({data:entry}) : new Response('', {status:404}));
      }
      if (url.endsWith('/keys')) return Promise.resolve(jsonResponse({ data: [{ id: 'key-a', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] }));
      if (url === '/v1/video/models') return Promise.resolve(jsonResponse({ data: [{ id: 'video/fast' }] }));
      return Promise.reject(new Error(`Unexpected request: ${url}`));
    }));

    const user = userEvent.setup();
    const { container } = renderPlayground();
    expect(screen.queryByRole('heading', { name: 'One prompt. Multiple answers.' })).toBeNull();
    const starters = container.querySelector('.playground-first-run .playground-starters');
    expect(starters).toBeTruthy();
    expect(starters?.closest('.playground-transcript')).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Generations' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Workspace billed for these requests' })).toBeNull();
    expect(screen.getByRole('button', { name: /API key: Choose API key/i })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Chat settings' })).toBeTruthy();
    expect(screen.queryByText('Parameters')).toBeNull();
    const modelTrigger = screen.getByRole('button', {name:'Edit comparison models (1 selected)'});
    expect(within(modelTrigger).getByText('fast')).toBeTruthy();
    await addComparisonModel(user);
    expect(screen.getByRole('button', { name: /Car wash/i })).toBeTruthy();
    expect(within(screen.getByRole('tablist',{name:'Task category'})).getAllByRole('tab')).toHaveLength(4);
    expect(screen.queryByRole('tablist',{name:'Generation type'})).toBeNull();
    await user.click(screen.getByRole('tab',{name:'All tasks'}));
    expect(await screen.findByRole('link',{name:'Video',exact:true})).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Choose models' }));
    await user.click(screen.getByRole('button', { name: 'balanced' }));
    await user.click(screen.getByRole('button', { name: 'Close dialog' }));
    await setWorkspaceKey(user);
    await user.click(screen.getByLabelText('Prompt for all selected models'));
    await user.paste('Compare this request across providers.');
    await user.click(screen.getByRole('button', { name: 'Chat settings' }));
    expect(screen.getByRole('heading', { name: 'Chat settings' })).toBeTruthy();
    expect((screen.getByLabelText('Max output tokens') as HTMLInputElement).value).toBe('');
    expect(screen.getByRole('checkbox', { name: 'Save payloads in Logs' }).getAttribute('aria-checked')).toBe('true');
    await user.click(screen.getByRole('checkbox', { name: 'Save payloads in Logs' }));
    await user.click(screen.getByLabelText('System instructions'));
    await user.paste('Reply with one concise line.');
    await user.type(screen.getByLabelText('Max output tokens'), '0');
    expect(screen.getByRole('button', { name: 'Send to 3 models' }).hasAttribute('disabled')).toBe(true);
    expect(screen.getByRole('alert').textContent).toContain('positive whole number');
    await user.clear(screen.getByLabelText('Max output tokens'));
    await user.type(screen.getByLabelText('Max output tokens'), '8192');
    await user.clear(screen.getByLabelText('Temperature'));
    await user.type(screen.getByLabelText('Temperature'), '0.4');
    await user.click(screen.getByRole('button', { name: 'Close chat settings' }));
    await user.click(screen.getByRole('button', { name: 'Send to 3 models' }));

    await inferenceStarted;
    const inference = requests.filter(request => request.url === '/v1/chat/completions');
    expect(inference).toHaveLength(3);
    expect(inference.every(request => request.headers.get('x-niu-log-payloads') === 'false')).toBe(true);
    expect(pendingInference.map(call => call.model)).toEqual(['fast', 'strong', 'balanced']);
    expect(inference.map(request => request.headers.get('x-niu-key-id'))).toEqual(Array(3).fill('key-a'));
    expect(inference.every(request => JSON.parse(request.body ?? '{}').stream === true)).toBe(true);
    expect(inference.map(request => JSON.parse(request.body ?? '{}')).map(({ model, messages, max_completion_tokens, temperature }: { model: string; messages: unknown; max_completion_tokens: number; temperature: number }) => ({ model, messages, max_completion_tokens, temperature }))).toEqual(Array.from(['fast', 'strong', 'balanced'], model => ({
      model,
      messages: [
        { role: 'system', content: 'Reply with one concise line.' },
        { role: 'user', content: 'Compare this request across providers.' },
      ],
      max_completion_tokens: 8192,
      temperature: 0.4,
    })));

    pendingInference.find(call => call.model === 'fast')!.resolve(streamResponse('fast', 12, 'attempt-fast'));
    await waitFor(() => expect(container.querySelector('.playground-result-card .playground-response')?.textContent).toContain('fast response'));
    expect(await screen.findAllByText('Waiting for a response…')).toHaveLength(2);
    for (const call of pendingInference.filter(call => call.model !== 'fast')) call.resolve(streamResponse(call.model, 19, 'attempt-' + call.model));

    expect(await screen.findByRole('heading', { name: 'Responses' })).toBeTruthy();
    await waitFor(() => expect(container.querySelector('.playground-result-card .playground-response')?.textContent).toContain('fast response'));
    expect(container.querySelector('.playground-response strong')?.textContent).toBe('fast');
    expect(container.querySelector('.playground-result-footer')).toBeTruthy();
    expect(container.querySelector('.playground-result-grid')?.getAttribute('data-model-count')).toBe('3');
    expect(screen.getByRole('button', { name: 'Copy fast response' })).toBeTruthy();
    expect(screen.getByRole('button', { name: /Send to 3 models/i })).toBeTruthy();
    expect(screen.getAllByText('Compare this request across providers.').length).toBeGreaterThan(1);
    expect(inference.every(request => request.headers.get('authorization') === 'Bearer admin-session')).toBe(true);
    expect(screen.getAllByRole('link', { name: 'Inspect request' })[0].getAttribute('href')).toContain('/executions?modelAlias=fast#gateway-attempt-attempt-fast');

    await user.click(screen.getByText('Compare measured usage'));
    const metrics = screen.getByRole('table');
    expect(within(metrics).getByRole('columnheader', { name: /Baseline.*fast/ })).toBeTruthy();
    expect(within(metrics).getByRole('columnheader', { name: 'strong' })).toBeTruthy();
    expect(within(metrics).getByText('$0.001')).toBeTruthy();
    expect(requests.filter(request => request.url.includes('/requests/')).map(request => request.url.split('/').at(-1)).sort()).toEqual(['attempt-balanced', 'attempt-fast', 'attempt-strong']);
    expect(requests.some(request => request.url.includes('/requests?'))).toBe(false);
    expect(within(metrics).getAllByText('$0.002')).toHaveLength(1);
    expect(screen.queryByText('API-equivalent cost')).toBeNull();
    expect(screen.queryByText(/EUR /)).toBeNull();
    expect(screen.getByText('Compare measured usage')).toBeTruthy();
    expect(screen.getAllByRole('link', { name: 'Inspect request' })).toHaveLength(3);
  });

  it('uses the current workspace context without adding a second workspace choice to Chat', () => {
    renderPlayground(['fast', 'strong']);
    expect(screen.queryByRole('button', { name: 'Workspace billed for these requests' })).toBeNull();
    expect(screen.getByRole('button', { name: /API key: Choose API key/i })).toBeTruthy();
  });

  it('requires a workspace API key and lets the user stop in-flight requests', async () => {
    const requests: Array<{ url: string; signal?: AbortSignal }> = [];
    let keyFetchCount = 0;
    stubFetch(vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      requests.push({ url, signal: init?.signal as AbortSignal | undefined });
      if (url.endsWith('/keys')) {
        keyFetchCount += 1;
        return Promise.resolve(jsonResponse({ data: keyFetchCount > 1 ? [{ id: 'key-a', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] : [] }));
      }
      if (url === '/v1/chat/completions') return new Promise<Response>((_resolve, reject) => {
        init?.signal?.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError')), { once: true });
      });
      return Promise.reject(new Error(`Unexpected request: ${url}`));
    }));
    const user = userEvent.setup();
    renderPlayground(['fast', 'strong']);
    await addComparisonModel(user);
    await waitFor(()=>expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).disabled).toBe(false));
    await user.type(screen.getByLabelText('Prompt for all selected models'), 'Stop this comparison.');
    await user.click(screen.getByRole('button', { name: 'Send to 2 models' }));
    const keyDialog = await screen.findByRole('dialog');
    expect(within(keyDialog).getByText('Create an API key first')).toBeTruthy();
    expect(within(keyDialog).getByRole('button', { name: 'Auto-create key & send' })).toBeTruthy();
    expect(screen.queryByLabelText('Key secret')).toBeNull();
    expect(requests.filter(request => request.url === '/v1/chat/completions')).toHaveLength(0);
    await user.click(within(keyDialog).getByRole('button', { name: 'Cancel' }));
    await user.click(screen.getByRole('button', { name: /API key:/i }));
    const keyMenu = await screen.findByRole('menu', { name: /API key:/i });
    expect(within(keyMenu).getByRole('menuitem', { name: 'Manage keys' }).getAttribute('href')).toBe('/workspaces/workspace-a/keys');
    await user.click(await within(keyMenu).findByRole('menuitemradio', { name: 'Default' }));
    await user.click(screen.getByRole('button', { name: 'Send to 2 models' }));
    await waitFor(() => expect(requests.filter(request => request.url === '/v1/chat/completions')).toHaveLength(2));
    await user.click(screen.getByRole('button', { name: 'Stop generating' }));
    await waitFor(() => expect(screen.getAllByText('Cancelled')).toHaveLength(2));
    expect(requests.filter(request => request.url === '/v1/chat/completions').every(request => request.signal?.aborted)).toBe(true);
  });

  it.each([
    {status:429,type:'upstream_request_rate_exceeded',message:'The selected upstream route has reached its rolling 60-second request limit; retry after 60 seconds'},
    {status:503,type:'upstream_credential_cooldown',message:'The model route is temporarily unavailable after confirmed upstream refusals'},
    {status:503,type:'route_pool_unavailable',message:'No eligible route is available for this model and protocol'},
    {status:403,type:'guardrail_denied',message:'Configured Guardrails rejected this request before model dispatch'},
    {status:403,type:'guardrail_output_withheld',message:'Output was withheld after model dispatch; generation charges may apply'},
    {status:403,type:'permission_denied',message:'This request is not authorized'},
  ])('retains $type without retrying or substituting a model', async ({status,type,message}) => {
    let dispatches=0;
    stubFetch(vi.fn(async (input: RequestInfo | URL) => {
      const url=String(input);
      if(url.endsWith('/keys'))return jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['fast'],revoked:false,expired:false}]});
      if(url.endsWith('/chat/completions')){dispatches++;return new Response(JSON.stringify({error:{type,message}}),{status,headers:{'content-type':'application/json',...(status===429?{'retry-after':'60'}:{})}});}
      return jsonResponse({data:[]});
    }));
    const user=userEvent.setup();renderPlayground(['fast']);
    await screen.findByRole('button',{name:'API key: Default'});
    await waitFor(()=>expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).disabled).toBe(false));
    await user.type(screen.getByLabelText('Prompt for all selected models'),'Rate refusal verification');
    await user.click(screen.getByRole('button',{name:'Send to 1 model'}));
    expect(await screen.findByText(message)).toBeTruthy();
    expect(screen.getByText('Failed')).toBeTruthy();
    expect(screen.queryByText('Complete')).toBeNull();
    expect(dispatches).toBe(1);
  });

  it('keeps per-model failures independent across follow-up turns', async () => {
    let strongCalls = 0;
    stubFetch(vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url === '/v1/chat/completions') {
        const model = (JSON.parse(String(init?.body)) as { model: string }).model;
        if (model === 'strong' && ++strongCalls === 1) return Promise.resolve(new Response(JSON.stringify({ error: { message: 'This model is temporarily unavailable.' } }), { status: 503, headers: { 'content-type': 'application/json' } }));
        return Promise.resolve(streamResponse(model, 12, 'attempt-' + model));
      }
      if (url.endsWith('/keys')) return Promise.resolve(jsonResponse({ data: [{ id: 'key-a', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] }));
      if (url.includes('/requests/')) return Promise.resolve(jsonResponse({ data: [], next_cursor: null }));
      return Promise.reject(new Error(`Unexpected request: ${url}`));
    }));
    const user = userEvent.setup();
    const { container } = renderPlayground(['fast', 'strong']);
    await addComparisonModel(user);
    await setWorkspaceKey(user);
    await user.click(screen.getByLabelText('Prompt for all selected models'));
    await user.paste('Test independent routes.');
    await user.click(screen.getByRole('button', { name: 'Send to 2 models' }));
    await waitFor(() => expect(container.querySelector('.playground-result-card .playground-response')?.textContent).toContain('fast response'));
    expect(await screen.findByText('This model is temporarily unavailable.')).toBeTruthy();
    expect(screen.getAllByText('Complete')).toHaveLength(1);
    expect(screen.getAllByText('Failed')).toHaveLength(1);
    expect(screen.getByLabelText('Prompt for all selected models')).toHaveProperty('value', '');
    await user.click(screen.getByLabelText('Prompt for all selected models'));
    await user.paste('Test independent routes.');
    await user.click(screen.getByRole('button', { name: 'Send to 2 models' }));
    await waitFor(() => expect(container.querySelectorAll('.playground-result-card .playground-response')[3]?.textContent).toContain('strong response'));
    expect(screen.getByText('This model is temporarily unavailable.')).toBeTruthy();
    expect(screen.getAllByText('Complete')).toHaveLength(3);
    expect(screen.getAllByText('Failed')).toHaveLength(1);
  });

  it('resets the prompt and aborts requests when changing workspace', async () => {
    const requests: Array<{ url: string; signal?: AbortSignal }> = [];
    stubFetch(vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      requests.push({ url, signal: init?.signal as AbortSignal | undefined });
      if (url.endsWith('/keys')) return Promise.resolve(jsonResponse({ data: [{ id: 'key-a', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] }));
      if (url === '/v1/chat/completions') return new Promise<Response>((_resolve, reject) => {
        init?.signal?.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError')), { once: true });
      });
      return Promise.reject(new Error(`Unexpected request: ${url}`));
    }));
    function WorkspacePlayground() {
      const { workspace = '' } = useParams();
      return <PlaygroundView key={workspace} token="admin-session" models={['fast', 'strong']} initialScope={{ organizationId: workspace, workspaceId: workspace, workspaceName: workspace }} />;
    }
    const user = userEvent.setup();
    render(<SidebarProvider><MemoryRouter initialEntries={['/workspaces/workspace-a/playground']}>
      <Link to="/workspaces/workspace-b/playground">Switch workspace</Link>
      <Routes><Route path="/workspaces/:workspace/playground" element={<WorkspacePlayground />} /></Routes>
    </MemoryRouter></SidebarProvider>);
    await addComparisonModel(user);
    await setWorkspaceKey(user);
    await user.click(screen.getByLabelText('Prompt for all selected models'));
    await user.paste('Only for workspace A.');
    await user.click(screen.getByRole('button', { name: 'Send to 2 models' }));
    await waitFor(() => expect(requests.filter(request => request.url === '/v1/chat/completions')).toHaveLength(2));
    const calls = requests.filter(request => request.url === '/v1/chat/completions');
    await user.click(screen.getByRole('link', { name: 'Switch workspace' }));
    expect((screen.getByLabelText('Prompt for all selected models') as HTMLTextAreaElement).value).toBe('');
    expect(calls.every(request => request.signal?.aborted)).toBe(true);
  });
});

it('archives and restores backend history without deleting conversation content', async () => {
  const item = {id:'saved',prompt:'Saved diagnosis',createdAt:1,results:[]};
  let archived = false; const mutations: boolean[] = [];
  stubChatFetch(vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
    const url=String(input);
    if(url.endsWith('/saved/archive')) { archived=JSON.parse(String(init?.body)).archived; mutations.push(archived); return new Response(null,{status:204}); }
    if(url.includes('/chats')) return jsonResponse({data: archived===url.endsWith('?archived=true') ? [item] : []});
    return jsonResponse({data:[]});
  }));
  const user=userEvent.setup(); renderPlayground();
  await user.click(await screen.findByRole('button',{name:'Actions for Saved diagnosis'}));
  await user.click(screen.getByRole('menuitem',{name:'Archive',exact:true}));
  await screen.findByText('Chat archived.');
  expect(screen.queryByRole('button',{name:'Actions for Saved diagnosis'})).toBeNull();
  await user.click(screen.getByRole('button',{name:'Archived sessions',exact:true}));
  const dialog=screen.getByRole('dialog',{name:'Archived sessions'});
  await user.click(await within(dialog).findByRole('button',{name:'Restore Saved diagnosis'}));
  await within(dialog).findByText('No archived chats');
  await user.click(within(dialog).getByRole('button',{name:'Close',exact:true}));
  expect(screen.getByRole('button',{name:'Actions for Saved diagnosis'})).toBeTruthy();
  expect(mutations).toEqual([true,false]);
});

it('keeps active history when archive is rejected', async () => {
  const item={id:'saved',prompt:'Retained diagnosis',createdAt:1,results:[]};
  stubChatFetch(vi.fn(async(input:RequestInfo|URL)=>String(input).endsWith('/archive') ? new Response(null,{status:403}) : jsonResponse({data:[item]})));
  const user=userEvent.setup(); renderPlayground();
  await user.click(await screen.findByRole('button',{name:'Actions for Retained diagnosis'}));
  await user.click(screen.getByRole('menuitem',{name:'Archive',exact:true}));
  await screen.findByText('Could not archive this chat. Try again from its history menu.');
  expect(screen.getByRole('button',{name:'Actions for Retained diagnosis'})).toBeTruthy();
});

it('keeps archived content when restore fails and distinguishes archive read errors', async () => {
  const item={id:'saved',prompt:'Archived diagnosis',createdAt:1,results:[]};
  let readFails=true;
  stubChatFetch(vi.fn(async(input:RequestInfo|URL)=>{
    const url=String(input);
    if(url.endsWith('/archive')) return new Response(null,{status:503});
    if(url.endsWith('?archived=true')) return readFails ? new Response(null,{status:503}) : jsonResponse({data:[item]});
    return jsonResponse({data:[]});
  }));
  const user=userEvent.setup();renderPlayground();
  await screen.findByRole('button',{name:'Chat settings',exact:true});
  await user.click(screen.getByRole('button',{name:'Archived sessions',exact:true}));
  let dialog=screen.getByRole('dialog',{name:'Archived sessions'});
  await within(dialog).findByText('Could not load archived chats.');
  expect(within(dialog).queryByText('No archived chats')).toBeNull();
  readFails=false;
  await user.click(within(dialog).getByRole('button',{name:'Retry',exact:true}));
  expect(screen.getByRole('dialog',{name:'Archived sessions'})).toBe(dialog);
  await user.click(await within(dialog).findByRole('button',{name:'Restore Archived diagnosis'}));
  await within(dialog).findByText('Could not restore this chat. Try again.');
  expect(within(dialog).getByText('Archived diagnosis')).toBeTruthy();
  expect(within(dialog).getByRole('button',{name:'Restore Archived diagnosis'})).toBeTruthy();
});

it('persists existing chat settings on panel dismissal without sending another message', async () => {
 serverChats.clear();
 const url='/api/v1/workspaces/workspace-a/chats/settings-only';
 const originalResponse={model:'fast',content:'Original answer',phase:'complete',elapsedMs:10,promptTokens:1,completionTokens:1,totalTokens:2,attemptId:null,error:null};
 serverChats.set(url,{id:'settings-only',prompt:'Saved conversation',createdAt:1,results:[originalResponse],settings:{systemPrompt:'',maxTokens:512,temperature:0.7,logPayloads:true}});
 stubFetch(vi.fn(async ()=>jsonResponse({data:[]})));
 const successfulFetch=fetch;let failSave=true;
 stubChatFetch(vi.fn((input:RequestInfo | URL,init?:RequestInit)=>{
  if (init?.method==='PUT' && failSave) {failSave=false;return Promise.resolve(new Response('{}',{status:503}));}
  return successfulFetch(input,init);
 }));
 const view=renderPlayground();const user=userEvent.setup();
 await screen.findByRole('link',{name:'Saved conversation'});
 await user.click(screen.getByRole('button',{name:'Chat settings'}));
 await user.clear(screen.getByLabelText('Max output tokens'));
 await user.type(screen.getByLabelText('Max output tokens'),'2048');
 await user.click(screen.getByRole('checkbox',{name:'Save payloads in Logs'}));
 await user.click(screen.getByRole('button',{name:'Close chat settings'}));
 await screen.findByText('Could not save chat settings. Your changes are still here.');
 expect((screen.getByLabelText('Max output tokens') as HTMLInputElement).value).toBe('2048');
 await user.click(screen.getByRole('button',{name:'Retry saving settings'}));
 await waitFor(()=>expect((serverChats.get(url) as {settings:{maxTokens:number}}).settings.maxTokens).toBe(2048));
 expect(serverChats.get(url)).toMatchObject({prompt:'Saved conversation',results:[originalResponse],settings:{logPayloads:false}});
 view.unmount();renderPlayground();
 await screen.findByRole('link',{name:'Saved conversation'});
 expect(screen.getByText('Original answer')).toBeTruthy();
 await user.click(screen.getByRole('button',{name:'Chat settings'}));
 expect((screen.getByLabelText('Max output tokens') as HTMLInputElement).value).toBe('2048');
 expect(screen.getByRole('checkbox',{name:'Save payloads in Logs'}).getAttribute('aria-checked')).toBe('false');
});

it('does not create an empty history entry when changing settings in an unsent draft', async () => {
 serverChats.clear();
 const reads=vi.fn(async ()=>jsonResponse({data:[]}));
 stubFetch(reads);
 renderPlayground();const user=userEvent.setup();
 await screen.findByRole('button',{name:'Chat settings',exact:true});
 await user.click(screen.getByRole('button',{name:'Chat settings'}));
 await user.clear(screen.getByLabelText('Max output tokens'));
 await user.type(screen.getByLabelText('Max output tokens'),'2048');
 await user.click(screen.getByRole('button',{name:'Close chat settings'}));
 expect(serverChats.size).toBe(0);
 expect(screen.getByText('No sessions yet')).toBeTruthy();
 expect(screen.queryByRole('dialog',{name:'Chat settings'})).toBeNull();
 await user.click(screen.getByRole('button',{name:'Chat settings'}));
 expect((screen.getByLabelText('Max output tokens') as HTMLInputElement).value).toBe('2048');
});

it('offers catalog retry without misleading provider setup on catalog failure', async () => {
 serverChats.clear();stubFetch(vi.fn(async()=>jsonResponse({data:[]})));
 const retry=vi.fn(async()=>{});
 render(<SidebarProvider><MemoryRouter><PlaygroundView token="test" models={[]} modelsError="Could not load the model catalog." onRetryModels={retry} initialScope={scope}/></MemoryRouter></SidebarProvider>);
 const user=userEvent.setup();
 expect(screen.getByRole('alert').textContent).toContain('Could not load the model catalog.');
 expect(screen.queryByRole('link',{name:'Connect provider'})).toBeNull();
 expect(screen.queryByRole('heading',{name:'Connect a provider to start'})).toBeNull();
 await user.click(screen.getByRole('button',{name:'Retry model catalog'}));
 expect(retry).toHaveBeenCalledTimes(1);
});

it('does not mistake a loading catalog for an empty installation', async () => {
 serverChats.clear();stubFetch(vi.fn(async()=>jsonResponse({data:[]})));
 render(<SidebarProvider><MemoryRouter><PlaygroundView token="test" models={[]} modelsLoading initialScope={scope}/></MemoryRouter></SidebarProvider>);
 expect(screen.getByText('Loading model catalog…')).toBeTruthy();
 expect(screen.queryByRole('link',{name:'Connect provider'})).toBeNull();
});


it('keeps a cleared temperature invalid until the user enters a value', async () => {
 serverChats.clear();stubFetch(vi.fn(async()=>jsonResponse({data:[]})));
 renderPlayground();const user=userEvent.setup();
 await screen.findByRole('button',{name:'Chat settings',exact:true});
 await user.click(screen.getByRole('button',{name:'Chat settings',exact:true}));
 const field=screen.getByLabelText('Temperature') as HTMLInputElement;
 await user.clear(field);
 expect(field.value).toBe('');
 expect(field.getAttribute('aria-invalid')).toBe('true');
 expect(screen.getByRole('alert').textContent).toContain('Enter a temperature from 0 to 2.');
 await user.click(screen.getByRole('button',{name:'Close chat settings'}));
 expect(screen.getByRole('heading',{name:'Chat settings'})).toBeTruthy();
 await user.type(field,'0.4');
 await user.click(screen.getByRole('button',{name:'Close chat settings'}));
 await waitFor(()=>expect(screen.queryByRole('heading',{name:'Chat settings'})).toBeNull());
 await user.click(screen.getByRole('button',{name:'Chat settings',exact:true}));
 expect((screen.getByLabelText('Temperature') as HTMLInputElement).value).toBe('0.4');
});

 it('keeps empty Chat setup guidance within customer permissions', async () => {
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url.endsWith('/keys')) return jsonResponse({ data: [{ id: 'key-video', slug: 'video-only', name: 'Video only', allowed_models: ['video/fast'], revoked: false, expired: false }] });
    if (url === '/v1/video/models') return jsonResponse({ data: [{ id: 'video/fast' }] });
    return jsonResponse({ data: [] });
  }));
  renderPlayground([]);
  expect(await screen.findByRole('heading', {name: 'What would you like to create?'})).toBeTruthy();
  expect(screen.getByText('No text models are available. Ask a platform administrator to add a model route to the catalog.')).toBeTruthy();
  expect(await screen.findByRole('link',{name:'Video',exact:true})).toBeTruthy();
  expect(screen.queryByRole('link', {name: 'Connect provider'})).toBeNull();
 });

it.each([
  ['length','Output limit reached'],
  ['content_filter','Output filtered'],
  ['tool_calls','Tool action required'],
  [null,'Response ended'],
  ['future_unknown_reason','Response ended'],
])('preserves model termination reason %s through saved chat reload', async (reason,label) => {
  stubFetch(vi.fn(async (url: string) => {
    if(url.endsWith('/keys'))return jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['fast'],revoked:false,expired:false}]});
    if(url.endsWith('/chat/completions'))return streamResponse('fast',4,'attempt-outcome',reason);
    return jsonResponse({data:[]});
  }));
  const user=userEvent.setup();
  const view=renderPlayground(['fast']);
  await screen.findByRole('button',{name:'API key: Default'});
  const prompt=screen.getByRole('textbox',{name:'Prompt for all selected models'});
  await waitFor(()=>expect((prompt as HTMLTextAreaElement).disabled).toBe(false));
  await user.type(prompt,'Completion outcome');
  await user.click(screen.getByRole('button',{name:'Send to 1 model'}));
  await screen.findByText(label);
  expect(screen.queryByText('Complete')).toBeNull();
  await waitFor(()=>expect([...serverChats.values()].some(value=>JSON.stringify(value).includes('"finishReason":'+JSON.stringify(reason)))).toBe(true));
  view.unmount();
  localStorage.clear();
  renderPlayground(['fast']);
  await screen.findByText(label);
});

it('keeps legacy unknown routes available without automatically recommending them as Chat models', async () => {
  stubFetch(vi.fn(async()=>jsonResponse({data:[]})));
  const user=userEvent.setup();
  render(<SidebarProvider><MemoryRouter initialEntries={['/generations?new=1']}>
    <PlaygroundView token="admin-session" models={['unknown','fast']} unverifiedModels={['unknown']} initialScope={scope}/>
  </MemoryRouter></SidebarProvider>);
  const picker=await screen.findByRole('button',{name:'Edit comparison models (1 selected)'});
  await waitFor(()=>expect((picker as HTMLButtonElement).disabled).toBe(false));
  await user.click(screen.getByRole('button',{name:'Choose models',exact:true}));
  const legacy=await screen.findByRole('button',{name:/unknown.*Chat support unverified/});
  expect(legacy.getAttribute('aria-pressed')).toBe('false');
  await user.click(legacy);
  expect(legacy.getAttribute('aria-pressed')).toBe('true');
  expect(screen.getByText(/Chat support is unverified for unknown/)).toBeTruthy();
  expect(vi.mocked(fetch).mock.calls.some(([path])=>String(path).includes('/v1/chat/completions'))).toBe(false);
});

it('copies original Markdown including continued and nested list syntax',async()=>{
  const content='195. Continue.\n196. Verify.\n     - Nested detail\n\n> Keep this quote.\n\n```js\nconst step = 195;\n```';
  const item={id:'copy-list',prompt:'List fidelity',createdAt:1,results:[{model:'fast',content,phase:'complete',finishReason:'stop',elapsedMs:1,promptTokens:1,completionTokens:1,totalTokens:2,error:null}]};
  stubChatFetch(vi.fn(async()=>jsonResponse({data:[item]})));
  const user=userEvent.setup();
  const write=vi.spyOn(navigator.clipboard,'writeText').mockResolvedValue();
  renderPlayground();
  await user.click(await screen.findByRole('link',{name:'List fidelity'}));
  await user.click(await screen.findByRole('button',{name:'Copy fast response'}));
  await waitFor(()=>expect(write).toHaveBeenCalledWith(content));
  expect(screen.getByText('Copied')).toBeTruthy();
});

it('explains an empty output-limit response without showing a waiting state',async()=>{
  stubFetch(vi.fn(async(url:string)=>{
    if(url.endsWith('/keys'))return jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['fast'],revoked:false,expired:false}]});
    if(url.endsWith('/chat/completions'))return new Response('data: {"choices":[{"delta":{},"finish_reason":"length"}]}\n\ndata: [DONE]\n\n',{headers:{'content-type':'text/event-stream'}});
    return jsonResponse({data:[]});
  }));
  const user=userEvent.setup();renderPlayground(['fast']);
  await screen.findByRole('button',{name:'API key: Default'});
  const prompt=screen.getByRole('textbox',{name:'Prompt for all selected models'});
  await waitFor(()=>expect(prompt).toHaveProperty('disabled',false));
  await user.type(prompt,'Empty outcome');await user.click(screen.getByRole('button',{name:'Send to 1 model'}));
  await screen.findByText('Output limit reached');
  expect(screen.getByText('No text output was returned.')).toBeTruthy();
  expect(screen.queryByText('Waiting for a response…')).toBeNull();
});

it('does not carry saved-workspace billing claims over when no workspace key is selected', async () => {
  let resolveKeys!: (response: Response) => void;
  stubFetch(vi.fn((url: string) => url.endsWith('/keys')
    ? new Promise<Response>(resolve => { resolveKeys = resolve; })
    : Promise.resolve(jsonResponse({data:[]}))));
  const user = userEvent.setup();
  renderPlayground(['fast', 'strong']);
  await addComparisonModel(user);
  expect(screen.getByLabelText('Usage billing').textContent).toContain('according to the workspace of your API key');
  expect(screen.getByLabelText('Usage billing').textContent).not.toContain('both Niu credits');
  resolveKeys(jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['*'],revoked:false,expired:false}]}));
  await screen.findByRole('button', {name:'API key: Default'});
  expect(screen.getByLabelText('Usage billing').textContent).toContain('both Niu credits and your own Provider keys');
  expect(screen.getByLabelText('Usage billing').closest('.playground-composer-surface')).toBeNull();
  expect(screen.getByLabelText('Usage billing').closest('form')).toBeNull();
  expect(vi.mocked(fetch).mock.calls.some(([path]) => String(path).endsWith('/chat/completions'))).toBe(false);
});


it('does not substitute an available key for an inaccessible bookmarked key', async () => {
  stubFetch(vi.fn(async (url: string) => url.endsWith('/keys')
    ? jsonResponse({data:[{id:'key-a',slug:'default',name:'Default',allowed_models:['*'],revoked:false,expired:false}]})
    : jsonResponse({data:[]})));
  render(<SidebarProvider><MemoryRouter initialEntries={['/generations?key=unavailable-reference&new=1']}><PlaygroundView token="admin-session" models={['fast']} initialScope={scope}/></MemoryRouter></SidebarProvider>);
  await screen.findByText('This API key is invalid. Choose another or create a new one to continue.');
  expect(screen.queryByRole('button',{name:'API key: Default'})).toBeNull();
  expect((screen.getByRole('button',{name:'Send to 1 model'}) as HTMLButtonElement).disabled).toBe(true);
  expect(vi.mocked(fetch).mock.calls.some(([path])=>String(path).endsWith('/chat/completions'))).toBe(false);
});

it.each(['legacy-id', 'chat-1001'])('directly opens a Chat bookmark outside recent history: %s', async reference => {
  const saved={id:'legacy-id',reference:'chat-1001',prompt:'Older retained conversation',createdAt:1,results:[{model:'fast',content:'Retained answer without usage counters',phase:'complete',finishReason:'stop',elapsedMs:10,error:null}]};
  const direct=vi.fn(async (input:RequestInfo|URL) => {
    const url=String(input);
    if(url.endsWith(`/chats/${reference}`))return jsonResponse({data:saved,revision:'1',archived:false});
    return jsonResponse({data:[]});
  });
  stubChatFetch(direct);
  function LocationProbe(){const location=useLocation();return <output data-testid="reference-location">{location.pathname+location.search+location.hash}</output>;}
  render(<SidebarProvider><MemoryRouter initialEntries={[`/generations?workspace=workspace-a&session=${reference}&keep=1#result`]}><LocationProbe/><PlaygroundView token="admin-session" models={['fast']} initialScope={scope}/></MemoryRouter></SidebarProvider>);
  await screen.findByRole('heading',{name:'Older retained conversation',level:1});
  await waitFor(()=>expect(screen.getByTestId('reference-location').textContent).toBe('/generations/chat-1001?keep=1#result'));
  expect(direct.mock.calls.some(([url])=>String(url).endsWith(`/chats/${reference}`))).toBe(true);
});

it('uses the server reference in a newly saved Chat history link without reloading', async () => {
  stubChatFetch(vi.fn(async (input:RequestInfo|URL, init?:RequestInit) => {
    const url=String(input);
    if(url.endsWith('/keys')) return jsonResponse({data:[{id:'key-a',name:'Default',allowed_models:['fast'],revoked:false,expired:false}]});
    if(url.includes('/chats/') && init?.method==='PUT') return jsonResponse({saved:true,reference:'chat-2048'});
    if(url.endsWith('/chat/completions')) return streamResponse('fast',1,'attempt-reference');
    return jsonResponse({data:[]});
  }));
  renderPlayground(['fast']);
  await screen.findByRole('button',{name:'API key: Default'});
  const prompt=screen.getByLabelText('Prompt for all selected models');
  await waitFor(()=>expect((prompt as HTMLTextAreaElement).disabled).toBe(false));
  await userEvent.type(prompt,'New readable conversation');
  await userEvent.click(screen.getByRole('button',{name:'Send to 1 model'}));
  await screen.findByText('Complete');
  const historyButton=screen.getByRole('button',{name:'Toggle generation history'});
  if(historyButton.getAttribute('aria-expanded')!=='true')await userEvent.click(historyButton);
  const link=await screen.findByRole('link',{name:'New readable conversation'});
  expect(link.getAttribute('href')).toBe('/generations/chat-2048');
});

it('keeps a reloaded model trial on its matching empty draft when chat history exists', async () => {
  const base = '/api/v1/workspaces/workspace-a/chats';
  serverChats.set(`${base}/latest`, { id: 'latest', reference: 'chat-1002', prompt: 'Earlier conversation', createdAt: 200, results: [{ model: 'fast', content: 'Earlier answer', phase: 'complete', elapsedMs: 10, error: null }] });
  serverDrafts.set(`${base}/draft`, { revision: 1, payload: { sessionId: null, prompt: '', models: ['strong'], attachments: [], settings: { systemPrompt: '', maxTokens: 512, temperature: 0.7, logPayloads: true } } });
  stubFetch(vi.fn(async () => jsonResponse({ data: [] })));
  render(<SidebarProvider><MemoryRouter initialEntries={['/generations?model=strong']}><PlaygroundView token="admin-session" models={['fast', 'strong']} initialScope={scope} /></MemoryRouter></SidebarProvider>);
  await screen.findByRole('link', { name: 'Earlier conversation' });
  expect(screen.queryByRole('heading', { name: 'Earlier conversation' })).toBeNull();
  expect(screen.queryByText('Earlier answer')).toBeNull();
});

it('restores the latest or selected conversation cleanly without writing an empty draft when switching chats', async () => {
  const base='/api/v1/workspaces/workspace-a';
  serverChats.set(`${base}/chats/latest`,{id:'latest',reference:'chat-1002',prompt:'Latest conversation',createdAt:200,results:[{model:'fast',content:'Latest answer',phase:'complete',elapsedMs:10,error:null}]});
  serverChats.set(`${base}/chats/older`,{id:'older',reference:'chat-1001',prompt:'Earlier conversation',createdAt:100,results:[{model:'fast',content:'Earlier answer',phase:'complete',elapsedMs:10,error:null}]});
  stubFetch(vi.fn(async()=>jsonResponse({data:[]})));
  const user=userEvent.setup();
  const first=renderPlayground(['fast']);
  await screen.findByRole('heading',{name:'Latest conversation',level:1});
  expect(screen.getByRole('link',{name:'Latest conversation'}).getAttribute('data-active')).toBe('true');
  expect(screen.getByRole('link',{name:'Earlier conversation'}).getAttribute('data-active')).toBe('false');
  await user.click(screen.getByRole('link',{name:'Earlier conversation'}));
  expect(screen.getByRole('heading',{name:'Earlier conversation',level:1})).toBeTruthy();
  expect(screen.getByRole('link',{name:'Earlier conversation'}).getAttribute('data-active')).toBe('true');
  // BC1 (.138): Switching between saved sessions must NEVER persist an empty draft!
  expect(serverDrafts.size).toBe(0);
  first.unmount();
});

it('keeps the unified API key picker stable while loading keys', async () => {
  const resolvers: Array<(response: Response) => void> = [];
  stubFetch(vi.fn((input: RequestInfo | URL) => {
    const url = String(input);
    if (url.endsWith('/keys')) return new Promise<Response>(resolve => { resolvers.push(resolve); });
    return Promise.resolve(jsonResponse({ data: [] }));
  }));
  const user = userEvent.setup();
  renderPlayground(['fast']);
  const trigger = await screen.findByRole('button', { name: /API key: Choose API key/i }) as HTMLButtonElement;
  expect(trigger.getAttribute('aria-busy')).toBe('true');
  expect(trigger.textContent).toContain('Loading keys…');
  await user.click(trigger);
  const menu = await screen.findByRole('menu', { name: /API key:/i });
  expect(menu.textContent).toContain('Loading keys…');
  expect(within(menu).getByRole('menuitem', { name: 'Manage keys' })).toBeTruthy();

  await act(async () => {
    while (resolvers.length > 0) {
      resolvers.shift()!(jsonResponse({ data: [{ id: 'key-a', slug: 'default', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] }));
    }
  });

  await waitFor(() => expect(trigger.getAttribute('aria-busy')).toBeNull());
  expect(trigger.isConnected).toBe(true);
  expect(trigger.textContent).toContain('Default');
  expect(await within(menu).findByRole('menuitemradio', { name: 'Default' })).toBeTruthy();
});

it('offers Choose API key directly inside the blocked composer cover when another active key exists', async () => {
  stubFetch(vi.fn(async (input: RequestInfo | URL) => String(input).endsWith('/keys')
    ? jsonResponse({ data: [{ id: 'key-a', slug: 'default', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] })
    : jsonResponse({ data: [] })));
  const user = userEvent.setup();
  render(<SidebarProvider><MemoryRouter initialEntries={['/generations?key=unavailable-reference&new=1']}><PlaygroundView token="admin-session" models={['fast']} initialScope={scope} /></MemoryRouter></SidebarProvider>);
  const coverMessage = await screen.findByText('This API key is invalid. Choose another or create a new one to continue.');
  const cover = coverMessage.closest('.composer-cover') as HTMLElement;
  expect(cover).toBeTruthy();
  await user.click(within(cover).getByRole('button', { name: 'Choose API key' }));
  const menu = await screen.findByRole('menu', { name: /API key:/i });
  expect(within(menu).getByRole('menuitemradio', { name: 'Default' })).toBeTruthy();
});

it('switches between saved Chat sessions immediately without showing a saving-draft notice', async () => {
  const base = '/api/v1/workspaces/workspace-a';
  serverChats.set(`${base}/chats/latest`, { id: 'latest', reference: 'chat-1002', prompt: 'Latest conversation', createdAt: 200, results: [{ model: 'fast', content: 'Latest answer', phase: 'complete', elapsedMs: 10, error: null }] });
  serverChats.set(`${base}/chats/older`, { id: 'older', reference: 'chat-1001', prompt: 'Earlier conversation', createdAt: 100, results: [{ model: 'fast', content: 'Earlier answer', phase: 'complete', elapsedMs: 10, error: null }] });
  let resolvePut: ((response: Response) => void) | null = null;
  vi.stubGlobal('fetch', vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.endsWith('/chats/drafts')) {
      return Promise.resolve(jsonResponse({ data: { drafts: [] } }));
    }
    if (url.includes('/chats/drafts/') && init?.method === 'PUT') {
      return new Promise<Response>(resolve => { resolvePut = resolve; });
    }
    if (url.includes('/chats')) {
      if (!url.endsWith('/chats')) {
        const saved = serverChats.get(url);
        return Promise.resolve(saved ? jsonResponse({ data: saved }) : new Response(null, { status: 404 }));
      }
      return Promise.resolve(jsonResponse({ data: [...serverChats.entries()].filter(([k]) => k.startsWith(url + '/')).map(([, v]) => v) }));
    }
    return Promise.resolve(jsonResponse({ data: [] }));
  }));
  const user = userEvent.setup();
  renderPlayground(['fast']);
  await screen.findByRole('heading', { name: 'Latest conversation', level: 1 });
  await user.click(screen.getByRole('link', { name: 'Earlier conversation' }));
  expect(screen.getByRole('heading', { name: 'Earlier conversation', level: 1 })).toBeTruthy();
  expect(screen.queryByText('Saving draft before leaving…')).toBeNull();
  expect(screen.queryByText('Loading saved draft…')).toBeNull();
  if (resolvePut) resolvePut(jsonResponse({ data: { payload: null, revision: 1 } }));
});

describe('Playground reasoning, stream_options, and default temperature ergonomics', () => {
  it('omits temperature when untouched, sends stream_options.include_usage, and renders streaming reasoning in a collapsible Thinking panel', async () => {
    const encoder = new TextEncoder();
    const sentBodies: Array<Record<string, unknown>> = [];
    let pushAnswer!: () => void;
    const answerGate = new Promise<void>(resolve => { pushAnswer = resolve; });

    stubFetch(vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith('/keys')) {
        return jsonResponse({ data: [{ id: 'key-a', slug: 'default', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] });
      }
      if (url === '/v1/chat/completions') {
        sentBodies.push(JSON.parse(String(init?.body ?? '{}')));
        const stream = new ReadableStream<Uint8Array>({
          async start(controller) {
            controller.enqueue(encoder.encode(`data: ${JSON.stringify({ choices: [{ delta: { reasoning_content: 'Step 1: analyze input.' } }] })}\n\n`));
            await answerGate;
            controller.enqueue(encoder.encode(`data: ${JSON.stringify({ choices: [{ delta: { content: 'Final answer: 42.' }, finish_reason: 'stop' }] })}\n\n`));
            controller.enqueue(encoder.encode(`data: ${JSON.stringify({ choices: [], usage: { prompt_tokens: 10, completion_tokens: 20, total_tokens: 30 } })}\n\n`));
            controller.enqueue(encoder.encode('data: [DONE]\n\n'));
            controller.close();
          },
        });
        return new Response(stream, { headers: { 'content-type': 'text/event-stream', 'x-niu-attempt-id': 'att-reason-1' } });
      }
      if (url.includes('/requests/att-reason-1')) {
        return jsonResponse({ data: { attempt_id: 'att-reason-1', customer_charge_status: 'owner_funded', customer_charge_nanos: null, customer_charge_currency: null } });
      }
      return jsonResponse({ data: [] });
    }));

    const user = userEvent.setup();
    renderPlayground(['fast']);
    await setWorkspaceKey(user);

    await user.type(await screen.findByLabelText('Prompt for all selected models'), 'Solve 6 * 7');
    await user.click(screen.getByRole('button', { name: 'Send to 1 model' }));

    // Reasoning text streams live into the open Thinking panel before final answer arrives
    expect(await screen.findByText('Step 1: analyze input.')).toBeTruthy();
    expect(screen.getByRole('button', { name: /Thinking…/ })).toBeTruthy();

    // Verify request body omitted temperature and max_completion_tokens and included stream_options.include_usage
    expect(sentBodies).toHaveLength(1);
    expect(sentBodies[0].stream).toBe(true);
    expect(sentBodies[0].stream_options).toEqual({ include_usage: true });
    expect('temperature' in sentBodies[0]).toBe(false);
    expect('max_completion_tokens' in sentBodies[0]).toBe(false);

    // Release final answer -> Thinking panel collapses automatically, answer renders, and panel can be re-expanded
    pushAnswer();
    expect(await screen.findByText('Final answer: 42.')).toBeTruthy();
    const toggle = screen.getByRole('button', { name: 'Thinking' });
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    await user.click(toggle);
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    expect(screen.getByText('Step 1: analyze input.')).toBeTruthy();
  });

  it('renders buffered (non-streaming) message.reasoning inside the collapsible Thinking panel', async () => {
    stubFetch(vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith('/keys')) {
        return jsonResponse({ data: [{ id: 'key-a', slug: 'default', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] });
      }
      if (url === '/v1/chat/completions') {
        return jsonResponse(
          {
            choices: [{ message: { reasoning: 'Checked edge cases.', content: 'All clear.' }, finish_reason: 'stop' }],
            usage: { prompt_tokens: 5, completion_tokens: 8, total_tokens: 13 },
          },
          { 'x-niu-attempt-id': 'att-buf-1' },
        );
      }
      if (url.includes('/requests/att-buf-1')) {
        return jsonResponse({ data: { attempt_id: 'att-buf-1', customer_charge_status: 'owner_funded', customer_charge_nanos: null, customer_charge_currency: null } });
      }
      return jsonResponse({ data: [] });
    }));

    const user = userEvent.setup();
    renderPlayground(['fast']);
    await setWorkspaceKey(user);

    await user.type(await screen.findByLabelText('Prompt for all selected models'), 'Check buffered reasoning');
    await user.click(screen.getByRole('button', { name: 'Send to 1 model' }));

    expect(await screen.findByText('All clear.')).toBeTruthy();
    const toggle = screen.getByRole('button', { name: 'Thinking' });
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    await user.click(toggle);
    expect(screen.getByText('Checked edge cases.')).toBeTruthy();
  });

  it('omits max_completion_tokens by default, resets overrides via Use default, and renders sandboxed live preview for HTML responses', async () => {
    const sentBodies: Array<Record<string, unknown>> = [];
    const snakeHtml = 'Here is a playable game:\n```html\n<!DOCTYPE html><html><head><title>Playable Snake</title></head><body><canvas id="snake"></canvas><script>window.__ok = true;</script></body></html>\n```';
    stubFetch(vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith('/keys')) {
        return jsonResponse({ data: [{ id: 'key-a', slug: 'default', name: 'Default', allowed_models: ['*'], revoked: false, expired: false }] });
      }
      if (url === '/v1/chat/completions') {
        sentBodies.push(JSON.parse(String(init?.body ?? '{}')));
        return jsonResponse(
          {
            choices: [{ message: { content: snakeHtml }, finish_reason: 'stop' }],
            usage: { prompt_tokens: 12, completion_tokens: 240, total_tokens: 252 },
          },
          { 'x-niu-attempt-id': 'att-html-1' },
        );
      }
      if (url.includes('/requests/att-html-1')) {
        return jsonResponse({ data: { attempt_id: 'att-html-1', customer_charge_status: 'owner_funded', customer_charge_nanos: null, customer_charge_currency: null } });
      }
      return jsonResponse({ data: [] });
    }));

    const user = userEvent.setup();
    renderPlayground(['fast']);
    await setWorkspaceKey(user);

    // Override then reset Max output tokens back to Model default
    await user.click(screen.getByRole('button', { name: 'Chat settings' }));
    const maxTokensInput = screen.getByLabelText('Max output tokens') as HTMLInputElement;
    expect(maxTokensInput.value).toBe('');
    await user.type(maxTokensInput, '2048');
    expect(maxTokensInput.value).toBe('2048');
    await user.click(screen.getByRole('button', { name: 'Use default max output tokens' }));
    expect(maxTokensInput.value).toBe('');
    await user.click(screen.getByRole('button', { name: 'Close chat settings' }));

    await user.click(screen.getByRole('button', { name: /Snake game/i }));
    await user.click(screen.getByRole('button', { name: 'Send to 1 model' }));

    const iframe = await screen.findByTitle('Live preview for fast');
    expect(iframe.getAttribute('sandbox')).toBe('allow-scripts');
    expect(iframe.getAttribute('referrerpolicy')).toBe('no-referrer');
    expect(iframe.getAttribute('srcdoc')).toContain('Playable Snake');
    expect(sentBodies).toHaveLength(1);
    expect('max_completion_tokens' in sentBodies[0]).toBe(false);

    await user.click(screen.getByRole('button', { name: 'Response' }));
    expect(screen.getByText(/Here is a playable game:/)).toBeTruthy();
  });
});
