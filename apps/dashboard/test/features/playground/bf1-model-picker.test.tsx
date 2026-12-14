// @vitest-environment jsdom
import { webcrypto } from 'node:crypto';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { SidebarProvider } from '../../../app/components/ui/sidebar';
import GenerationsLayout from '../../../app/features/generations/GenerationsLayout';
import PlaygroundView from '../../../app/features/playground/components/PlaygroundView';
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
  id: 'gemini-3.8-flash',
  catalog: { name: 'Gemini 3.8 Flash' },
  billing_source: 'niu_credits',
  customer_pricing: {
    currency: 'USD',
    prompt_rate: '750000000',
    completion_rate: '3750000000',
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

function renderComposer(models: Model[], initialEntry: string) {
  mockDashboardContext.models = models;
  const element = (
    <SidebarProvider>
      <GenerationsLayout>
        <PlaygroundView
          token="member-session"
          models={models.map(m => m.id)}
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

describe('BF1 .142 model switching vs explicit comparison (392–399)', () => {
  beforeEach(() => {
    saveLocale('zh-CN');
    vi.stubGlobal('crypto', webcrypto);
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('392: one eligible model shows plain name and rate without chevron, picker trigger, or plus button', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith('/chats/drafts')) return Response.json({ data: { drafts: [] } });
        if (url.includes('/chats')) return Response.json({ data: [] });
        if (url.includes('/keys')) return Response.json({ data: [] });
        return Response.json({ data: {} });
      }),
    );

    renderComposer([MODEL_A], '/generations?model=qwen2.5-0.5b-instruct&new=1');

    expect(await screen.findByText(/Qwen2\.5 0\.5B Instruct/)).toBeTruthy();
    expect(screen.getByText('每百万 Token · 输入 $1.00 · 输出 $2.00')).toBeTruthy();
    expect(screen.queryByRole('button', { name: /切换模型/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /选择模型|Choose models/ })).toBeNull();
    expect(screen.getByRole('button', { name: '添加文件' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '对话设置' })).toBeTruthy();
  });

  it('393–396: clicking another model atomically switches to ONE model, preserves message, and sends ONE request', async () => {
    const completionRequests: Array<{ model: string }> = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (url.endsWith('/chats/drafts') && method === 'GET') {
          return Response.json({ data: { drafts: [] } });
        }
        if (url.includes('/chats/drafts/') && method === 'PUT') {
          const body = JSON.parse(String(init?.body ?? '{}'));
          return Response.json({
            data: {
              draft: {
                id: 'draft-1',
                session_id: null,
                payload: body.payload,
                revision: (body.expected_revision ?? 0) + 1,
                created_at: '2026-12-15T00:00:00Z',
                updated_at: '2026-12-15T00:00:00Z',
                expires_at: '2027-01-15T00:00:00Z',
              },
              draft_count: 1,
            },
          });
        }
        if (url.includes('/chats/drafts/') && method === 'DELETE') {
          return Response.json({ data: { deleted: true, draft_count: 0 } });
        }
        if (url === '/v1/chat/completions' && method === 'POST') {
          const body = JSON.parse(String(init?.body ?? '{}')) as { model: string };
          completionRequests.push({ model: body.model });
          return Response.json({
            id: 'chatcmpl-1',
            model: body.model,
            choices: [{ index: 0, message: { role: 'assistant', content: '已完成整理。' }, finish_reason: 'stop' }],
            usage: { prompt_tokens: 12, completion_tokens: 6, total_tokens: 18 },
          });
        }
        if (url.includes('/chats')) return Response.json({ data: [] });
        if (url.includes('/keys')) return Response.json({ data: [] });
        return Response.json({ data: {} });
      }),
    );

    const user = userEvent.setup();
    renderComposer([MODEL_A, MODEL_B], '/generations?model=qwen2.5-0.5b-instruct&new=1');

    const promptBox = (await screen.findByLabelText('发送给全部所选模型的提示词')) as HTMLTextAreaElement;
    await waitFor(() => expect(promptBox.disabled).toBe(false));
    await user.type(promptBox, '把这份会议记录整理成待办事项。');
    expect(screen.queryByRole('button', { name: /选择模型|Choose models/ })).toBeNull();

    // 395: Open switch dialog, verify no-match preserves current model name, offers "显示全部模型", and Escape restores focus to textarea at original caret!
    promptBox.setSelectionRange(4, 4);
    await user.click(screen.getByRole('button', { name: '切换模型（Qwen2.5 0.5B Instruct）' }));
    const dialog = await screen.findByRole('dialog', { name: '切换模型' });
    expect(within(dialog).getByText('每百万 Token')).toBeTruthy();
    expect(within(dialog).queryByRole('button', { name: /移除|Remove/ })).toBeNull();
    const searchInput = within(dialog).getByLabelText('搜索模型');
    await user.type(searchInput, 'DeepSeek');
    expect(within(dialog).getByText('没有找到这个模型')).toBeTruthy();
    expect(within(dialog).getByText('仍使用 Qwen2.5 0.5B Instruct')).toBeTruthy();
    await user.click(within(dialog).getByRole('button', { name: '显示全部模型' }));
    expect(within(dialog).getByRole('button', { name: /Gemini 3\.8 Flash/ })).toBeTruthy();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(promptBox));
    expect(promptBox.selectionStart).toBe(4);
    expect(screen.getByRole('button', { name: '切换模型（Qwen2.5 0.5B Instruct）' })).toBeTruthy();
    expect(promptBox.value).toBe('把这份会议记录整理成待办事项。');

    // Open switch dialog again and click Model B -> atomically switches to Model B (NOT 2 models!) and returns focus to prompt textarea
    await user.click(screen.getByRole('button', { name: '切换模型（Qwen2.5 0.5B Instruct）' }));
    const switchDialog = await screen.findByRole('dialog', { name: '切换模型' });
    await user.click(within(switchDialog).getByRole('button', { name: /Gemini 3\.8 Flash/ }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(promptBox));

    expect(screen.getByRole('button', { name: '切换模型（Gemini 3.8 Flash）' })).toBeTruthy();
    expect(screen.getByText('每百万 Token · 输入 $0.75 · 输出 $3.75')).toBeTruthy();
    expect(screen.queryByText('对比两个模型')).toBeNull();
    expect(promptBox.value).toBe('把这份会议记录整理成待办事项。');

    // Clicking Send dispatches EXACTLY ONE request to Gemini 3.8 Flash
    await user.click(screen.getByRole('button', { name: /发送给 1 个模型/ }));
    await waitFor(() => expect(completionRequests).toHaveLength(1));
    expect(completionRequests[0].model).toBe('gemini-3.8-flash');
  });

  it('397–399: explicit comparison discloses separate billing, cancels tentatively, shows full model list & visible count CTA, and exits cleanly', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith('/chats/drafts')) return Response.json({ data: { drafts: [] } });
        if (url.includes('/chats')) return Response.json({ data: [] });
        if (url.includes('/keys')) return Response.json({ data: [] });
        return Response.json({ data: {} });
      }),
    );

    const user = userEvent.setup();
    renderComposer([MODEL_A, MODEL_B], '/generations?model=qwen2.5-0.5b-instruct&new=1');

    const promptBox = (await screen.findByLabelText('发送给全部所选模型的提示词')) as HTMLTextAreaElement;
    await waitFor(() => expect(promptBox.disabled).toBe(false));
    await user.type(promptBox, '把这份会议记录整理成待办事项。');

    // Enter Compare mode -> verify disclosure, last-model lock, and Cancel discards tentative edits
    await user.click(screen.getByRole('button', { name: '切换模型（Qwen2.5 0.5B Instruct）' }));
    await user.click(within(await screen.findByRole('dialog')).getByRole('button', { name: '对比模型' }));
    const compareDialog = await screen.findByRole('dialog', { name: '对比模型' });
    expect(within(compareDialog).getByText('同一条消息会分别发送给所选模型，每个模型单独计费。')).toBeTruthy();
    const confirmBtn = within(compareDialog).getByRole('button', { name: '使用这两个模型' }) as HTMLButtonElement;
    expect(confirmBtn.disabled).toBe(true);
    const checkboxA = within(compareDialog).getByRole('checkbox', { name: /Qwen2\.5 0\.5B Instruct/ }) as HTMLButtonElement;
    expect(checkboxA.disabled).toBe(true); // Cannot uncheck the last model

    // Select second model then click Cancel -> stays single-model
    await user.click(within(compareDialog).getByRole('checkbox', { name: /Gemini 3\.8 Flash/ }));
    expect(confirmBtn.disabled).toBe(false);
    await user.click(within(compareDialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByRole('button', { name: '切换模型（Qwen2.5 0.5B Instruct）' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: '发送给两个模型' })).toBeNull();

    // Confirm comparison -> full model card, separate rates, Exit comparison, and visible "发送给两个模型"
    await user.click(screen.getByRole('button', { name: '切换模型（Qwen2.5 0.5B Instruct）' }));
    await user.click(within(await screen.findByRole('dialog')).getByRole('button', { name: '对比模型' }));
    const compareDialog2 = await screen.findByRole('dialog', { name: '对比模型' });
    await user.click(within(compareDialog2).getByRole('checkbox', { name: /Gemini 3\.8 Flash/ }));
    await user.click(within(compareDialog2).getByRole('button', { name: '使用这两个模型' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    expect(screen.getByText('对比两个模型')).toBeTruthy();
    expect(screen.getByText('每百万 Token · 分别计费')).toBeTruthy();
    const list = screen.getByRole('list', { name: '对比模型' });
    expect(within(list).getByText('Qwen2.5 0.5B Instruct')).toBeTruthy();
    expect(within(list).getByText('输入 $1.00 · 输出 $2.00')).toBeTruthy();
    expect(within(list).getByText('Gemini 3.8 Flash')).toBeTruthy();
    expect(within(list).getByText('输入 $0.75 · 输出 $3.75')).toBeTruthy();
    const multiSubmit = screen.getByRole('button', { name: '发送给两个模型' });
    expect(multiSubmit.className).toContain('generation-composer-submit-labeled');
    await waitFor(() => expect(document.activeElement).toBe(promptBox));
    expect(promptBox.value).toBe('把这份会议记录整理成待办事项。');

    // Exit comparison -> restores original first model, preserves prompt, and returns focus to prompt textarea
    await user.click(screen.getByRole('button', { name: '结束对比' }));
    await waitFor(() => expect(document.activeElement).toBe(promptBox));
    expect(screen.getByRole('button', { name: '切换模型（Qwen2.5 0.5B Instruct）' })).toBeTruthy();
    expect(screen.queryByText('对比两个模型')).toBeNull();
    expect(screen.queryByRole('button', { name: '发送给两个模型' })).toBeNull();
    expect(promptBox.value).toBe('把这份会议记录整理成待办事项。');
  });
});
