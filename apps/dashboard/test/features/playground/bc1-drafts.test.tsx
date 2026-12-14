// @vitest-environment jsdom
import { webcrypto } from 'node:crypto';
import { act, cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { SidebarProvider } from '../../../app/components/ui/sidebar';
import GenerationsLayout from '../../../app/features/generations/GenerationsLayout';
import PlaygroundView from '../../../app/features/playground/components/PlaygroundView';
import type { SavedChatDraft } from '../../../app/features/playground/useChatDraft';
import { saveLocale } from '../../../app/shell/ui-locale';

const mockDashboardContext = {
  token: 'member-session',
  organization: 'org-1',
  workspace: {
    id: 'ws-1',
    organization_id: 'org-1',
    name: 'Studio West',
    slug: 'studio-west',
    active_key_count: 0,
  },
  workspaces: [
    {
      id: 'ws-1',
      organization_id: 'org-1',
      name: 'Studio West',
      slug: 'studio-west',
      active_key_count: 0,
    },
  ],
  models: [
    {
      id: 'qwen2.5-0.5b-instruct',
      name: 'Qwen2.5 0.5B Instruct',
      billing_source: 'niu_credits',
      customer_pricing: {
        currency: 'USD',
        prompt_rate: '1000000000',
        completion_rate: '2000000000',
        context_tiers: [],
      },
    },
  ],
  chatKeys: [],
  session: {
    kind: 'operator',
    operator: { id: 'op-1', name: 'Alice', email: 'alice@example.com' },
    permissions: { read: true, write: true },
  },
  rememberChatKey: vi.fn(),
  reloadWorkspaces: vi.fn(),
};

vi.mock('../../../app/shell/dashboard-context', () => ({
  useDashboardContext: () => mockDashboardContext,
  useOptionalDashboardContext: () => mockDashboardContext,
  canManagePlatform: () => false,
}));

vi.mock('../../../app/components/WorkspaceFundingBanner', () => ({
  WorkspaceFundingBanner: () => null,
}));

vi.mock('../../../app/shell/platform-currency', () => ({
  usePlatformCurrency: () => ({ currency: 'USD', billingMode: 'cash' }),
}));

vi.mock('../../../app/features/provider-modules/useWorkspaceVideo', () => ({
  useWorkspaceVideo: () => null,
}));

vi.mock('../../../app/features/generations/useGenerationKeys', () => ({
  useGenerationKeys: () => ({ keys: [], loading: false, error: '' }),
}));

function renderComposer(initialEntry: string) {
  const element = (
    <SidebarProvider>
      <GenerationsLayout>
        <PlaygroundView
          token="member-session"
          models={['qwen2.5-0.5b-instruct']}
          initialScope={{ organizationId: 'org-1', workspaceId: 'ws-1', workspaceName: 'Studio West' }}
        />
      </GenerationsLayout>
    </SidebarProvider>
  );
  const router = createMemoryRouter(
    [
      { path: '/generations', element },
      { path: '/generations/:session', element },
    ],
    { initialEntries: [initialEntry] },
  );
  return render(<RouterProvider router={router} />);
}

describe('BC1 .138 composer unsent drafts UI (374–379)', () => {
  beforeEach(() => {
    saveLocale('zh-CN');
    vi.stubGlobal('crypto', webcrypto);
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('never writes empty on Use/re-entry, keeps distinct drafts in 草稿 (2) dialog, and recovers offline edits (374–379)', async () => {
    const store = new Map<string, SavedChatDraft>();
    const putCalls: Array<{ url: string; body: unknown }> = [];
    let offlinePut = false;
    let tick = 1_797_300_000_000;

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (url.endsWith('/chats/drafts') && method === 'GET') {
          const drafts = [...store.values()].sort(
            (a, b) => Date.parse(b.updated_at) - Date.parse(a.updated_at),
          );
          return Response.json({ data: { drafts } });
        }
        const match = /\/chats\/drafts\/([^?]+)(?:\?expected_revision=(\d+))?$/.exec(url);
        if (match && method === 'PUT') {
          if (offlinePut) throw new TypeError('Failed to fetch');
          const id = decodeURIComponent(match[1]);
          const body = JSON.parse(String(init?.body ?? '{}')) as {
            expected_revision: number;
            payload: SavedChatDraft['payload'];
          };
          putCalls.push({ url, body });
          const existing = store.get(id);
          if (body.expected_revision === 0 && existing) {
            return new Response(null, { status: 409 });
          }
          if (body.expected_revision > 0 && (!existing || existing.revision !== body.expected_revision)) {
            return new Response(null, { status: 409 });
          }
          tick += 60_000;
          const iso = new Date(tick).toISOString();
          const saved: SavedChatDraft = {
            id,
            reference: existing?.reference ?? `draft-${1000 + store.size + 1}`,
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
          store.delete(id);
          return Response.json({ data: { deleted: true, draft_count: store.size } });
        }
        if (url.endsWith('/chats')) return Response.json({ data: [] });
        if (url.endsWith('/keys')) return Response.json({ data: [] });
        return Response.json({ data: [] });
      }),
    );

    const user = userEvent.setup();

    // 374: Open via "Use" (?model=...) -> ZERO PUTs while untouched, ONE visible title ("新对话"),
    // ONE full switchable model name (never duplicated or truncated), ONE price line!
    const first = renderComposer('/generations?model=qwen2.5-0.5b-instruct&workspace=studio-west');
    const prompt1 = (await screen.findByLabelText('发送给全部所选模型的提示词')) as HTMLTextAreaElement;
    await waitFor(() => expect(prompt1.disabled).toBe(false));
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    expect(screen.getByRole('heading', { level: 1, name: '新对话' })).toBeTruthy();
    expect(screen.queryByRole('heading', { name: '新建生成' })).toBeNull();
    expect(screen.getAllByText(/Qwen2\.5 0\.5B Instruct/i)).toHaveLength(1);
    await act(async () => {
      await new Promise(resolve => setTimeout(resolve, 650));
    });
    expect(putCalls).toHaveLength(0);

    // 375: Type genuine text -> server saves once -> shows 已保存草稿
    await user.type(prompt1, '帮我总结今天的进展。');
    await screen.findByText('已保存草稿');
    expect(store.size).toBe(1);
    const putCountAfterFirstSave = putCalls.length;
    first.unmount();

    // 375 + BH1 405: Refreshing the active single-model draft by its durable readable reference
    // (`draft-1001`, never an internal UUID) restores the exact 10-char draft with ZERO extra PUT!
    const savedDraftRef = [...store.values()][0].reference!;
    expect(savedDraftRef).toMatch(/^draft-[1-9]\d*$/);
    const reentered = renderComposer(
      `/generations?model=qwen2.5-0.5b-instruct&workspace=studio-west&draft=${encodeURIComponent(savedDraftRef)}`,
    );
    const prompt2 = (await screen.findByLabelText('发送给全部所选模型的提示词')) as HTMLTextAreaElement;
    await waitFor(() => expect(prompt2.value).toBe('帮我总结今天的进展。'));
    await act(async () => {
      await new Promise(resolve => setTimeout(resolve, 650));
    });
    expect(putCalls).toHaveLength(putCountAfterFirstSave);
    expect(store.size).toBe(1);
    reentered.unmount();

    // 376–378: Explicit New (?new=1) opens empty editor while preserving Draft 1 on server!
    const secondWindow = renderComposer('/generations?new=1&model=qwen2.5-0.5b-instruct&workspace=studio-west');
    const prompt3 = (await screen.findByLabelText('发送给全部所选模型的提示词')) as HTMLTextAreaElement;
    await waitFor(() => expect(prompt3.disabled).toBe(false));
    expect(prompt3.value).toBe('');
    await act(async () => {
      await new Promise(resolve => setTimeout(resolve, 650));
    });
    // Still zero empty writes; Draft 1 preserved and accessible via 草稿 (1)!
    expect(putCalls).toHaveLength(putCountAfterFirstSave);
    expect(screen.getByRole('button', { name: '草稿 (1)' })).toBeTruthy();

    // Type distinct Draft 2 -> both coexist -> 草稿 (2)!
    await user.type(prompt3, '整理会议记录，列出下一步行动。');
    const draftsBtn = await screen.findByRole('button', { name: '草稿 (2)' });
    expect(store.size).toBe(2);

    // 377: Click 草稿 (2) -> single dialog "未发送的草稿" showing both previews + model
    await user.click(draftsBtn);
    const dialog = await screen.findByRole('dialog', { name: '未发送的草稿' });
    expect(within(dialog).getByText('整理会议记录，列出下一步行动。')).toBeTruthy();
    expect(within(dialog).getByText('帮我总结今天的进展。')).toBeTruthy();

    // 378: Choose Draft 1 -> resumes Draft 1 without dispatch & preserves Draft 2!
    await user.click(within(dialog).getByRole('button', { name: /帮我总结今天的进展。/ }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(prompt3.value).toBe('帮我总结今天的进展。');
    expect(screen.getByRole('button', { name: '草稿 (2)' })).toBeTruthy();
    expect(store.size).toBe(2);

    // 379: Network interruption -> editable in memory, quiet offline notice, auto-saves on reconnect!
    offlinePut = true;
    await user.type(prompt3, '补充要点');
    await screen.findByText('网络中断，草稿尚未保存。恢复连接后会自动保存。');
    expect(prompt3.disabled).toBe(false);
    expect(prompt3.value).toBe('帮我总结今天的进展。补充要点');

    offlinePut = false;
    act(() => {
      window.dispatchEvent(new Event('online'));
    });
    await waitFor(() =>
      expect(screen.queryByText('网络中断，草稿尚未保存。恢复连接后会自动保存。')).toBeNull(),
    );
    expect([...store.values()].some(d => d.payload.prompt === '帮我总结今天的进展。补充要点')).toBe(
      true,
    );
    secondWindow.unmount();
  });
});
