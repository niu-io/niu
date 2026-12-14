import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';
import ConnectionIncidents from '@/features/incidents/page';
import { describeKeyStatus, formatDuplicateKeyFeedback, localizeReplaceCandidateError } from '@/features/providers/components/key-display';
import type { ProviderConnection } from '@/features/providers/api';
import { saveLocale } from '@/shell/locale';

vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    token: 'admin-token',
    session: { kind: 'installation', permissions: { platform_admin: true } },
    organization: { id: 'org-1', name: 'Test Org' },
  }),
}));

const BASE_CONNECTION: ProviderConnection = {
  id: 'vendor-2',
  name: 'Beichen #2',
  adapter: 'openai',
  api_base: 'http://127.0.0.1:8081/v1',
  enabled: true,
  revision: 4,
  has_credential: true,
  key_ordinal: 2,
  credential_hint: '•••• 7K2P',
  credential_effective_revision: 1,
  created_at: '2026-12-15T05:00:00Z',
  verification_status: 'verified',
};

describe('AV1 .125–128 incident recovery and unified recheck times', () => {
  it('uses authoritative revalidation_next_check_at and never shows elapsed time as next check (341–342)', () => {
    const nowMs = Date.parse('2026-12-15T05:42:00Z');
    const dueConn: ProviderConnection = {
      ...BASE_CONNECTION,
      cooling_down: true,
      isolation_cause: 'authentication_rejected',
      cooldown_until: '2026-12-15T05:41:00Z', // elapsed!
      revalidation_next_check_at: '2026-12-15T05:41:30Z', // elapsed!
    };
    const dueStatus = describeKeyStatus(dueConn, [BASE_CONNECTION], 'zh-CN', { nowMs });
    expect(dueStatus.primaryLine).toContain('正在自动复查');
    expect(dueStatus.primaryLine).not.toContain('05:41');

    const recoveredConn: ProviderConnection = {
      ...BASE_CONNECTION,
      cooling_down: false,
      last_revalidation_at: '2026-12-15T05:42:05Z',
      last_revalidation_outcome: 'recovered',
    };
    const recStatus = describeKeyStatus(recoveredConn, [BASE_CONNECTION], 'zh-CN', { nowMs });
    expect(recStatus.primaryLine).toContain('自动复查通过');
  });

  it('localizes duplicate key by label+hint and rejected candidate without raw English (339–340)', () => {
    const dup = formatDuplicateKeyFeedback(
      { id: 'v1', key_ordinal: 1, credential_hint: '•••• 9M4Q', created_at: '2026-12-15T04:00:00Z' },
      'zh-CN',
      { includeDisambiguation: true },
    );
    expect(dup).toContain('密钥 1');
    expect(dup).toContain('•••• 9M4Q');

    const rej = localizeReplaceCandidateError('credential_rejected', '北辰云', 'zh-CN');
    expect(rej).toBe('北辰云未接受新密钥，原密钥未更改。');
  });

  it('shows compact continuity card, handles duplicate/rejection with clear+suppress, and transitions to 343 on already_recovered', async () => {
    saveLocale('zh-CN');
    let replaceCallCount = 0;
    const futureCheck = new Date(Date.now() + 180_000).toISOString();

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (method === 'GET' && url.includes('/api/v1/admin/incidents?status=active')) {
          return Response.json({
            data: [
              {
                reference: 'incident-12',
                connection_name: '北辰云 #2',
                model: 'qwen2.5-0.5b-instruct',
                canonical_model_id: 'qwen2.5-0.5b-instruct',
                vendor_id: 'vendor-2',
                vendor_revision: 4,
                vendor_created_at: '2026-12-15T04:10:00Z',
                key_ordinal: 2,
                credential_hint: '•••• 7K2P',
                credential_version: 1,
                current_credential_version: 1,
                cause: 'authentication_rejected',
                status: 'active',
                first_observed_at: '2026-12-15T05:41:00Z',
                last_observed_at: '2026-12-15T05:41:00Z',
                observations: '2',
                recovered_at: null,
                provider: { id: 'prov-1', name: '北辰云', slug: 'beichen' },
                notifications: {
                  state: 'incomplete',
                  workspaces: 1,
                  delivered: 0,
                  failed: 0,
                  cancelled: 0,
                  queued: 0,
                  sending: 0,
                  not_configured: 1,
                  authority_inactive: 0,
                },
                revalidation: {
                  state: 'scheduled',
                  next_check_at: futureCheck,
                  last_checked_at: null,
                  last_outcome: null,
                  attempts: 0,
                },
                active_healthy_siblings: [
                  {
                    vendor_id: 'vendor-1',
                    provider_id: 'prov-1',
                    same_provider: true,
                    provider_name: '北辰云',
                    key_ordinal: 1,
                    credential_hint: '•••• 9M4Q',
                  },
                ],
                operation_impact: {
                  total_requests: 1,
                  direct_succeeded: 0,
                  switched_succeeded: 1,
                  incomplete_requests: 0,
                  actual_charges_count: 1,
                  actual_charges_nanos: '54000',
                  actual_charges_currency: 'USD',
                  outstanding_hold_nanos: '0',
                  workspace_names: ['默认空间'],
                  operations: [
                    {
                      operation_id: 'op-1',
                      occurred_at: '2026-12-15T05:41:00.123Z',
                      workspace_name: '默认空间',
                      outcome: 'switched_succeeded',
                      failed_leg: { provider_name: '北辰云', key_ordinal: 2, credential_hint: '•••• 7K2P' },
                      succeeded_leg: { provider_name: '北辰云', key_ordinal: 1, credential_hint: '•••• 9M4Q' },
                      charge_count: 1,
                      charge_nanos: '54000',
                      charge_currency: 'USD',
                      outstanding_hold_nanos: '0',
                      outstanding_hold_currency: 'USD',
                      provider_expense: { amount_nanos: '0', currency: 'USD', status: 'settled' },
                    },
                  ],
                },
              },
            ],
            next_before: null,
            coverage: { request_observed: true, proactive_probe: 'not_configured' },
            cost_reconciliations: [],
          });
        }
        if (method === 'POST' && url.includes('/api/v1/admin/providers/connections/vendor-2/replace')) {
          replaceCallCount += 1;
          const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
          expect(body.require_incident_active).toBe(true);
          expect(body.incident_reference).toBe('incident-12');
          expect(body.expected_revision).toBe(4);
          if (body.api_key === 'sk-dup-key-1') {
            return Response.json({
              outcome: 'duplicate',
              duplicate: true,
              data: { id: 'vendor-1', key_ordinal: 1, credential_hint: '•••• 9M4Q', created_at: '2026-12-15T04:00:00Z' },
            });
          }
          if (body.api_key === 'sk-bad-key') {
            return Response.json(
              { error: { type: 'credential_rejected', message: 'Upstream rejected credentials' } },
              { status: 422 },
            );
          }
          return Response.json({
            outcome: 'already_recovered',
            recovered_at: '2026-12-15T05:42:10Z',
            data: BASE_CONNECTION,
          });
        }
        return Response.json({ data: [], next_before: null, coverage: { request_observed: true, proactive_probe: 'not_configured' } });
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter initialEntries={['/admin/incidents']}>
        <ConnectionIncidents />
      </MemoryRouter>,
    );

    // 337: Leads with serving key continuity & single charge; hides notification boilerplate off main list
    expect(await screen.findByText('密钥 1 已接手')).toBeTruthy();
    expect(screen.getByText(/请求已完成 · 只扣款一次 · \$0\.000054/)).toBeTruthy();
    expect(screen.queryByText(/不完整 · 1 未通知/)).toBeNull();

    // Open bound Replace dialog (338)
    await user.click(screen.getByRole('button', { name: '替换' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/当前由密钥 1 继续服务/)).toBeTruthy();

    // 339: Duplicate reports exact authorized key label & suffix and clears input
    const input = within(dialog).getByLabelText('新 API 密钥') as HTMLInputElement;
    await user.type(input, 'sk-dup-key-1');
    await user.click(within(dialog).getByRole('button', { name: '确认替换' }));
    expect(await within(dialog).findByText(/已保存为密钥 1，尾号 •••• 9M4Q/)).toBeTruthy();
    expect(input.value).toBe('');

    // 340: Rejected candidate shows localized message (NO raw English), clears input, suppresses unchanged resubmit
    await user.type(input, 'sk-bad-key');
    await user.click(within(dialog).getByRole('button', { name: '确认替换' }));
    expect(await within(dialog).findByText('北辰云未接受新密钥，原密钥未更改。')).toBeTruthy();
    expect(input.value).toBe('');
    const callsAfterReject = replaceCallCount;
    await user.type(input, 'sk-bad-key');
    await user.click(within(dialog).getByRole('button', { name: '确认替换' }));
    expect(replaceCallCount).toBe(callsAfterReject);

    // 343: Already recovered on submit transitions dialog immediately to "密钥 2 已恢复" with Close only!
    await user.type(input, 'sk-fresh-key-3');
    await user.click(within(dialog).getByRole('button', { name: '确认替换' }));
    expect(await within(dialog).findByRole('heading', { name: '密钥 2 已恢复' })).toBeTruthy();
    expect(within(dialog).getByText(/原密钥已可用，无需替换/)).toBeTruthy();
    expect(within(dialog).queryByLabelText('新 API 密钥')).toBeNull();
    expect(within(dialog).getAllByRole('button', { name: '关闭' }).length).toBeGreaterThanOrEqual(1);
    await waitFor(() => expect(within(dialog).queryByRole('button', { name: '确认替换' })).toBeNull());
  });
});
