import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router';
import { beforeEach, expect, it, vi } from 'vitest';
import ConnectAgent from '@/features/connect/page';
import AgentConnection from '@/shell/AgentConnection';

const { signOut, mockContext } = vi.hoisted(() => {
  const signOut = vi.fn(async () => {});
  const mockContext: {
    token: string;
    signOut: typeof signOut;
    workspaces: Array<{ id: string; organization_id: string; name: string; organization_name?: string }>;
    session: {
      kind: 'operator' | 'installation';
      permissions: { write: boolean; platform_admin?: boolean };
      profile?: { name?: string; email?: string };
    };
    models?: Array<{ id: string; catalog?: { name?: string } }>;
  } = {
    token: 'test',
    signOut,
    workspaces: [
      { id: 'workspace-one', organization_id: 'organization-one', name: 'Team workspace', organization_name: 'Tiwater' },
      { id: 'workspace-two', organization_id: 'organization-two', name: 'Other workspace', organization_name: 'Acme' },
    ],
    session: {
      kind: 'operator',
      permissions: { write: true, platform_admin: false },
      profile: { name: 'Hugh', email: 'hugh@tiwater.com' },
    },
  };
  return { signOut, mockContext };
});

vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => mockContext,
  canManagePlatform: (session?: { kind?: string; permissions?: { platform_admin?: boolean } }) =>
    Boolean(session?.permissions?.platform_admin || session?.kind === 'installation'),
}));

beforeEach(() => {
  signOut.mockClear();
  mockContext.workspaces = [
    { id: 'workspace-one', organization_id: 'organization-one', name: 'Team workspace', organization_name: 'Tiwater' },
    { id: 'workspace-two', organization_id: 'organization-two', name: 'Other workspace', organization_name: 'Acme' },
  ];
  mockContext.session = {
    kind: 'operator',
    permissions: { write: true, platform: false },
    profile: { name: 'Hugh', email: 'hugh@tiwater.com' },
  };
});

it('offers signed-in users both sign-out and switch-account preserving ?code=', async () => {
  vi.stubGlobal('fetch', vi.fn(async (path: string) => {
    if (path.startsWith('/api/v1/payments/readiness')) return Response.json({ data: { ready: true, reason: null } });
    if (path.startsWith('/api/v1/models?')) return Response.json({ data: [{ id: 'fast' }] });
    return Response.json({ data: { client_name: 'Test agent', state: 'pending', capabilities: [] } });
  }));
  render(
    <MemoryRouter initialEntries={['/connect?code=ABCDEF123456']}>
      <Routes>
        <Route path="/connect" element={<ConnectAgent />} />
        <Route path="/login" element={<div data-testid="login-landed">Login page</div>} />
      </Routes>
    </MemoryRouter>,
  );
  const user = userEvent.setup();
  await user.click(await screen.findByRole('button', { name: 'Sign out' }));
  expect(signOut).toHaveBeenCalledTimes(1);

  await user.click(screen.getByRole('button', { name: 'Switch account' }));
  expect(signOut).toHaveBeenCalledTimes(2);
  expect(await screen.findByTestId('login-landed')).toBeTruthy();
});

it('defaults to 30-day lifetime, invocation allowed, and all workspace models without forcing manual selection', async () => {
  let decision: Record<string, unknown> | undefined;
  vi.stubGlobal('fetch', vi.fn(async (path: string, options?: RequestInit) => {
    if (options?.method === 'POST') {
      decision = JSON.parse(String(options.body));
      return new Response(null, { status: 204 });
    }
    if (path.startsWith('/api/v1/payments/readiness')) return Response.json({ data: { ready: true, reason: null } });
    if (path.startsWith('/api/v1/models?')) return Response.json({ data: [{ id: 'fast' }, { id: 'careful' }] });
    return Response.json({ data: { client_name: 'Antigravity', state: 'pending', capabilities: ['pools:read'] } });
  }));
  render(<MemoryRouter initialEntries={['/connect?code=ABCDEF123456']}><ConnectAgent /></MemoryRouter>);
  await screen.findByText('Antigravity');

  // Unselected multi-workspace must explain why submit is blocked right next to the submit area.
  const blockers = screen.getByTestId('connect-submit-blockers');
  expect(within(blockers).getByText(/Select a workspace first/i)).toBeTruthy();
  expect(within(blockers).getByRole('button', { name: 'Choose workspace' })).toBeTruthy();

  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Choose a workspace' }));
  await user.click(screen.getByRole('menuitemradio', { name: /Team workspace/ }));

  // Default: Allow model calls is ON, All workspace models is active, 30 days default.
  expect(screen.getByRole('checkbox', { name: 'Allow model calls' }).getAttribute('data-state')).toBe('checked');
  expect(screen.getByRole('button', { name: 'All workspace models (recommended)' }).getAttribute('aria-pressed')).toBe('true');

  // Upfront model availability badge is visible immediately.
  expect(await screen.findByText('2 available models')).toBeTruthy();
  expect(screen.queryByTestId('connect-submit-blockers')).toBeNull();

  await user.click(screen.getByRole('checkbox', { name: 'I recognize this request and approve this access.' }));
  await user.click(screen.getByRole('button', { name: 'Authorize agent' }));
  await screen.findByText('Authorization approved');

  expect(decision).toMatchObject({
    invocation_allowed: true,
    workspace_id: 'workspace-one',
    allowed_models: ['*'],
    ttl_seconds: 2_592_000,
  });
});

it('explains 0 available models right next to submit and offers configure, re-check, downgrade, and switch-account exits', async () => {
  let decision: Record<string, unknown> | undefined;
  let modelCallCount = 0;
  vi.stubGlobal('fetch', vi.fn(async (path: string, options?: RequestInit) => {
    if (options?.method === 'POST') {
      decision = JSON.parse(String(options.body));
      return new Response(null, { status: 204 });
    }
    if (path.startsWith('/api/v1/payments/readiness')) return Response.json({ data: { ready: true, reason: null } });
    if (path.startsWith('/api/v1/models?')) {
      modelCallCount += 1;
      return Response.json({ data: [] });
    }
    return Response.json({ data: { client_name: 'Cursor', state: 'pending', capabilities: ['pools:read'] } });
  }));

  render(<MemoryRouter initialEntries={['/connect?code=ABCDEF123456&workspace=team-workspace']}><ConnectAgent /></MemoryRouter>);
  await screen.findByText('Cursor');

  // Upfront preflight immediately reveals 0 models + recovery alert + submit-adjacent blocker.
  const noModelsAlert = await screen.findByTestId('connect-no-models-alert');
  expect(within(noModelsAlert).getByRole('link', { name: 'Open workspace models' })).toBeTruthy();
  expect(within(noModelsAlert).getByRole('button', { name: 'Re-check available models' })).toBeTruthy();
  expect(within(noModelsAlert).getByRole('button', { name: 'Continue without model calls' })).toBeTruthy();
  expect(within(noModelsAlert).getByRole('button', { name: 'Switch account' })).toBeTruthy();

  const submitBlockers = screen.getByTestId('connect-submit-blockers');
  expect(within(submitBlockers).getByText(/0 available models/i)).toBeTruthy();
  expect((screen.getByRole('button', { name: 'Authorize agent' }) as HTMLButtonElement).disabled).toBe(true);

  const user = userEvent.setup();
  const beforeRecheck = modelCallCount;
  await user.click(within(noModelsAlert).getByRole('button', { name: 'Re-check available models' }));
  await waitFor(() => expect(modelCallCount).toBeGreaterThan(beforeRecheck));

  // 1-click downgrade to discovery & management only clears the blocker and allows approval.
  await user.click(within(submitBlockers).getByRole('button', { name: 'Continue without model calls' }));
  expect(screen.queryByTestId('connect-submit-blockers')).toBeNull();
  await user.click(screen.getByRole('checkbox', { name: 'I recognize this request and approve this access.' }));
  await user.click(screen.getByRole('button', { name: 'Authorize agent' }));
  await screen.findByText('Authorization approved');
  expect(decision).toMatchObject({ invocation_allowed: false, allowed_models: ['*'] });
});

it('surfaces explicit blocker and recovery actions when model loading fails', async () => {
  vi.stubGlobal('fetch', vi.fn(async (path: string) => {
    if (path.startsWith('/api/v1/payments/readiness')) return Response.json({ data: { ready: true, reason: null } });
    if (path.startsWith('/api/v1/models?')) return new Response('', { status: 503 });
    return Response.json({ data: { client_name: 'Test agent', state: 'pending', capabilities: [] } });
  }));

  render(<MemoryRouter initialEntries={['/connect?code=ABCDEF123456&workspace=team-workspace']}><ConnectAgent /></MemoryRouter>);
  await screen.findByText('Test agent');

  const submitBlockers = await screen.findByTestId('connect-submit-blockers');
  expect(within(submitBlockers).getByText(/Could not load available models/i)).toBeTruthy();
  expect(within(submitBlockers).getByRole('button', { name: 'Re-check models' })).toBeTruthy();
  expect(within(submitBlockers).getByRole('button', { name: 'Continue without model calls' })).toBeTruthy();
  expect(within(submitBlockers).getByRole('button', { name: 'Switch account' })).toBeTruthy();
});

it('supports narrowing to specific models and choosing non-expiring (ttl_seconds: null) lifetime', async () => {
  let decision: Record<string, unknown> | undefined;
  vi.stubGlobal('fetch', vi.fn(async (path: string, options?: RequestInit) => {
    if (options?.method === 'POST') {
      decision = JSON.parse(String(options.body));
      return new Response(null, { status: 204 });
    }
    if (path.startsWith('/api/v1/payments/readiness')) return Response.json({ data: { ready: true, reason: null } });
    if (path.startsWith('/api/v1/models?')) return Response.json({ data: [{ id: 'fast' }, { id: 'careful' }] });
    return Response.json({
      data: {
        client_name: 'Claude Code',
        state: 'pending',
        capabilities: ['pools:read', 'pools:write'],
        task: 'Review the current routing policy',
      },
    });
  }));

  render(<MemoryRouter initialEntries={['/connect?code=ABCDEF123456&workspace=other-workspace']}><ConnectAgent /></MemoryRouter>);
  await screen.findByText('Claude Code');
  expect(await screen.findByText('2 available models')).toBeTruthy();

  const user = userEvent.setup();
  // Select "No expiration (until revoked)"
  await user.click(screen.getByRole('button', { name: 'Session duration' }));
  await user.click(screen.getByRole('menuitemradio', { name: 'No expiration (until revoked)' }));

  // Switch to Specific models only -> auto-populated with all current models, then deselect 'careful'
  await user.click(screen.getByRole('button', { name: 'Specific models only' }));
  await user.click(await screen.findByRole('button', { name: 'Allowed models' }));
  await user.click(screen.getByRole('menuitemcheckbox', { name: 'careful' }));
  await user.keyboard('{Escape}');

  // Narrow capabilities & interfaces inside Advanced options
  await user.click(screen.getByRole('button', { name: 'Advanced options' }));
  expect(await screen.findByText('Review the current routing policy')).toBeTruthy();
  await user.click(screen.getByRole('checkbox', { name: 'Create and change workspace model routing' }));
  await user.click(screen.getByRole('checkbox', { name: 'Embeddings' }));

  await user.click(screen.getByRole('checkbox', { name: 'I recognize this request and approve this access.' }));
  await user.click(screen.getByRole('button', { name: 'Authorize agent' }));
  await screen.findByText('Authorization approved');

  expect(decision).toMatchObject({
    workspace_id: 'workspace-two',
    ttl_seconds: null,
    invocation_allowed: true,
    allowed_models: ['fast'],
    capabilities: ['pools:read'],
    invocation_protocols: ['chat', 'responses', 'messages', 'content', 'decisions', 'video'],
  });
});

it('shows a calm verification form on direct /connect entry without an error alert', async () => {
  const fetchMock = vi.fn(async (path: string) => {
    if (path.startsWith('/api/v1/payments/readiness')) return Response.json({ data: { ready: true, reason: null } });
    if (path.startsWith('/api/v1/models?')) return Response.json({ data: [{ id: 'fast' }] });
    return Response.json({ data: { client_name: 'Cursor', state: 'pending', capabilities: [] } });
  });
  vi.stubGlobal('fetch', fetchMock);
  render(<MemoryRouter initialEntries={['/connect']}><ConnectAgent /></MemoryRouter>);
  expect(await screen.findByLabelText('Verification code')).toBeTruthy();
  expect(screen.queryByRole('alert')).toBeNull();
  const user = userEvent.setup();
  await user.type(screen.getByLabelText('Verification code'), 'abcd-ef12-3456');
  await user.click(screen.getByRole('button', { name: 'Continue' }));
  expect(await screen.findByText('Cursor')).toBeTruthy();
});

it('lets a user correct an unavailable request code without authorizing it', async () => {
  const fetchMock = vi.fn(async (path: string) => {
    if (path.startsWith('/api/v1/payments/readiness')) return Response.json({ data: { ready: true, reason: null } });
    if (path.startsWith('/api/v1/models?')) return Response.json({ data: [{ id: 'fast' }] });
    return path.endsWith('ABCDEF123456')
      ? Response.json({ data: { client_name: 'Test agent', state: 'pending', capabilities: [] } })
      : new Response(null, { status: 404 });
  });
  vi.stubGlobal('fetch', fetchMock);
  render(<MemoryRouter initialEntries={['/connect?code=ABCDEF123450']}><ConnectAgent /></MemoryRouter>);
  await screen.findByText('This request is unavailable or expired. Ask your agent to start again.');
  const user = userEvent.setup();
  await user.type(screen.getByLabelText('Verification code'), 'ABCD-EF12-3456');
  await user.click(screen.getByRole('button', { name: 'Continue' }));
  expect(await screen.findByText('Test agent')).toBeTruthy();
});

it('copies deployment-specific MCP installation instructions without starting a task', async () => {
  const user = userEvent.setup();
  render(<AgentConnection />);
  await user.click(screen.getByRole('button', { name: 'Install MCP' }));
  await user.click(screen.getByRole('button', { name: 'Copy instructions' }));
  const text = await navigator.clipboard.readText();
  expect(text).toContain('niu-mcp');
  expect(text).toContain(window.location.origin);
  expect(text).not.toMatch(/connect\?|authorize|llms\.txt|capability|workspace=/);
  expect(screen.queryByRole('link')).toBeNull();
});

it('shows workspace balance status in the /connect picker and links unfunded warnings to the selected workspace billing page', async () => {
  mockContext.workspaces = [
    { id: 'workspace-one', name: 'Empty Org Workspace', slug: 'empty-ws', organization_id: 'org-empty', organization_name: 'Empty Org', active_key_count: 0 },
    { id: 'workspace-two', name: 'Funded Org Workspace', slug: 'funded-ws', organization_id: 'org-funded', organization_name: 'Funded Org', active_key_count: 1 },
  ];
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
    const path = String(input);
    if (path.startsWith('/api/v1/payments/readiness')) {
      return Response.json({
        data: path.includes('org-empty')
          ? { ready: false, reason: 'payment_setup_required' }
          : { ready: true, reason: null },
      });
    }
    if (path.includes('/organizations/org-empty/billing/balance')) {
      return Response.json({ data: [{ currency: 'CNY', available_nanos: '0', balance_nanos: '0', unlimited_credit: false }] });
    }
    if (path.includes('/organizations/org-funded/billing/balance')) {
      return Response.json({ data: [{ currency: 'CNY', available_nanos: '50000000000', balance_nanos: '50000000000', unlimited_credit: false }] });
    }
    if (path.startsWith('/api/v1/models?')) {
      return Response.json({ data: [{ id: 'qwen/qwen3.8-flash' }] });
    }
    return Response.json({ data: { client_name: 'Supen', state: 'pending', capabilities: [] } });
  }));
  render(<MemoryRouter initialEntries={['/connect?code=ABCDEF123456&workspace=empty-ws']}><ConnectAgent /></MemoryRouter>);
  const banner = await screen.findByTestId('workspace-funding-banner');
  expect(within(banner).getByRole('link', { name: 'Open Billing' }).getAttribute('href')).toBe('/workspaces/empty-ws/billing');
  expect(await screen.findByText(/Unfunded/i)).toBeTruthy();
  expect(await screen.findByText(/Funded Org Workspace.*has available balance/i)).toBeTruthy();
});

it('recognizes and approves activity:read capability requests without blocking approval as unsupported', async () => {
  mockContext.workspaces = [
    { id: 'workspace-one', name: 'Default Workspace', slug: 'default-ws', organization_id: 'org-1', organization_name: 'Org', active_key_count: 1 },
  ];
  let approvedBody: Record<string, unknown> | null = null;
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (init?.method === 'POST') {
      approvedBody = JSON.parse(String(init.body)) as Record<string, unknown>;
      return new Response(null, { status: 204 });
    }
    if (path.startsWith('/api/v1/payments/readiness')) {
      return Response.json({ data: { ready: true, reason: null } });
    }
    if (path.includes('/billing/balance')) {
      return Response.json({ data: [{ currency: 'USD', available_nanos: '10000000000', balance_nanos: '10000000000', unlimited_credit: false }] });
    }
    if (path.startsWith('/api/v1/models?')) {
      return Response.json({ data: [{ id: 'openai/gpt-4.1-mini' }] });
    }
    return Response.json({ data: { client_name: 'Supen', state: 'pending', capabilities: ['activity:read'] } });
  }));

  const user = userEvent.setup();
  render(<MemoryRouter initialEntries={['/connect?code=ABCDEF123456']}><ConnectAgent /></MemoryRouter>);
  await screen.findByText('Supen');
  expect(screen.getByText('Read workspace request activity and charges')).toBeTruthy();
  expect(screen.queryByText(/unsupported/i)).toBeNull();
  await user.click(screen.getByRole('checkbox', { name: 'I recognize this request and approve this access.' }));
  const authorize = screen.getByRole('button', { name: 'Authorize agent' }) as HTMLButtonElement;
  expect(authorize.disabled).toBe(false);
  await user.click(authorize);
  await screen.findByText('Authorization approved');
  expect(approvedBody).toMatchObject({ approve: true, capabilities: ['activity:read'] });
});
