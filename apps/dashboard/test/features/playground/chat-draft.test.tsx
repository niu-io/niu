import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import {
  useChatDraft,
  type ChatDraft,
  type SavedChatDraft,
} from '../../../app/features/playground/useChatDraft';

const empty: ChatDraft = {
  sessionId: null,
  prompt: '',
  models: ['qwen2.5-0.5b-instruct'],
  attachments: [],
  settings: { systemPrompt: '', maxTokens: null, temperature: 0.7, logPayloads: true },
};

const args = { token: 'member', endpoint: '/drafts', identity: 'first', enabled: true };

function createMockDraftServer() {
  const store = new Map<string, SavedChatDraft>();
  let tick = 1_797_300_000_000;
  const requests = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    const method = init?.method ?? 'GET';
    if (method === 'GET' && url === '/drafts') {
      const drafts = [...store.values()].sort(
        (a, b) => Date.parse(b.updated_at) - Date.parse(a.updated_at),
      );
      return Response.json({ data: { drafts } });
    }
    const match = /^\/drafts\/([^?]+)(?:\?expected_revision=(\d+))?$/.exec(url);
    if (match && method === 'PUT') {
      const id = decodeURIComponent(match[1]);
      const body = JSON.parse(String(init?.body ?? '{}')) as {
        expected_revision: number;
        payload: ChatDraft;
      };
      const existing = store.get(id);
      if (body.expected_revision === 0 && existing) {
        return new Response(null, { status: 409 });
      }
      if (body.expected_revision > 0 && (!existing || existing.revision !== body.expected_revision)) {
        return new Response(null, { status: 409 });
      }
      tick += 1000;
      const iso = new Date(tick).toISOString();
      const saved: SavedChatDraft = {
        id,
        session_id: body.payload.sessionId,
        payload: body.payload,
        revision: (existing?.revision ?? 0) + 1,
        created_at: existing?.created_at ?? iso,
        updated_at: iso,
        expires_at: new Date(tick + 30 * 86_400_000).toISOString(),
      };
      store.set(id, saved);
      return Response.json({ data: { draft: saved, draft_count: store.size } });
    }
    if (match && method === 'DELETE') {
      const id = decodeURIComponent(match[1]);
      const expected = match[2] ? Number(match[2]) : null;
      const existing = store.get(id);
      if (existing && expected !== null && existing.revision !== expected) {
        return new Response(null, { status: 409 });
      }
      store.delete(id);
      return Response.json({ data: { deleted: true, draft_count: store.size } });
    }
    return new Response(null, { status: 404 });
  });
  return { store, requests };
}

describe('BC1 durable multi-draft composer persistence (.138)', () => {
  it('never writes an empty draft on open, hydration, or re-entry restore (374–375)', async () => {
    const server = createMockDraftServer();
    vi.stubGlobal('fetch', server.requests);

    // 1. Opening an empty composer & hydrating models must issue ZERO PUT requests.
    const restore = vi.fn((drafts: SavedChatDraft[]) =>
      drafts[0] ? { draft: drafts[0] } : null,
    );
    const view = renderHook(
      ({ value }) => useChatDraft({ ...args, value, restore }),
      { initialProps: { value: { ...empty, models: [] } } },
    );
    await waitFor(() => expect(view.result.current.ready).toBe(true));
    // Simulate catalog default model hydration without user edit
    view.rerender({ value: empty });
    await act(async () => {
      await new Promise(resolve => setTimeout(resolve, 600));
    });
    expect(server.requests.mock.calls.filter(([, init]) => init?.method === 'PUT')).toHaveLength(0);
    expect(view.result.current.saved).toBe(false);

    // 2. Genuine user edit saves once and confirms saved ONLY after server responds.
    const edited: ChatDraft = {
      ...empty,
      prompt: '帮我总结今天的进展。',
      attachments: [{ name: 'note.md', type: 'text', content: 'Draft context' }],
      settings: { ...empty.settings, systemPrompt: 'Be precise', temperature: 0.3 },
    };
    act(() => {
      view.result.current.markEdited();
    });
    view.rerender({ value: edited });
    await act(async () => {
      expect(await view.result.current.flush()).toBe(true);
    });
    expect(server.store.size).toBe(1);
    expect(view.result.current.saved).toBe(true);
    expect(server.requests.mock.calls.filter(([, init]) => init?.method === 'PUT')).toHaveLength(1);
    view.unmount();

    // 3. Re-entry restores the saved draft and issues ZERO PUT requests even before state settles!
    const freshRestore = vi.fn((drafts: SavedChatDraft[]) =>
      drafts[0] ? { draft: drafts[0] } : null,
    );
    const fresh = renderHook(
      ({ value }) => useChatDraft({ ...args, value, restore: freshRestore }),
      { initialProps: { value: empty } },
    );
    await waitFor(() => expect(fresh.result.current.ready).toBe(true));
    expect(freshRestore).toHaveBeenCalledTimes(1);
    expect(fresh.result.current.saved).toBe(true);
    await act(async () => {
      await new Promise(resolve => setTimeout(resolve, 600));
    });
    // ZERO additional PUTs and server still holds the full 10-char draft!
    expect(server.requests.mock.calls.filter(([, init]) => init?.method === 'PUT')).toHaveLength(1);
    expect([...server.store.values()][0].payload.prompt).toBe('帮我总结今天的进展。');
  });

  it('automatically keeps BOTH drafts when two windows diverge from the same restored draft without conflict alerts (376–378)', async () => {
    const server = createMockDraftServer();
    vi.stubGlobal('fetch', server.requests);

    // Seed one existing draft on the server
    const seedId = '11111111-1111-4111-8111-111111111111';
    server.store.set(seedId, {
      id: seedId,
      session_id: null,
      payload: { ...empty, prompt: '初始草稿' },
      revision: 1,
      created_at: '2026-12-15T02:00:00.000Z',
      updated_at: '2026-12-15T02:00:00.000Z',
      expires_at: '2027-01-14T02:00:00.000Z',
    });

    const tab1 = renderHook(
      ({ value }) =>
        useChatDraft({
          ...args,
          value,
          restore: drafts => (drafts[0] ? { draft: drafts[0] } : null),
        }),
      { initialProps: { value: { ...empty, prompt: '初始草稿' } } },
    );
    const tab2 = renderHook(
      ({ value }) =>
        useChatDraft({
          ...args,
          value,
          restore: drafts => (drafts[0] ? { draft: drafts[0] } : null),
        }),
      { initialProps: { value: { ...empty, prompt: '初始草稿' } } },
    );
    await waitFor(() => expect(tab1.result.current.ready && tab2.result.current.ready).toBe(true));

    // Tab 1 edits and saves rev 1 -> 2
    act(() => tab1.result.current.markEdited());
    tab1.rerender({ value: { ...empty, prompt: '帮我总结今天的进展。' } });
    await act(async () => {
      expect(await tab1.result.current.flush()).toBe(true);
    });

    // Tab 2 edits differently (holds stale rev 1) -> hits 409 -> automatically forks into distinct draft!
    act(() => tab2.result.current.markEdited());
    tab2.rerender({ value: { ...empty, prompt: '整理会议记录，列出下一步行动。' } });
    await act(async () => {
      expect(await tab2.result.current.flush()).toBe(true);
    });

    expect(tab2.result.current.conflict).toBe(false);
    expect(tab2.result.current.error).toBe('');
    expect(tab2.result.current.saved).toBe(true);
    expect(tab2.result.current.draftCount).toBe(2);
    expect(server.store.size).toBe(2);
    const prompts = [...server.store.values()].map(d => d.payload.prompt).sort();
    expect(prompts).toEqual(['帮我总结今天的进展。', '整理会议记录，列出下一步行动。']);
  });

  it('keeps edits in memory during network interruption and auto-retries on online reconnect (379)', async () => {
    const server = createMockDraftServer();
    let offline = false;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        if (offline && init?.method === 'PUT') {
          throw new TypeError('Failed to fetch');
        }
        return server.requests(input, init);
      }),
    );

    const view = renderHook(
      ({ value }) => useChatDraft({ ...args, value, restore: () => null }),
      { initialProps: { value: empty } },
    );
    await waitFor(() => expect(view.result.current.ready).toBe(true));

    offline = true;
    act(() => view.result.current.markEdited());
    view.rerender({ value: { ...empty, prompt: '断网期间继续输入的内容' } });
    await act(async () => {
      expect(await view.result.current.flush()).toBe(false);
    });
    expect(view.result.current.ready).toBe(true);
    expect(view.result.current.offlinePending).toBe(true);
    expect(view.result.current.saved).toBe(false);
    expect(view.result.current.hasUnsavedChanges()).toBe(true);

    // Restore connectivity -> online event triggers automatic persistence!
    offline = false;
    act(() => {
      window.dispatchEvent(new Event('online'));
    });
    await waitFor(() => expect(view.result.current.saved).toBe(true));
    expect(view.result.current.offlinePending).toBe(false);
    expect([...server.store.values()][0].payload.prompt).toBe('断网期间继续输入的内容');
  });

  it('ignores another account’s late draft read and never leaks across identities', async () => {
    let finish!: (response: Response) => void;
    const restore = vi.fn(() => null);
    vi.stubGlobal(
      'fetch',
      vi.fn((input: RequestInfo | URL) =>
        String(input) === '/first'
          ? new Promise<Response>(resolve => {
              finish = resolve;
            })
          : Promise.resolve(Response.json({ data: { drafts: [] } })),
      ),
    );
    const view = renderHook(
      ({ identity, endpoint }) => useChatDraft({ ...args, identity, endpoint, value: empty, restore }),
      { initialProps: { identity: 'first', endpoint: '/first' } },
    );
    view.rerender({ identity: 'second', endpoint: '/second' });
    await waitFor(() => expect(view.result.current.ready).toBe(true));
    await act(async () => {
      finish(
        Response.json({
          data: {
            drafts: [
              {
                id: '22222222-2222-4222-8222-222222222222',
                session_id: null,
                payload: { ...empty, prompt: 'Private old draft' },
                revision: 1,
                created_at: '2026-12-15T02:00:00.000Z',
                updated_at: '2026-12-15T02:00:00.000Z',
                expires_at: '2027-01-14T02:00:00.000Z',
              },
            ],
          },
        }),
      );
    });
    expect(view.result.current.drafts).toHaveLength(0);
  });

  it('clears only the exact consumed draft revision on send and refuses zero maxTokens', async () => {
    const server = createMockDraftServer();
    vi.stubGlobal('fetch', server.requests);
    const view = renderHook(
      ({ value }) => useChatDraft({ ...args, value, restore: () => null }),
      { initialProps: { value: empty } },
    );
    await waitFor(() => expect(view.result.current.ready).toBe(true));

    // Zero maxTokens is refused client-side without PUT
    act(() => view.result.current.markEdited());
    view.rerender({ value: { ...empty, prompt: 'Zero limit', settings: { ...empty.settings, maxTokens: 0 } } });
    await act(async () => {
      expect(await view.result.current.flush()).toBe(false);
    });
    expect(server.store.size).toBe(0);

    // Valid null maxTokens saves
    view.rerender({ value: { ...empty, prompt: 'Sent prompt', settings: { ...empty.settings, maxTokens: null } } });
    await act(async () => {
      expect(await view.result.current.flush()).toBe(true);
    });
    const ticket = view.result.current.captureTicket();
    expect(ticket).toBeTruthy();
    expect(server.store.size).toBe(1);

    // Another draft on the server stays untouched when consuming ticket
    const otherId = '33333333-3333-4333-8333-333333333333';
    server.store.set(otherId, {
      id: otherId,
      session_id: null,
      payload: { ...empty, prompt: 'Second untouched draft' },
      revision: 1,
      created_at: '2026-12-15T02:00:00.000Z',
      updated_at: '2026-12-15T02:00:00.000Z',
      expires_at: '2027-01-14T02:00:00.000Z',
    });

    await act(async () => {
      expect(await view.result.current.consumeSentDraft(ticket!)).toBe(true);
    });
    expect(server.store.size).toBe(1);
    expect(server.store.has(otherId)).toBe(true);
  });
});
