// @vitest-environment jsdom
import { webcrypto } from 'node:crypto';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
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
  models: [MODEL_A] as Model[],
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

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

function makeThreeTurnChat(thirdTurnPending = false) {
  const turn = (prompt: string, reply: string, attemptId: string, nanos: string | null, status: string) => ({
    prompt,
    results: [
      {
        model: MODEL_A.id,
        content: reply,
        phase: 'complete',
        elapsedMs: 120,
        promptTokens: 98,
        completionTokens: 6,
        totalTokens: 104,
        attemptId,
        error: null,
        customerChargeNanos: nanos,
        customerChargeStatus: status,
        customerChargeCurrency: nanos ? 'USD' : null,
        customerChargeBreakdown: nanos
          ? {
              currency: 'USD',
              total_nanos: nanos,
              cached_prompt_rate_separate: false,
              lines: [
                { kind: 'input', tokens: '98', rate_per_million_nanos: '1000000000', amount_nanos: '98000' },
                { kind: 'output', tokens: '6', rate_per_million_nanos: '2000000000', amount_nanos: '12000' },
              ],
            }
          : null,
      },
    ],
  });
  const t1 = turn('只回复这五个数字：69019', '69019', 'att-1', '54000', 'charged');
  const t2 = turn('只回复这五个数字：57104', '57104', 'att-2', '82000', 'charged');
  const t3 = turn(
    '只回复这五个数字：58287',
    '58287',
    'att-3',
    thirdTurnPending ? null : '110000',
    thirdTurnPending ? 'pending' : 'charged',
  );
  return {
    id: 'three-turn-chat',
    reference: 'chat-4200',
    prompt: t1.prompt,
    createdAt: 1000,
    results: t3.results,
    turns: [t1, t2, t3],
  };
}

function renderSession(initialEntry: string) {
  const element = (
    <SidebarProvider>
      <GenerationsLayout>
        <PlaygroundView
          token="member-session"
          models={[MODEL_A.id]}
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

describe('BK1 .149: latest reply visibility, reader scroll preservation, and receipt position (420–422)', () => {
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

  it('420–422: lands at the latest turn on open, preserves scrolled-up reading position through late settlement with 查看最新回答, and restores scroll & focus after receipt close', async () => {
    const chat = makeThreeTurnChat(true);
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith('/keys')) return jsonResponse({ data: [] });
        if (url.endsWith('/chats/drafts')) return jsonResponse({ data: { drafts: [] } });
        if (url.endsWith('/chats')) return jsonResponse({ data: [chat] });
        if (url.endsWith('/requests/att-3')) {
          return jsonResponse({
            data: {
              attempt_id: 'att-3',
              reference: 'req-3',
              customer_charge_nanos: '110000',
              customer_charge_status: 'charged',
              customer_charge_currency: 'USD',
              customer_charge_breakdown: {
                currency: 'USD',
                total_nanos: '110000',
                cached_prompt_rate_separate: false,
                lines: [
                  { kind: 'input', tokens: '98', rate_per_million_nanos: '1000000000', amount_nanos: '98000' },
                  { kind: 'output', tokens: '6', rate_per_million_nanos: '2000000000', amount_nanos: '12000' },
                ],
              },
            },
          });
        }
        return jsonResponse({ data: [] });
      }),
    );

    const { container } = renderSession('/generations/chat-4200');
    expect(await screen.findByText('58287')).toBeTruthy();

    const scroller = container.querySelector('.playground-transcript') as HTMLDivElement;
    expect(scroller).toBeTruthy();
    Object.defineProperty(scroller, 'scrollHeight', { value: 1400, configurable: true });
    Object.defineProperty(scroller, 'clientHeight', { value: 500, configurable: true });
    scroller.scrollTo = vi.fn(({ top }: { top?: number }) => {
      if (typeof top === 'number') scroller.scrollTop = top;
    }) as unknown as typeof scroller.scrollTo;

    // 421: Reader scrolls up to Turn 1 (top = 0) -> 查看最新回答 appears
    await new Promise(resolve => requestAnimationFrame(resolve));
    // Simulate settled layout at bottom first (900 = 1400 - 500)
    scroller.scrollTop = 900;
    fireEvent.scroll(scroller);
    expect(screen.queryByRole('button', { name: '查看最新回答' })).toBeNull();

    // Simulate reload / composer growth (scrollHeight grows 1400 -> 1523 while scrollTop stays at 900)
    // Must NOT misclassify as user scroll-up; must auto-pin to 1023 with zero false button!
    Object.defineProperty(scroller, 'scrollHeight', { value: 1523, configurable: true });
    fireEvent.scroll(scroller);
    expect(scroller.scrollTop).toBe(1023);
    expect(screen.queryByRole('button', { name: '查看最新回答' })).toBeNull();

    // Simulate composer footer appearing during reload (clientHeight shrinks 725 -> 602 while scrollTop stays at 665)
    // Must NOT misclassify as user scroll-up; must auto-pin to 788 with zero false button!
    Object.defineProperty(scroller, 'scrollHeight', { value: 1390, configurable: true });
    Object.defineProperty(scroller, 'clientHeight', { value: 725, configurable: true });
    scroller.scrollTop = 665;
    fireEvent.scroll(scroller);
    expect(screen.queryByRole('button', { name: '查看最新回答' })).toBeNull();

    Object.defineProperty(scroller, 'clientHeight', { value: 602, configurable: true });
    fireEvent.scroll(scroller);
    expect(scroller.scrollTop).toBe(788);
    expect(screen.queryByRole('button', { name: '查看最新回答' })).toBeNull();

    // Restore 1400 / 500 for explicit user scroll-up test
    Object.defineProperty(scroller, 'scrollHeight', { value: 1400, configurable: true });
    Object.defineProperty(scroller, 'clientHeight', { value: 500, configurable: true });
    scroller.scrollTop = 900;
    fireEvent.scroll(scroller);

    // Genuine user upward scroll to Turn 1 (900 -> 0) -> 查看最新回答 appears
    scroller.scrollTop = 0;
    fireEvent.scroll(scroller);

    const jumpBtn = await screen.findByRole('button', { name: '查看最新回答' });
    expect(jumpBtn).toBeTruthy();

    // Background late settlement completes while reader is scrolled up -> MUST NOT hijack scrollTop!
    window.dispatchEvent(new Event('online'));
    expect(await screen.findByText('已扣 $0.00011')).toBeTruthy();
    expect(scroller.scrollTop).toBe(0);
    expect(screen.getByRole('button', { name: '查看最新回答' })).toBeTruthy();

    // Clicking 查看最新回答 returns to bottom and removes the button
    const user = userEvent.setup();
    await user.click(jumpBtn);
    expect(scroller.scrollTop).toBe(900);
    await waitFor(() => expect(screen.queryByRole('button', { name: '查看最新回答' })).toBeNull());

    // 422: Open Turn 3 receipt dialog and close -> preserves exact reading position and focus
    const detailButtons = screen.getAllByRole('button', { name: '查看明细' });
    const thirdDetailBtn = detailButtons[detailButtons.length - 1];
    scroller.scrollTop = 900;
    await user.click(thirdDetailBtn);
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('输入 98 Token')).toBeTruthy();
    expect(within(dialog).getByText('$0.00011')).toBeTruthy();
    await user.click(within(dialog).getAllByRole('button', { name: '关闭' })[0]);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(scroller.scrollTop).toBe(900);
    expect(document.activeElement).toBe(thirdDetailBtn);
  });
});
