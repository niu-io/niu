import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { MemoryRouter } from 'react-router';
import ConnectionIncidents from '@/features/incidents/page';
import IncidentNotice from '@/features/incidents/IncidentNotice';
import WorkspaceIncidentNotice from '@/features/incidents/WorkspaceIncidentNotice';

vi.mock('@/shell/dashboard-context', () => ({ useDashboardContext: () => ({
  token: 'fixture', session: { kind: 'operator', operator: { id: 'fixture-owner' } },
}) }));
const incident = {
  reference: 'incident-1', model: 'Example model', connection_name: 'Production connection',
  provider: { name: 'Example Provider', slug: 'example-provider' }, cause: 'account_restricted',
  status: 'active', first_observed_at: '2026-11-04T00:00:00Z', last_observed_at: '2026-11-04T00:01:00Z',
  observations: '2', recovered_at: null,
  notifications: { state: 'incomplete', workspaces: 2, delivered: 1, failed: 0, cancelled: 0, queued: 0, sending: 0, not_configured: 1, authority_inactive: 0 },
};
const notifications = { state: 'not_configured', incidents: 1, subscribers: 0, authorized: 0, delivered: 0, failed: 0, cancelled: 0, queued: 0, sending: 0, not_configured: 1, authority_inactive: 0 };
afterEach(() => vi.useRealTimers());

it('keeps the page actions stable while changing incident views and links to the saved Provider', async () => {
  vi.stubGlobal('fetch', vi.fn(async input => Response.json({
    data: String(input).includes('status=resolved') ? [] : [incident], next_before: null, coverage: { request_observed: true, proactive_probe: 'not_configured' },
  })));
  const user = userEvent.setup();
  render(<MemoryRouter><ConnectionIncidents /></MemoryRouter>);
  await screen.findByText('Example Provider · Production connection');
  // AV1 .125 (337): Notification delivery metadata lives in Details, not cluttering the compact list
  expect(screen.queryByText('Incomplete · 1 not notified')).toBeNull();
  await user.click(screen.getByRole('button', { name: 'Details' }));
  expect(await screen.findByText('Incomplete · 1 not notified')).toBeTruthy();
  await user.click(screen.getAllByRole('button', { name: 'Close' })[0]);
  expect(screen.getByText('Isolated keys are re-checked automatically under existing authorization and resume new requests as soon as verification passes.')).toBeTruthy();
  expect(screen.getByRole('link', { name: 'Manage' }).getAttribute('href')).toBe('/admin/providers/example-provider');
  const refresh = screen.getByRole('button', { name: 'Refresh' });
  await user.click(screen.getByRole('tab', { name: 'History' }));
  await screen.findByText('No recovered incidents recorded');
  expect(screen.queryByText('Example Provider · Production connection')).toBeNull();
  expect(screen.getByRole('button', { name: 'Refresh' })).toBe(refresh);
});

it('shows a calm workspace notice linking directly to all merged affected incomplete requests without intrusive troubleshooting copy', async () => {
  const refA = 'incident-0123456789abcdef0123456789abcdef';
  const refB = 'incident-fedcba9876543210fedcba9876543210';
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({
    data: [{
      model: 'Example model',
      owner_funded: false,
      incomplete_operations: 5,
      incident_reference: `${refA},${refB}`,
      incident_references: [refA, refB],
    }],
    more: false,
    notifications,
  })));
  render(<MemoryRouter><WorkspaceIncidentNotice token="fixture" workspaceId="workspace" workspaceSlug="example" /></MemoryRouter>);
  await screen.findByText('5 requests did not complete · none charged');
  expect(screen.queryByText('Notification receiver unconfigured')).toBeNull();
  expect(screen.queryByText(/contact your platform operator/i)).toBeNull();
  expect(screen.getByRole('link', { name: 'View records' }).getAttribute('href')).toBe(
    `/workspaces/example/executions?incident=${encodeURIComponent(`${refA},${refB}`)}`,
  );
});

it('reports unknown state for malformed evidence instead of claiming no incidents', async () => {
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({ data: [{ ...incident, cause: 'unclassified' }], next_before: null, coverage: { request_observed: true, proactive_probe: 'not_configured' } })));
  render(<MemoryRouter><ConnectionIncidents /></MemoryRouter>);
  await screen.findByText('Could not load connection incidents. The current state is unknown.');
  expect(screen.queryByText('No active incidents recorded')).toBeNull();
});

it('retains the last active warning when a subsequent monitoring refresh fails', async () => {
  vi.useFakeTimers();
  let calls = 0;
  vi.stubGlobal('fetch', vi.fn(async () => {
    if (calls++) throw new Error('Network unavailable');
    return Response.json({ data: [incident], next_before: null, coverage: { request_observed: true, proactive_probe: 'not_configured' } });
  }));
  await act(async () => { render(<MemoryRouter><IncidentNotice token="fixture" /></MemoryRouter>); });
  expect(screen.getByText('Upstream connections need attention')).toBeTruthy();
  await act(async () => { await vi.advanceTimersByTimeAsync(30_000); });
  expect(screen.getByText('Upstream connections need attention')).toBeTruthy();
  expect(screen.getByText('Could not refresh incident evidence. Review the last known state before assuming recovery.')).toBeTruthy();
});

it('suppresses unconfirmed monitoring errors on non-connection admin pages while showing them on connection surfaces', async () => {
  vi.stubGlobal('fetch', vi.fn(async () => { throw new Error('Network unavailable'); }));
  const { unmount } = render(<MemoryRouter initialEntries={['/admin/branding']}><IncidentNotice token="unconfirmed-token" /></MemoryRouter>);
  expect(fetch).not.toHaveBeenCalled();
  expect(screen.queryByText('Connection monitoring unavailable')).toBeNull();
  unmount();
  render(<MemoryRouter initialEntries={['/admin/providers']}><IncidentNotice token="unconfirmed-token" /></MemoryRouter>);
  expect(await screen.findByText('Connection monitoring unavailable')).toBeTruthy();
});

it('does not poll upstream incidents while reviewing registrations', async () => {
  const lookup = vi.fn();
  vi.stubGlobal('fetch', lookup);
  await act(async () => {
    render(<MemoryRouter initialEntries={['/admin/customers?tab=registrations']}><IncidentNotice token="queue-review" /></MemoryRouter>);
  });
  expect(lookup).not.toHaveBeenCalled();
  expect(screen.queryByRole('alert')).toBeNull();
});

it('suppresses unrelated provider incidents on a healthy provider detail and usage page (AQ1 309 / .115)', async () => {
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({
    data: [incident], next_before: null, coverage: { request_observed: true, proactive_probe: 'not_configured' },
  })));
  const { unmount } = render(
    <MemoryRouter initialEntries={['/admin/providers/healthy-provider/usage']}>
      <IncidentNotice token="aq1-healthy-usage" />
    </MemoryRouter>,
  );
  expect(screen.queryByText('Upstream connections need attention')).toBeNull();
  unmount();

  const { unmount: unmountKeys } = render(
    <MemoryRouter initialEntries={['/admin/providers/healthy-provider']}>
      <IncidentNotice token="aq1-healthy-keys" />
    </MemoryRouter>,
  );
  await act(async () => { await Promise.resolve(); });
  expect(screen.queryByText('Upstream connections need attention')).toBeNull();
  unmountKeys();

  render(
    <MemoryRouter initialEntries={['/admin/providers/example-provider']}>
      <IncidentNotice token="aq1-affected-keys" />
    </MemoryRouter>,
  );
  expect(await screen.findByText('Upstream connections need attention')).toBeTruthy();
});

it('opens the bound single Replace dialog directly for the clicked incident key and submits its exact vendor_id and revision (AQ1 312 / .114)', async () => {
  const vendor2Id = '22222222-2222-2222-2222-222222222222';
  const authIncident = {
    ...incident,
    reference: 'incident-2',
    vendor_id: vendor2Id,
    vendor_created_at: '2026-12-15T03:17:00Z',
    cause: 'authentication_rejected',
    key_ordinal: 2,
    credential_hint: '7K2P',
    credential_version: 3,
    current_credential_version: 3,
    active_healthy_siblings: [{ vendor_id: '11111111-1111-1111-1111-111111111111', provider_name: 'Star River', key_ordinal: 1 }],
  };
  const calls: Array<{ url: string; method: string; body?: string }> = [];
  vi.stubGlobal('fetch', vi.fn(async (input, init) => {
    const url = String(input);
    const method = init?.method ?? 'GET';
    calls.push({ url, method, body: typeof init?.body === 'string' ? init.body : undefined });
    if (method === 'POST' && url.includes(`/connections/${vendor2Id}/replace`)) {
      return Response.json({ outcome: 'replaced', data: { id: vendor2Id } });
    }
    return Response.json({
      data: calls.some(c => c.method === 'POST') ? [] : [authIncident],
      next_before: null,
      coverage: { request_observed: true, proactive_probe: 'not_configured' },
    });
  }));
  const user = userEvent.setup();
  render(<MemoryRouter><ConnectionIncidents /></MemoryRouter>);
  const replaceBtn = await screen.findByRole('button', { name: 'Replace' });
  await user.click(replaceBtn);
  const input = await screen.findByLabelText('New API key');
  expect(screen.getByText(/Star River continues serving/)).toBeTruthy();
  await user.type(input, 'sk-replacement-valid-9999');
  await user.click(screen.getByRole('button', { name: 'Confirm replacement' }));
  await screen.findByText(/Replaced Example Provider/);
  const replaceCall = calls.find(c => c.method === 'POST');
  expect(replaceCall?.url).toContain(`/api/v1/admin/providers/connections/${vendor2Id}/replace`);
  expect(JSON.parse(replaceCall?.body ?? '{}')).toEqual({
    api_key: 'sk-replacement-valid-9999',
    expected_revision: 3,
    require_incident_active: true,
    incident_reference: 'incident-2',
  });
});
