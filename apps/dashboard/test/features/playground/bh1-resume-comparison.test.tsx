// @vitest-environment jsdom
import { webcrypto } from 'node:crypto';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { SidebarProvider } from '../../../app/components/ui/sidebar';
import GenerationsLayout from '../../../app/features/generations/GenerationsLayout';
import PlaygroundView from '../../../app/features/playground/components/PlaygroundView';
import type { SavedChatDraft } from '../../../app/features/playground/useChatDraft';
import type { Model } from '../../../app/shell/dashboard-context';
import { saveLocale } from '../../../app/shell/ui-locale';

const MODEL_A: Model = {
  id: 'qwen2.5-0.5b-instruct',
  catalog: { name: 'Qwen2.5 0.5B Instruct' },
  billing_source: 'niu_credits',
  customer_pricing: {
    currency: 'USD',
    prompt_rate: '1000000000',
    completion_rate: '2000000000',
    context_tiers: [],
  },
};

const MODEL_B: Model = {
  id: 'qwen3-0.6b',
  catalog: { name: 'Qwen3 0.6B' },
  billing_source: 'niu_credits',
  customer_pricing: {
    currency: 'USD',
    prompt_rate: '500000000',
    completion_rate: '1500000000',
    context_tiers: [],
  },
};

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
  models: [MODEL_A, MODEL_B] as Model[],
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
          models={[MODEL_A.id, MODEL_B.id]}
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

describe('BH1 .145 saved comparisons never implicitly authorize multi-target send (404–407)', () => {
  beforeEach(() => {
    saveLocale('zh-CN');
    vi.stubGlobal('crypto', webcrypto);
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('404–407: explicit Use starts blank single-model editor, Drafts resumes exact comparison, Exit flushes 1-model immediately with keepalive, and interrupted reload never restores 2 models', async () => {
    const savedCompare: SavedChatDraft = {
      id: '00000000-0000-4000-8000-000000001001',
      reference: 'draft-1001',
      session_id: null,
      payload: {
        sessionId: null,
        prompt: '整理本周会议记录。',
        models: [MODEL_A.id, MODEL_B.id],
        attachments: [{ name: '本周会议记录.txt', type: 'text', content: 'meeting notes' }],
        settings: { systemPrompt: '', maxTokens: null, temperature: 1, logPayloads: true },
      },
      revision: 3,
      created_at: '2026-12-15T07:20:00Z',
      updated_at: '2026-12-15T07:20:00Z',
      expires_at: '2027-01-15T07:20:00Z',
    };
    const savedSingle: SavedChatDraft = {
      id: '00000000-0000-4000-8000-000000001002',
      reference: 'draft-1002',
      session_id: null,
      payload: {
        sessionId: null,
        prompt: '把交付说明译成英文。',
        models: [MODEL_B.id],
        attachments: [{ name: '交付说明.txt', type: 'text', content: 'notes' }],
        settings: { systemPrompt: '', maxTokens: null, temperature: 1, logPayloads: true },
      },
      revision: 1,
      created_at: '2026-12-15T07:19:00Z',
      updated_at: '2026-12-15T07:19:00Z',
      expires_at: '2027-01-15T07:19:00Z',
    };

    const store = new Map<string, SavedChatDraft>([
      [savedCompare.id, savedCompare],
      [savedSingle.id, savedSingle],
    ]);
    const putLog: Array<{ id: string; models: string[]; keepalive?: boolean }> = [];
    let failPuts = false;

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (url.endsWith('/chats/drafts') && method === 'GET') {
          return Response.json({ data: { drafts: [...store.values()] } });
        }
        const match = /\/chats\/drafts\/([^?]+)$/.exec(url);
        if (match && method === 'PUT') {
          const id = decodeURIComponent(match[1]);
          const parsed = JSON.parse(String(init?.body ?? '{}')) as {
            expected_revision: number;
            payload: SavedChatDraft['payload'];
          };
          putLog.push({ id, models: [...parsed.payload.models], keepalive: init?.keepalive });
          if (failPuts) {
            throw new TypeError('Offline');
          }
          const existing = store.get(id);
          const nextDraft: SavedChatDraft = {
            id,
            reference: existing?.reference ?? 'draft-1003',
            session_id: parsed.payload.sessionId,
            payload: parsed.payload,
            revision: (existing?.revision ?? 0) + 1,
            created_at: existing?.created_at ?? '2026-12-15T07:21:00Z',
            updated_at: '2026-12-15T07:21:00Z',
            expires_at: '2027-01-15T07:21:00Z',
          };
          store.set(id, nextDraft);
          return Response.json({ data: { draft: nextDraft, draft_count: store.size } });
        }
        if (url.endsWith('/chats')) return Response.json({ data: [] });
        if (url.endsWith('/keys')) return Response.json({ data: [] });
        return Response.json({ data: [] });
      }),
    );

    const user = userEvent.setup();

    // 404: Explicit Use on Model A (first in saved comparison) starts fresh blank 1-model editor!
    const viewA = renderComposer(`/generations?model=${MODEL_A.id}`);
    const promptA = (await screen.findByLabelText('发送给全部所选模型的提示词')) as HTMLTextAreaElement;
    await waitFor(() => expect(promptA.disabled).toBe(false));
    expect(promptA.value).toBe('');
    expect(screen.queryByText('对比两个模型')).toBeNull();
    expect(screen.queryByText('本周会议记录.txt')).toBeNull();
    expect(screen.getByRole('button', { name: '切换模型（Qwen2.5 0.5B Instruct）' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '草稿 (2)' })).toBeTruthy();
    expect(putLog).toHaveLength(0);

    // 405: Open Drafts dialog -> shows comparison destination count, attachment count, model order
    await user.click(screen.getByRole('button', { name: '草稿 (2)' }));
    const draftsDialog = await screen.findByRole('dialog', { name: '未发送的草稿' });
    expect(within(draftsDialog).getByText('整理本周会议记录。')).toBeTruthy();
    expect(within(draftsDialog).getByText(/对比两个模型.*1 个附件/)).toBeTruthy();
    expect(within(draftsDialog).getByText('Qwen2.5 0.5B Instruct、Qwen3 0.6B')).toBeTruthy();
    expect(within(draftsDialog).getByText('把交付说明译成英文。')).toBeTruthy();
    expect(within(draftsDialog).getByText('交付说明.txt')).toBeTruthy();

    // 406: Deliberately resume comparison draft -> exact [A, B] order, text, attachment, 2-model CTA
    await user.click(within(draftsDialog).getByRole('button', { name: /整理本周会议记录。/ }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByText('对比两个模型')).toBeTruthy();
    expect(screen.getByRole('button', { name: '发送给两个模型' })).toBeTruthy();
    expect(promptA.value).toBe('整理本周会议记录。');
    expect(screen.getByText('本周会议记录.txt')).toBeTruthy();

    // 407: Click Exit comparison -> reduces immediately to [A] and flushes IMMEDIATELY (no 500ms wait) with keepalive!
    await user.click(screen.getByRole('button', { name: '结束对比' }));
    expect(screen.queryByText('对比两个模型')).toBeNull();
    expect(screen.getByRole('button', { name: '切换模型（Qwen2.5 0.5B Instruct）' })).toBeTruthy();
    expect(promptA.value).toBe('整理本周会议记录。');
    expect(screen.getByText('本周会议记录.txt')).toBeTruthy();
    await waitFor(() => expect(putLog.length).toBeGreaterThanOrEqual(1), { timeout: 250 });
    expect(putLog[putLog.length - 1].models).toEqual([MODEL_A.id]);
    expect(putLog[putLog.length - 1].keepalive).toBe(true);
    viewA.unmount();

    // Immediate reload after Exit Comparison using durable readable reference (`draft-1001`, NEVER UUID)
    // retains the narrowed 1-model document cleanly!
    const viewAfterExitReload = renderComposer(`/generations?model=${MODEL_A.id}&draft=draft-1001`);
    const promptAfterExit = (await screen.findByLabelText('发送给全部所选模型的提示词')) as HTMLTextAreaElement;
    await waitFor(() => expect(promptAfterExit.value).toBe('整理本周会议记录。'));
    expect(screen.queryByText('对比两个模型')).toBeNull();
    expect(screen.getByRole('button', { name: '切换模型（Qwen2.5 0.5B Instruct）' })).toBeTruthy();
    expect(screen.getByText('本周会议记录.txt')).toBeTruthy();
    viewAfterExitReload.unmount();

    // 404/407 safety net: Even when server STILL holds a 2-model draft (e.g. interrupted exit before save),
    // reload or explicit Use on Model B (second in saved comparison) NEVER auto-hydrates 2 models!
    store.set(savedCompare.id, savedCompare);
    failPuts = true;
    const viewB = renderComposer(`/generations?model=${MODEL_B.id}`);
    const promptB = (await screen.findByLabelText('发送给全部所选模型的提示词')) as HTMLTextAreaElement;
    await waitFor(() => expect(promptB.disabled).toBe(false));
    expect(promptB.value).toBe('');
    expect(screen.queryByText('对比两个模型')).toBeNull();
    expect(screen.getByRole('button', { name: '切换模型（Qwen3 0.6B）' })).toBeTruthy();
    viewB.unmount();

    // Reloading with `?draft=draft-1001` pointing at a still-2-model server draft STILL refuses auto-hydration!
    const viewStaleReload = renderComposer(`/generations?model=${MODEL_A.id}&draft=draft-1001`);
    const promptReload = (await screen.findByLabelText('发送给全部所选模型的提示词')) as HTMLTextAreaElement;
    await waitFor(() => expect(promptReload.disabled).toBe(false));
    expect(promptReload.value).toBe('');
    expect(screen.queryByText('对比两个模型')).toBeNull();
    expect(screen.getByRole('button', { name: '草稿 (2)' })).toBeTruthy();
    viewStaleReload.unmount();

    // Reloading with a raw UUID in `?draft=<uuid>` is rejected (never exposes/accepts internal UUIDs in URLs)!
    const viewUuidRejected = renderComposer(`/generations?model=${MODEL_B.id}&draft=${savedSingle.id}`);
    const promptUuid = (await screen.findByLabelText('发送给全部所选模型的提示词')) as HTMLTextAreaElement;
    await waitFor(() => expect(promptUuid.disabled).toBe(false));
    expect(promptUuid.value).toBe('');
    viewUuidRejected.unmount();
  });
});
