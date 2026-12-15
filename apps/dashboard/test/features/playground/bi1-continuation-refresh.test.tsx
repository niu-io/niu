// @vitest-environment jsdom
import { webcrypto } from 'node:crypto';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryRouter, RouterProvider, useLocation } from 'react-router';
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
    {
      id: 'ws-2',
      organization_id: 'org-1',
      name: 'Default',
      slug: 'default',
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

function LocationProbe() {
  const location = useLocation();
  return <output data-testid="bi1-location">{`${location.pathname}${location.search}${location.hash}`}</output>;
}

function renderRoute(initialEntry: string) {
  const element = (
    <SidebarProvider>
      <LocationProbe />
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
  return { router, ...render(<RouterProvider router={router} />) };
}

function jsonResponse(body: unknown, status = 200, headers: Record<string, string> = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json', ...headers },
  });
}

function sseReply(text: string, attemptId: string, promptTokens = 42, completionTokens = 6) {
  const frame1 = `data: ${JSON.stringify({ choices: [{ delta: { content: text }, finish_reason: 'stop' }] })}\n\n`;
  const frame2 = `data: ${JSON.stringify({ choices: [], usage: { prompt_tokens: promptTokens, completion_tokens: completionTokens, total_tokens: promptTokens + completionTokens } })}\n\n`;
  const done = 'data: [DONE]\n\n';
  return new Response(frame1 + frame2 + done, {
    status: 200,
    headers: {
      'content-type': 'text/event-stream',
      'x-niu-attempt-id': attemptId,
    },
  });
}

describe('BI1 .146: canonical URL transition, reload survival, itemized receipt, pending & auto-recovery (408–411)', () => {
  beforeEach(() => {
    Object.defineProperty(globalThis, 'crypto', { value: webcrypto, configurable: true });
    localStorage.clear();
    sessionStorage.clear();
    saveLocale('zh-CN');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('408 & 409: replaces /generations?model&workspace&draft once with /generations/chat-2048, survives reload without resending, and opens itemized receipt dialog', async () => {
    const serverChats = new Map<string, Record<string, unknown>>();
    const siblingDraft = {
      id: 'dddddddd-dddd-4ddd-8ddd-dddddddddddd',
      reference: 'draft-1001',
      session_id: null,
      revision: 1,
      updated_at: '2026-12-15T07:10:00Z',
      payload: {
        sessionId: null,
        prompt: '保留的其他草稿',
        models: [MODEL_A.id, MODEL_B.id],
        attachments: [],
        settings: { systemPrompt: '', maxTokens: null, temperature: 0.7, logPayloads: true },
      },
    };
    let drafts: Array<Record<string, unknown>> = [siblingDraft];
    let completionsCalls = 0;

    const breakdown = {
      currency: 'USD',
      total_nanos: '54000',
      cached_prompt_rate_separate: false,
      lines: [
        { kind: 'input', tokens: '42', rate_per_million_nanos: '1000000000', amount_nanos: '42000' },
        { kind: 'output', tokens: '6', rate_per_million_nanos: '2000000000', amount_nanos: '12000' },
      ],
    };

    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = (init?.method ?? 'GET').toUpperCase();
      if (url.endsWith('/keys')) return jsonResponse({ data: [] });
      if (url.endsWith('/chats/drafts') && method === 'GET') {
        return jsonResponse({ data: { drafts } });
      }
      if (url.includes('/chats/drafts/') && method === 'PUT') {
        const id = url.split('/chats/drafts/')[1];
        const body = JSON.parse(String(init?.body)) as { payload: Record<string, unknown> };
        const saved = {
          id,
          reference: 'draft-1002',
          session_id: null,
          revision: 1,
          updated_at: '2026-12-15T07:35:00Z',
          payload: body.payload,
        };
        drafts = [saved, ...drafts.filter(d => d.id !== id)];
        return jsonResponse({ data: { draft: saved } });
      }
      if (url.includes('/chats/drafts/') && method === 'DELETE') {
        const id = url.split('/chats/drafts/')[1].split('?')[0];
        drafts = drafts.filter(d => d.id !== id);
        return jsonResponse({ data: { deleted: true } });
      }
      if (url.endsWith('/chats') && method === 'GET') {
        return jsonResponse({ data: [...serverChats.values()] });
      }
      if (url.includes('/chats/') && method === 'PUT') {
        const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
        const hydrated = {
          ...body,
          reference: 'chat-2048',
          results: Array.isArray(body.results)
            ? body.results.map((r: Record<string, unknown>) =>
                r.attemptId === 'attempt-18353'
                  ? {
                      ...r,
                      attemptReference: 'req-18353',
                      customerChargeNanos: '54000',
                      customerChargeStatus: 'charged',
                      customerChargeCurrency: 'USD',
                      customerChargeBreakdown: breakdown,
                    }
                  : r,
              )
            : [],
          turns: Array.isArray(body.turns)
            ? body.turns.map((t: Record<string, unknown>) => ({
                ...t,
                results: Array.isArray(t.results)
                  ? t.results.map((r: Record<string, unknown>) =>
                      r.attemptId === 'attempt-18353'
                        ? {
                            ...r,
                            attemptReference: 'req-18353',
                            customerChargeNanos: '54000',
                            customerChargeStatus: 'charged',
                            customerChargeCurrency: 'USD',
                            customerChargeBreakdown: breakdown,
                          }
                        : r,
                    )
                  : [],
              }))
            : undefined,
        };
        serverChats.set(String(body.id), hydrated);
        return jsonResponse({ saved: true, reference: 'chat-2048' });
      }
      if (url === '/v1/chat/completions' && method === 'POST') {
        completionsCalls += 1;
        return sseReply('18353', 'attempt-18353', 42, 6);
      }
      if (url.endsWith('/requests/attempt-18353') && method === 'GET') {
        return jsonResponse({
          data: {
            attempt_id: 'attempt-18353',
            reference: 'req-18353',
            prompt_tokens: '42',
            completion_tokens: '6',
            customer_charge_nanos: '54000',
            customer_charge_status: 'charged',
            customer_charge_currency: 'USD',
            customer_charge_breakdown: breakdown,
          },
        });
      }
      return jsonResponse({ data: [] });
    });
    vi.stubGlobal('fetch', fetchMock);

    const user = userEvent.setup();
    const firstView = renderRoute(`/generations?model=${MODEL_A.id}&workspace=studio-west`);

    const prompt = await screen.findByPlaceholderText('向模型发送消息…');
    await waitFor(() => expect((prompt as HTMLTextAreaElement).disabled).toBe(false));
    await user.type(prompt, '只回复这五个数字：18353');

    // Draft saves first and places ?draft=draft-1002 in the URL
    await waitFor(() => {
      expect(screen.getByTestId('bi1-location').textContent).toContain('draft=draft-1002');
    });

    // Explicit first submit
    await user.click(screen.getByRole('button', { name: /发送给 1 个模型/ }));

    // Answer & exact charge appear AND URL smoothly switches to canonical /generations/chat-2048?workspace=studio-west
    // with model, draft, new, session retired (NEVER bounced back to /generations?model=...)
    expect(await screen.findByText('18353')).toBeTruthy();
    expect(await screen.findByText('已扣 $0.000054')).toBeTruthy();
    await waitFor(() => {
      expect(screen.getByTestId('bi1-location').textContent).toBe('/generations/chat-2048?workspace=studio-west');
    });
    expect(completionsCalls).toBe(1);

    // 409: Open itemized receipt dialog linked to this exact turn
    await user.click(screen.getByRole('button', { name: '查看明细' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('本次扣款')).toBeTruthy();
    expect(within(dialog).getByText('输入 42 Token')).toBeTruthy();
    expect(within(dialog).getByText('$0.000042')).toBeTruthy();
    expect(within(dialog).getByText('输出 6 Token')).toBeTruthy();
    expect(within(dialog).getByText('$0.000012')).toBeTruthy();
    expect(within(dialog).getByText('实际扣款')).toBeTruthy();
    expect(within(dialog).getByText('$0.000054')).toBeTruthy();
    await user.click(within(dialog).getAllByRole('button', { name: '关闭' })[0]);

    // Simulate full browser reload on the exact canonical URL
    const reloadedLocation = screen.getByTestId('bi1-location').textContent!;
    firstView.unmount();
    localStorage.clear();
    sessionStorage.clear();
    saveLocale('zh-CN');

    renderRoute(reloadedLocation);
    expect(await screen.findByText('18353')).toBeTruthy();
    expect(await screen.findByText('已扣 $0.000054')).toBeTruthy();
    // Sibling draft preserved & zero duplicate inference!
    expect(screen.getByRole('button', { name: '草稿 (1)' })).toBeTruthy();
    expect(completionsCalls).toBe(1);
  });

  it('408: reopening a historical two-model comparison displays both prior replies while defaulting next message to one model', async () => {
    const historicalComparison = {
      id: 'hist-comp-1',
      reference: 'chat-3001',
      prompt: '对比第一轮',
      createdAt: 1000,
      results: [
        {
          model: MODEL_A.id,
          content: '模型 A 的回答',
          phase: 'complete',
          elapsedMs: 120,
          promptTokens: 20,
          completionTokens: 5,
          totalTokens: 25,
          attemptId: 'att-a',
          error: null,
          customerChargeNanos: '30000',
          customerChargeStatus: 'charged',
          customerChargeCurrency: 'USD',
        },
        {
          model: MODEL_B.id,
          content: '模型 B 的回答',
          phase: 'complete',
          elapsedMs: 140,
          promptTokens: 20,
          completionTokens: 5,
          totalTokens: 25,
          attemptId: 'att-b',
          error: null,
          customerChargeNanos: '17500',
          customerChargeStatus: 'charged',
          customerChargeCurrency: 'USD',
        },
      ],
    };

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith('/keys')) return jsonResponse({ data: [] });
        if (url.endsWith('/chats/drafts')) return jsonResponse({ data: { drafts: [] } });
        if (url.endsWith('/chats')) return jsonResponse({ data: [historicalComparison] });
        return jsonResponse({ data: [] });
      }),
    );

    renderRoute('/generations/chat-3001?workspace=studio-west');
    expect(await screen.findByText('模型 A 的回答')).toBeTruthy();
    expect(screen.getByText('模型 B 的回答')).toBeTruthy();
    // Next turn defaults to single model, NOT paid multi-model comparison
    expect(screen.queryByText('对比两个模型')).toBeNull();
    expect(screen.getByRole('button', { name: '发送给 1 个模型' })).toBeTruthy();
  });

  it('410: shows 正在核对费用 while settlement is pending and updates ONLY the amount automatically once settled', async () => {
    let chargeReads = 0;
    const savedChat = {
      id: 'pending-chat-1',
      reference: 'chat-3002',
      prompt: '只回复这五个数字：18353',
      createdAt: 1000,
      results: [
        {
          model: MODEL_A.id,
          content: '18353',
          phase: 'complete',
          elapsedMs: 120,
          promptTokens: 42,
          completionTokens: 6,
          totalTokens: 48,
          attemptId: 'att-pending-1',
          error: null,
          customerChargeNanos: null,
          customerChargeStatus: 'pending',
          customerChargeCurrency: null,
        },
      ],
    };

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith('/keys')) return jsonResponse({ data: [] });
        if (url.endsWith('/chats/drafts')) return jsonResponse({ data: { drafts: [] } });
        if (url.endsWith('/chats')) return jsonResponse({ data: [savedChat] });
        if (url.endsWith('/requests/att-pending-1')) {
          chargeReads += 1;
          return jsonResponse({
            data: {
              attempt_id: 'att-pending-1',
              reference: 'req-pending-1',
              customer_charge_nanos: '54000',
              customer_charge_status: 'charged',
              customer_charge_currency: 'USD',
            },
          });
        }
        return jsonResponse({ data: [] });
      }),
    );

    renderRoute('/generations/chat-3002?workspace=studio-west');
    expect(await screen.findByText('18353')).toBeTruthy();
    expect(screen.getByText('正在核对费用')).toBeTruthy();

    // Trigger immediate recovery via online event (and bounded timer also runs)
    window.dispatchEvent(new Event('online'));
    expect(await screen.findByText('已扣 $0.000054')).toBeTruthy();
    expect(screen.getByText('18353')).toBeTruthy();
    expect(chargeReads).toBeGreaterThanOrEqual(1);
  });

  it('411: recovers a persisted conversation automatically after a temporary interruption without duplicate inference', async () => {
    let chatReads = 0;
    let completionsCalls = 0;
    const persisted = {
      id: 'recover-chat-1',
      reference: 'chat-3003',
      prompt: '只回复这五个数字：18353',
      createdAt: 1000,
      results: [
        {
          model: MODEL_A.id,
          content: '18353',
          phase: 'complete',
          elapsedMs: 120,
          promptTokens: 42,
          completionTokens: 6,
          totalTokens: 48,
          attemptId: 'att-recover-1',
          error: null,
          customerChargeNanos: '54000',
          customerChargeStatus: 'charged',
          customerChargeCurrency: 'USD',
        },
      ],
    };

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url === '/v1/chat/completions') {
          completionsCalls += 1;
          return sseReply('duplicate', 'att-dup');
        }
        if (url.endsWith('/keys')) return jsonResponse({ data: [] });
        if (url.endsWith('/chats/drafts')) return jsonResponse({ data: { drafts: [] } });
        if (url.endsWith('/chats')) {
          chatReads += 1;
          if (chatReads === 1) {
            return new Response('{}', { status: 503 });
          }
          return jsonResponse({ data: [persisted] });
        }
        return jsonResponse({ data: [] });
      }),
    );

    renderRoute('/generations/chat-3003?workspace=studio-west');
    expect(await screen.findByText('正在恢复这次会话')).toBeTruthy();
    expect(screen.getByText('连接中断，恢复后会自动显示原来的回答。')).toBeTruthy();
    expect(screen.getByText('无需重新发送。')).toBeTruthy();
    // 411 + .146 polish: Header never shows 新建生成 or a duplicate 会话 heading next to the history button
    expect(screen.queryByRole('heading', { name: '新建生成' })).toBeNull();
    expect(screen.queryByRole('heading', { name: '会话' })).toBeNull();

    window.dispatchEvent(new Event('online'));
    expect(await screen.findByText('18353')).toBeTruthy();
    expect(screen.getByText('已扣 $0.000054')).toBeTruthy();
    expect(completionsCalls).toBe(0);
  });

  it('411: shows safe unavailable error on 403/404 without retrying lost authorization', async () => {
    let directReads = 0;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith('/keys')) return jsonResponse({ data: [] });
        if (url.endsWith('/chats/drafts')) return jsonResponse({ data: { drafts: [] } });
        if (url.endsWith('/chats')) return jsonResponse({ data: [] });
        if (url.endsWith('/chats/chat-9999')) {
          directReads += 1;
          return new Response('{}', { status: 403 });
        }
        return jsonResponse({ data: [] });
      }),
    );

    renderRoute('/generations/chat-9999?workspace=studio-west');
    expect((await screen.findAllByRole('alert')).length).toBeGreaterThanOrEqual(1);
    expect(screen.queryByText('正在恢复这次会话')).toBeNull();
    const readsAfterError = directReads;
    window.dispatchEvent(new Event('online'));
    await new Promise(resolve => setTimeout(resolve, 60));
    expect(directReads).toBe(readsAfterError);
  });
});
